//! Native current/delta input stage. The installed commands still run
//! the complete managed admission pipeline after validating their arguments.
mod bootstrap;
pub use bootstrap::Delta;
mod closure;
pub use closure::{
    Canonical, CheckedScope, DeltaRule, DeltaRuleContext, Finding, ScopedScribe, ScribeFailure,
    Verification,
};
mod consumers;
mod describe;
pub use describe::{DescribeLatexRecord, ScribeEmission, describe_latex};
mod projection;
mod reports;
mod seeds;
mod topology;
mod utility;
pub use consumers::LeanPlan;
pub use reports::{
    AuthenticatedModule, Declaration, Module, Refutation, ReportBody, ReportScope, Reports,
};
pub use seeds::Seeds;

use super::dependencies::{self, Sources};
use super::{Output, Prepared, Result, git, manifest, read_changed_paths, render, snapshot, timed};
use crate::policy::{add_check_option, check_options_complete, source_catalog};
use std::{borrow::Cow, collections::HashSet, ffi::OsString, path::Path};

pub const USAGE: &str = "INFRASTRUCTURE_FAILURE USAGE: check-current [--scope-base SHA] | check-delta --protected-base SHA. Supply --changed-paths-from FILE [--scoped-reports-from FILE]";

/// Filter the launcher setting before admission. Report loading decides
/// whether a missing binding matters, after validating the manifest.
pub fn installed_report_workspace(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|info| {
        crate::policy::report_workspace_allowed(
            path.is_absolute(),
            info.is_file(),
            info.permissions().mode(),
        )
    })
}

pub struct Options<'a> {
    delta: bool,
    manifest: &'a Path,
    pub reports: Option<&'a Path>,
    base: Option<Cow<'a, str>>,
    installed_handoff: bool,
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
        installed_handoff: false,
    })
}

/// Only the inputs to the next stage. Success here says nothing about
/// Lean, report authentication or any of the admission rules.
#[derive(Default)]
pub struct Inputs {
    // Resolve local Reg sources against the same repository that supplied the snapshot.
    root: std::path::PathBuf,
    current: snapshot::Snapshot,
    baseline: Option<snapshot::Snapshot>,
    prepared: Option<Prepared>,
    projection: Option<OsString>,
    observations: Vec<render::Diagnostic>,
    pub paths: Vec<String>,
    /// Only the extra modules authenticated before planning, never the report snapshot.
    pub unchanged_inspector: Sources,
    pub historical_projects: Option<std::collections::BTreeMap<String, String>>,
}

impl Inputs {
    /// Run at the Project step after the report artifact names are validated.
    /// Even if planning kept Inspector modules, authenticate the original view
    /// again. A second read may fail independently.
    pub fn report_dependencies(
        &self,
        root: &Path,
        managed: &Path,
        artifacts: usize,
    ) -> std::result::Result<Sources, Output> {
        self.project(artifacts, self.reader(root, managed))
    }

    fn reader<'a>(
        &'a self,
        root: &'a Path,
        managed: &'a Path,
    ) -> impl FnOnce(&[&str]) -> Result<Sources> + 'a {
        move |paths| dependencies::installed(&self.current, root, managed).read(paths)
    }

    fn project(
        &self,
        artifacts: usize,
        read: impl FnOnce(&[&str]) -> Result<Sources>,
    ) -> std::result::Result<Sources, Output> {
        if !matches!(
            crate::policy::scoped_start(false, artifacts, 0, true),
            crate::policy::ScopedStep::Project
        ) {
            return Ok(Sources::new());
        }
        self.read_sources(read).map_err(|e| self.failure(e))
    }

    fn read_sources(&self, read: impl FnOnce(&[&str]) -> Result<Sources>) -> Result<Sources> {
        let git = self
            .prepared
            .as_ref()
            .and_then(|p| p.git_changes_before_release_expansion.as_ref());
        let paths: Vec<_> = match git {
            Some(git) => git.keys().map(String::as_str).collect(),
            None => self.paths.iter().map(String::as_str).collect(),
        };
        read(&paths)
    }

    /// Later infrastructure errors keep any mixed-plane observation.
    pub fn failure(&self, message: String) -> Output {
        render::failure(&self.observations, false, message)
    }
}

