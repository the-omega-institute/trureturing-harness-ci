//! Native current/delta input stage. The installed commands still run
//! the complete managed admission pipeline after validating their arguments.
use super::{Output, Prepared, Result, git, manifest, read_changed_paths, render, snapshot, timed};
use crate::policy::{add_check_option, check_options_complete, source_catalog};
use std::{borrow::Cow, ffi::OsString, path::Path};

pub const USAGE: &str = "INFRASTRUCTURE_FAILURE USAGE: check-current [--scope-base SHA] | check-delta --protected-base SHA. Supply --changed-paths-from FILE [--scoped-reports-from FILE]";

pub struct Options<'a> {
    delta: bool,
    manifest: &'a Path,
    pub reports: Option<&'a Path>,
    base: Option<Cow<'a, str>>,
}

pub fn parse(arguments: &[OsString]) -> Option<Options<'_>> {
    let (command, options) = arguments.split_first()?;
    let delta = command == "check-delta";
    if !delta && command != "check-current" {
        return None;
    }
    let mut manifest = None;
    let mut reports = None;
    let mut base = None;
    let mut seen = 0;
    for pair in options.chunks(2) {
        let flag = match pair[0].to_str() {
            Some("--changed-paths-from") => 1,
            Some("--scoped-reports-from") => 2,
            Some("--scope-base") if !delta => 4,
            Some("--protected-base") if delta => 4,
            _ => 0,
        };
        let supplied = pair
            .get(1)
            .is_some_and(|s| !s.to_string_lossy().trim().is_empty());
        seen = add_check_option(seen, flag, supplied);
        match flag {
            1 => manifest = pair.get(1).map(Path::new),
            2 => reports = pair.get(1).map(Path::new),
            4 => base = pair.get(1).map(|arg| arg.to_string_lossy()),
            _ => (),
        }
    }
    if !check_options_complete(seen, delta) {
        return None;
    }
    Some(Options {
        delta,
        manifest: manifest?,
        reports,
        base,
    })
}

/// Only the inputs to the next stage. Success here says nothing about
/// Lean, report authentication or any of the admission rules.
#[derive(Default)]
pub struct Inputs {
    current: snapshot::Snapshot,
    baseline: Option<snapshot::Snapshot>,
    prepared: Option<Prepared>,
    observations: Vec<render::Diagnostic>,
    pub paths: Vec<String>,
    pub historical_projects: Option<std::collections::BTreeMap<String, String>>,
}

impl Inputs {
    /// Later infrastructure errors keep any mixed-plane observation.
    pub fn failure(&self, message: String) -> Output {
        render::failure(&self.observations, false, message)
    }
}

struct Read<'a, F> {
    root: &'a Path,
    managed: &'a Path,
    options: &'a Options<'a>,
    archive: Option<F>,
    inputs: Inputs,
    failure: Option<Output>,
}

impl<F: FnOnce(&str) -> Result<Vec<String>>> Read<'_, F> {
    fn step(&mut self, step: u8) -> Result<()> {
        let data = &mut self.inputs;
        let root = self.root;
        let managed = self.managed;
        let base = self.options.base.as_deref().unwrap_or_default();
        match step {
            1 => {
                data.current = timed(
                    "repository-read",
                    || snapshot::current(root, managed),
                    |_| false,
                )?
            }
            2 => {
                let (prepared, historical) = timed(
                    "repository-prepare",
                    || git::prepare_delta(root, managed, base, &data.current),
                    |_| false,
                )?;
                data.prepared = Some(prepared);
                if let Some(inputs) = historical {
                    data.baseline = Some(inputs.snapshot);
                    data.historical_projects = Some(inputs.projects);
                }
            }
            3 => {
                let prepared = data
                    .prepared
                    .as_ref()
                    .ok_or("missing protected comparison")?;
                data.baseline = Some(timed(
                    "repository-read-base",
                    || match data.baseline.take() {
                        Some(snapshot) => Ok(snapshot),
                        None => snapshot::baseline(root, managed, &prepared.revision, None),
                    },
                    |_| false,
                )?);
            }
            4 => {
                let baseline = data.baseline.as_ref().ok_or("missing protected snapshot")?;
                let prepared = data
                    .prepared
                    .as_ref()
                    .ok_or("missing protected comparison")?;
                // EvaluateAdmissionPlane returns its diagnostic to the caller.
                timed(
                    "admission-plane",
                    || {
                        Ok(manifest::plane(
                            &data.current,
                            baseline,
                            &prepared.changes,
                            &mut data.observations,
                        ))
                    },
                    |_| false,
                )??;
            }
            5 => timed("snapshot-load", || data.current.decode(), |_| false)?,
            6 => {
                data.prepared = Some(timed(
                    "scope-base",
                    || git::prepare_source(root, managed, base, &data.current),
                    |_| false,
                )?)
            }
            7 => {
                data.paths = read_changed_paths(
                    self.options.manifest,
                    data.prepared.as_ref(),
                    self.archive.take().ok_or("manifest already consumed")?,
                )?
            }
            _ => return Err("invalid scoped input step".into()),
        }
        Ok(())
    }
}