// Scope projection needs only changed frozen paths, including deletions.
// All other paths remain in the inventory even when their bytes are absent.
fn frozen_baseline(
    changes: &[String],
    project: impl FnOnce(&HashSet<&str>) -> Result<snapshot::Snapshot>,
) -> Result<Option<snapshot::Snapshot>> {
    let selected: HashSet<_> = changes
        .iter()
        .map(String::as_str)
        .filter(|path| {
            crate::policy::hearts_delta::under_frozen_root(&path.encode_utf16().collect::<Vec<_>>())
        })
        .collect();
    if selected.is_empty() {
        return Ok(None);
    }
    timed(
        "frozen-scope-base",
        || {
            let snapshot = project(&selected)?;
            snapshot.decode()?;
            Ok(Some(snapshot))
        },
        |_| false,
    )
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
                        Ok::<_, String>(manifest::plane(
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
            8 => {
                // Capture after reading the manifest, before the Inspector handoff.
                data.projection =
                    projection::binding(self.options.delta, |key| std::env::var_os(key));
                data.unchanged_inspector = dependencies::installed(&data.current, root, managed)
                    .unchanged(
                        self.options.installed_handoff
                            || std::env::var_os("TRURETURING_NATIVE_INSPECTOR_HANDOFF").as_deref()
                                == Some("1".as_ref()),
                        data.prepared.as_ref(),
                        &data.paths,
                    )?;
            }
            9 => {
                let baseline = data.baseline.as_ref().ok_or("missing protected snapshot")?;
                timed("snapshot-load-base", || baseline.decode(), |_| false)?;
            }
            10 => {
                let comparison = data
                    .prepared
                    .as_ref()
                    .ok_or("missing protected comparison")?;
                data.baseline = frozen_baseline(&data.paths, |paths| {
                    snapshot::projected_baseline(
                        root,
                        managed,
                        &comparison.revision,
                        None,
                        |name| paths.contains(name),
                    )
                })?;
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
    /// The manifest comparison can observe a different archive from Prepare.
    pub fn read_repository(
        &self,
        root: &Path,
        managed: &Path,
    ) -> std::result::Result<Inputs, Output> {
        self.read(root, managed, |revision| {
            Ok(super::retired::compare_archive(root, managed, revision)?
                .into_keys()
                .collect())
        })
    }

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
            inputs: Inputs {
                root: root.to_owned(),
                ..Inputs::default()
            },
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
    fn frozen_scope_uses_only_exact_changed_keys_including_deletions() {
        let mut paths = vec![
            "Golden/Frozen/state".into(),
            "Golden/Frozen/stateX/file".into(),
            "Golden/Frozen/State/x".into(),
            "Hearts.md".into(),
            "D5/A.lean".into(),
        ];
        assert!(
            frozen_baseline(&paths, |_| panic!("no lookup"))
                .unwrap()
                .is_none()
        );
        let deleted = "Golden/Frozen/state/D5/A.lean.json";
        let other = "Golden/Frozen/state/other";
        paths.extend([deleted.into(), other.into(), deleted.into()]);
        assert!(
            frozen_baseline(&paths, |keys| {
                assert_eq!(*keys, HashSet::from([deleted, other]));
                Ok(snapshot::Snapshot::default())
            })
            .unwrap()
            .is_some()
        );
    }

    #[test]
    fn projection_rejects_a_bad_selected_body_and_recovers() {
        let name = "Golden/Frozen/state/D5/Test.lean.json";
        let paths = [name.to_owned()];
        let read = |bytes: &[u8]| {
            frozen_baseline(&paths, |_| {
                let mut snapshot = snapshot::Snapshot::default();
                snapshot.files.insert(
                    name.into(),
                    snapshot::Entry {
                        mode: "100644",
                        body: Some(bytes.into()),
                        identity: None,
                    },
                );
                Ok(snapshot)
            })
        };
        assert_eq!(
            read(&[255]).err().unwrap(),
            format!("Repository file must be strict UTF-8: {name}.")
        );
        assert!(read(b"{}").unwrap().is_some());
    }

    #[test]
    fn delta_decodes_the_existing_snapshot_after_the_inspector_step() {
        let options = Options {
            delta: true,
            base: Some("a".into()),
            manifest: Path::new("unused"),
            reports: None,
            installed_handoff: false,
        };
        let mut baseline = snapshot::Snapshot::default();
        baseline.files.insert(
            "D5/X.lean".into(),
            snapshot::Entry {
                mode: "100644",
                body: Some([255u8].as_slice().into()),
                identity: None,
            },
        );
        let mut read = Read {
            root: Path::new("unused"),
            managed: Path::new("unused"),
            options: &options,
            archive: Some(|_: &str| -> Result<Vec<String>> { panic!("no archive read") }),
            inputs: Inputs {
                baseline: Some(baseline),
                ..Inputs::default()
            },
            failure: None,
        };
        read.step(8).unwrap();
        assert_eq!(
            read.step(9).unwrap_err(),
            "Repository file must be strict UTF-8: D5/X.lean."
        );
        read.inputs.baseline.as_mut().unwrap().files["D5/X.lean"].body =
            Some(b"ok".as_slice().into());
        read.step(9).unwrap();
    }

    #[test]
    fn reports_reauthenticate_the_original_paths_only_when_artifacts_exist() {
        let mut inputs = Inputs {
            paths: vec!["expanded.lean".into()],
            prepared: Some(Prepared {
                revision: "ab".repeat(20),
                git_changes_before_release_expansion: Some(
                    [(git::PIN.to_owned(), 2)].into_iter().collect(),
                ),
                changes: Default::default(),
                retired_archive: None,
                retired: None,
            }),
            ..Inputs::default()
        };
        inputs
            .unchanged_inspector
            .insert("expanded.lean".into(), b"old".as_slice().into());
        assert!(
            inputs
                .project(0, |_| panic!("unexpected reader"))
                .is_ok_and(|s| s.is_empty())
        );
        let failure = inputs
            .project(2, |paths| {
                assert_eq!(paths, [git::PIN]);
                Err("second read failed".into())
            })
            .unwrap_err();
        assert_eq!(failure.exit, 2);
        assert_eq!(
            failure.stderr,
            "INFRASTRUCTURE_FAILURE second read failed\n"
        );
        assert_eq!(&*inputs.unchanged_inspector["expanded.lean"], b"old");
        inputs.prepared = None;
        assert!(
            inputs
                .project(1, |paths| {
                    assert_eq!(paths, ["expanded.lean"]);
                    Ok(Sources::new())
                })
                .is_ok_and(|s| s.is_empty())
        );
    }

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
        assert_eq!(source_catalog::scoped_inputs(false, false), [1, 5, 7, 8]);
        assert_eq!(
            source_catalog::scoped_inputs(false, true),
            [1, 5, 6, 7, 8, 10]
        );
        assert_eq!(
            source_catalog::scoped_inputs(true, true),
            [1, 2, 3, 4, 5, 7, 8, 9]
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