impl<F: FnOnce(&str) -> Result<Vec<String>>> source_catalog::SourceSteps for Read<'_, F> {
    fn visit(&mut self, step: u8) -> bool {
        if let Err(message) = self.step(step) {
            self.failure = Some(render::failure(
                &self.inputs.observations,
                step == 4,
                message,
            ));
            return false;
        }
        true
    }
}

impl Options<'_> {
    /// The caller owns the independent physical archive read, when required.
    pub fn read(
        &self,
        root: &Path,
        managed: &Path,
        archive: impl FnOnce(&str) -> Result<Vec<String>>,
    ) -> std::result::Result<Inputs, Output> {
        let steps = source_catalog::scoped_inputs(self.delta, self.base.is_some());
        let mut read = Read {
            root,
            managed,
            options: self,
            archive: Some(archive),
            inputs: Inputs::default(),
            failure: None,
        };
        if !steps.is_empty() && source_catalog::execute(&steps, &mut read) {
            Ok(read.inputs)
        } else {
            Err(read.failure.unwrap_or_else(|| {
                read.inputs
                    .failure("incomplete scoped input sequence".into())
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn scope_and_delta_preserve_option_roles_and_order() {
        for (cmd, option, delta) in [
            ("check-current", "--scope-base", false),
            ("check-delta", "--protected-base", true),
        ] {
            let args = [
                cmd,
                "--scoped-reports-from",
                "reports",
                option,
                "base",
                "--changed-paths-from",
                "paths",
            ]
            .map(OsString::from);
            let opts = parse(&args).unwrap();
            assert_eq!(opts.delta, delta);
            assert_eq!(opts.base.as_deref(), Some("base"));
            assert_eq!(opts.manifest, Path::new("paths"));
            assert_eq!(opts.reports, Some(Path::new("reports")));
        }
        assert!(source_catalog::scoped_inputs(true, false).is_empty());
        assert_eq!(source_catalog::scoped_inputs(false, false), [1, 5, 7]);
        assert_eq!(source_catalog::scoped_inputs(false, true), [1, 5, 6, 7]);
        assert_eq!(
            source_catalog::scoped_inputs(true, true),
            [1, 2, 3, 4, 5, 7]
        );
    }

    #[test]
    fn protected_plane_precedes_decode_and_warns_even_when_manifest_fails() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(root)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(&["init", "-q", "--object-format=sha1"]);
        fs::create_dir(root.join("Meta")).unwrap();
        fs::write(
            root.join("Meta/FILEMAP.toml"),
            r#"schema_version = 6
files = [
  { pattern = "a", admission_plane = "judge" },
  { pattern = "b", admission_plane = "content" },
]
"#,
        )
        .unwrap();
        fs::write(root.join("a"), "before").unwrap();
        fs::write(root.join("b"), "before").unwrap();
        git(&["add", "--", "."]);
        git(&[
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "user.name=Fixture",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "base",
        ]);
        let base = git(&["rev-parse", "HEAD"]);
        let manifest = root.join(".git/manifest");
        let run = |cmd: &str, flag: &str, revision: &str| {
            let args = [
                cmd,
                flag,
                revision,
                "--changed-paths-from",
                manifest.to_str().unwrap(),
            ]
            .map(OsString::from);
            parse(&args).unwrap().read(root, root, |_| unreachable!())
        };
        let delta = || run("check-delta", "--protected-base", &base);
        fs::write(root.join("a"), "after").unwrap();
        fs::write(root.join("b"), [0xff]).unwrap();
        let error = run("check-current", "--scope-base", "invalid")
            .err()
            .unwrap();
        assert_eq!(
            error.stderr,
            "INFRASTRUCTURE_FAILURE Repository file must be strict UTF-8: b.\n"
        );
        assert!(error.stdout.is_empty());
        let error = run("check-delta", "--protected-base", "invalid")
            .err()
            .unwrap();
        assert_eq!(
            error.stderr,
            "INFRASTRUCTURE_FAILURE delta requires an explicit 40-hex base commit SHA\n"
        );
        let error = delta().err().unwrap();
        assert_eq!(error.exit, 2);
        assert_eq!(
            error.stderr,
            "INFRASTRUCTURE_FAILURE Repository file must be strict UTF-8: b.\n"
        );
        assert_eq!(error.stdout.len(), 272);
        assert!(String::from_utf8_lossy(&error.stdout).contains("SL-029"));
        fs::write(root.join("b"), "after").unwrap();
        fs::write(&manifest, b"a\0").unwrap();
        let mismatch = delta().err().unwrap();
        assert_eq!(mismatch.stdout, error.stdout);
        assert_eq!(
            mismatch.stderr,
            "INFRASTRUCTURE_FAILURE changed-path manifest differs from the protected-base delta\n"
        );
        fs::write(&manifest, b"b\0a\0").unwrap();
        let inputs = delta().unwrap_or_else(|out| panic!("{}", out.stderr));
        assert_eq!(inputs.paths, ["b", "a"]);
        assert_eq!(inputs.failure("later".into()).stdout, error.stdout);
        fs::write(root.join("c"), [0xff]).unwrap();
        let rejected = delta().err().unwrap();
        assert_eq!(
            rejected.stderr,
            "changed path must match exactly one FILEMAP entry; path=c matches=0 manifest=candidate\n"
        );
        assert!(rejected.stdout.is_empty());
    }
}
