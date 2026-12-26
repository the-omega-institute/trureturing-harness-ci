//! Native current and protected delta admission with in-process Scribe facts.
mod bootstrap;
pub use bootstrap::Delta;
mod closure;
pub use closure::{
    Canonical, CheckedScope, DeltaRule, DeltaRuleContext, Finding, ScopedScribe, ScribeFailure,
    Verification, scan_candidate_surface,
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

/// Evaluate a single in-memory change through the same bootstrap profile as a delta.
pub fn protected_change(path: &str) -> Result<Option<Vec<String>>> {
    let changes = crate::git_release::Changes::from([(path.to_owned(), 1)]);
    let profile = bootstrap::Profile::evaluate(&changes)?;
    Ok(profile.view(&changes).protected().map(<[String]>::to_vec))
}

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

    const PLANE_MAP: &str = "Meta/FILEMAP.toml";

    fn plane_manifest(version: u8, rows: &[(&str, &str)]) -> Vec<u8> {
        use std::io::Write;
        let mut map = format!("schema_version = {version}\n").into_bytes();
        for (pattern, plane) in rows {
            writeln!(
                map,
                "[[files]]\npattern = '{pattern}'\nadmission_plane = '{plane}'"
            )
            .unwrap();
        }
        map
    }

    // Enter the protected read after the repository and base snapshots are available.
    fn read_plane(
        candidate: &[(&str, &[u8])],
        base: &[(&str, &[u8])],
        changes: &[(&str, u8)],
    ) -> Result<Inputs> {
        let snapshot = |files: &[(&str, &[u8])]| {
            let mut data = snapshot::Snapshot::default();
            for &(path, body) in files {
                data.files.insert(
                    path.into(),
                    snapshot::Entry {
                        mode: "100644",
                        body: Some(body.into()),
                        identity: None,
                    },
                );
            }
            data
        };
        let options = Options {
            delta: true,
            manifest: Path::new("unused"),
            reports: None,
            base: Some("base".into()),
            installed_handoff: false,
        };
        let mut read = Read {
            root: Path::new("unused"),
            managed: Path::new("unused"),
            options: &options,
            archive: None::<fn(&str) -> Result<Vec<String>>>,
            inputs: Inputs {
                current: snapshot(candidate),
                baseline: Some(snapshot(base)),
                prepared: Some(Prepared {
                    revision: "ab".repeat(20),
                    changes: changes.iter().map(|&(p, k)| (p.to_owned(), k)).collect(),
                    git_changes_before_release_expansion: None,
                    retired_archive: None,
                    retired: None,
                }),
                ..Default::default()
            },
            failure: None,
        };
        if source_catalog::execute(&[4], &mut read) {
            return Ok(read.inputs);
        }
        let error = read.failure.unwrap();
        assert_eq!(error.exit, 2);
        assert!(error.stdout.is_empty());
        Err(error.stderr)
    }

    #[test]
    fn new_judge_path_uses_the_candidate_even_for_the_first_filemap() {
        let new = "tools/new-lib/Program.cs";
        let previous = plane_manifest(2, &[(PLANE_MAP, "judge")]);
        let current = plane_manifest(6, &[(PLANE_MAP, "judge")]);
        let registered = plane_manifest(6, &[(PLANE_MAP, "judge"), (new, "judge")]);
        let old = [(PLANE_MAP, previous.as_slice())];
        for (base, kind) in [(old.as_slice(), 1), (&[][..], 0)] {
            let check = |map: &[u8]| {
                read_plane(
                    &[
                        (PLANE_MAP, map),
                        (new, b"internal sealed class Program { }\n"),
                    ],
                    base,
                    &[(PLANE_MAP, kind), (new, 0)],
                )
            };
            assert!(check(&registered).unwrap().observations.is_empty());
            assert_eq!(
                check(&current).err().unwrap(),
                format!(
                    "changed path must match exactly one FILEMAP entry; path={new} matches=0 manifest=candidate\n"
                )
            );
            assert!(check(&registered).unwrap().observations.is_empty());
        }
    }

    #[test]
    fn candidate_plane_counts_hits_and_keeps_both_rename_endpoints() {
        let docs = ("docs/**", "content");
        let map = plane_manifest(2, &[docs, ("tools/**", "judge")]);
        let valid = [(PLANE_MAP, map.as_slice())];
        for (path, bad, count) in [
            ("tools/change.cs", plane_manifest(2, &[docs]), 0),
            (
                "docs/change.md",
                plane_manifest(2, &[docs, ("docs/*.md", "content")]),
                2,
            ),
        ] {
            let changes = [(path, 1)];
            let failure = read_plane(&[(PLANE_MAP, &bad)], &valid, &changes)
                .err()
                .unwrap();
            assert_eq!(
                failure,
                format!(
                    "changed path must match exactly one FILEMAP entry; path={path} matches={count} manifest=candidate\n"
                )
            );
            let single = read_plane(&valid, &valid, &changes).unwrap();
            assert!(single.observations.is_empty());
        }
        let two = [("tools/change.cs", 1), ("docs/change.md", 1)];
        let before = plane_manifest(2, &[docs, ("tools/**", "content")]);
        let inputs = read_plane(
            &[(PLANE_MAP, &map), ("tools/change.cs", b"after")],
            &[(PLANE_MAP, &before), ("tools/change.cs", b"before")],
            &two,
        )
        .unwrap();
        assert_mixed(&render::completed(Default::default(), &inputs.observations).unwrap());

        let rename = plane_manifest(2, &[("content/**", "content"), ("judge/**", "judge")]);
        let files = [(PLANE_MAP, rename.as_slice())];
        let changes = [("judge/source.txt", 2), ("content/destination.txt", 0)];
        let inputs = read_plane(&files, &files, &changes).unwrap();
        let out = render::completed(Default::default(), &inputs.observations).unwrap();
        assert_eq!(out.exit, 0);
        assert_mixed(&out);
    }

    #[test]
    fn candidate_plane_faults_precede_decode_and_include_resolution() {
        let docs = [("docs/change.md", 1)];
        let check = |map: &[u8]| read_plane(&[(PLANE_MAP, map)], &[], &docs);
        let empty = read_plane(&[(PLANE_MAP, &[0xff])], &[], &[]).unwrap();
        assert!(empty.observations.is_empty());
        assert_eq!(
            empty.current.decode().unwrap_err(),
            "Repository file must be strict UTF-8: Meta/FILEMAP.toml."
        );
        assert_eq!(
            read_plane(&[], &[], &docs).err().unwrap(),
            "candidate FILEMAP is unavailable\n"
        );
        let malformed = check(b"files = [\n").err().unwrap();
        assert!(malformed.starts_with(
            "candidate FILEMAP cannot be parsed: Invalid FILEMAP at Meta/FILEMAP.toml: invalid TOML:"
        ));
        assert!(!malformed.contains("protected-base"));
        assert_eq!(
            read_plane(&[(PLANE_MAP, &[0xff, 0xfe])], &[], &[(PLANE_MAP, 1)])
                .err()
                .unwrap(),
            "candidate FILEMAP cannot be parsed: Invalid FILEMAP at Meta/FILEMAP.toml: bytes are not strict UTF-8.\n"
        );
        let unsafe_map = plane_manifest(2, &[("docs/?.md", "content")]);
        assert_eq!(
            read_plane(&[(PLANE_MAP, &unsafe_map)], &[], &[("docs/a.md", 1)])
                .err()
                .unwrap(),
            "candidate FILEMAP: FILEMAP-PATTERN-UNSAFE: unsafe FILEMAP pattern: docs/?.md\n"
        );

        let files = "files = [{ pattern = \"docs/**\", admission_plane = \"content\" }]\n";
        for version in ["schema_version = 1\n", ""] {
            for include in ["", "include = [\"FILEMAP.inputs.toml\"]\n"] {
                let map = format!("{version}{include}{files}");
                assert_eq!(
                    check(map.as_bytes()).err().unwrap(),
                    "candidate FILEMAP cannot be parsed: Invalid FILEMAP at Meta/FILEMAP.toml: root schema_version must be 2, 3, 4, 5 or 6.\n"
                );
            }
        }
        for version in 2..=6 {
            let map = format!("schema_version = {version}\n{files}");
            assert!(check(map.as_bytes()).unwrap().observations.is_empty());
        }
    }

    fn assert_mixed(out: &Output) {
        let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let rows = doc["diagnostics"].as_array().unwrap();
        let mixed = serde_json::json!({
            "RuleId": {"Value": "SL-029"},
            "Title": "Admission plane partition",
            "DisplaySeverity": 1,
            "AdmissionEffect": 0,
            "Path": PLANE_MAP,
            "Message": "ADMISSION-PLANE-MIXED: judge and content paths are submitted together; all ordinary validation still applies"
        });
        let (last, rules) = rows.split_last().unwrap();
        assert_eq!(last, &mixed);
        assert!(rules.iter().all(|r| r["RuleId"]["Value"] != "SL-029"));
    }

    #[test]
    fn mixed_plane_survives_ordinary_protected_blocked_and_report_outcomes() {
        const RING: &str = "D5/S0/Carrier/Ring.lean";
        const BLUEPRINT: &str = "Blueprint/D5/S0/Carrier/Ring.md";
        let map = plane_manifest(
            6,
            &[
                ("Blueprint/**", "content"),
                ("D5/**", "content"),
                ("LICENSE", "judge"),
                ("tools/**", "judge"),
            ],
        );
        let files: &[(&str, &[u8])] = &[
            (PLANE_MAP, &map),
            ("LICENSE", b"fixture license\n"),
            ("tools/change.cs", b""),
            (BLUEPRINT, b""),
            (RING, b"prelude\n"),
            ("D5/S4/Z.lean", b"prelude\n"),
        ];
        let single = read_plane(files, files, &[(BLUEPRINT, 1)]).unwrap();
        let out = render::completed(Default::default(), &single.observations).unwrap();
        assert_eq!(out.exit, 0);
        assert!(single.observations.is_empty());
        let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(doc["diagnostics"], serde_json::json!([]));
        for (judge, exit) in [("LICENSE", 0), ("tools/change.cs", 3)] {
            let changes = [(judge, 1), (BLUEPRINT, 1), (RING, 1)];
            let inputs = read_plane(files, files, &changes).unwrap();
            let changes = &inputs.prepared.as_ref().unwrap().changes;
            let profile = bootstrap::Profile::evaluate(changes).unwrap();
            let mut stage = render::Stage::default();
            for (path, message) in profile.view(changes).bootstrap_findings().unwrap() {
                stage.diagnostics.push(render::Diagnostic {
                    rule: 22,
                    title: "Meta bootstrap gate".into(),
                    severity: 1,
                    effect: 2,
                    path: path.into(),
                    message: message.into(),
                });
            }
            let out = render::completed(stage, &inputs.observations).unwrap();
            assert_eq!(out.exit, exit);
            assert!(out.stderr.is_empty());
            assert_mixed(&out);
        }

        let changes = [("LICENSE", 1), (BLUEPRINT, 1), (RING, 1)];
        let inputs = read_plane(files, files, &changes).unwrap();
        let invalid = ReportBody::parse(b"invalid JSON").unwrap_err();
        let failure = inputs.failure(invalid);
        assert_eq!(failure.exit, 2);
        assert_eq!(
            failure.stderr,
            "INFRASTRUCTURE_FAILURE Raw Lean report is not valid JSON.\n"
        );
        assert_mixed(&failure);

        let mut current = files.to_vec();
        let ring = current.iter().position(|&(path, _)| path == RING).unwrap();
        for (source, exit) in [("prelude\nimport D5.S4.Z\n", 1), ("prelude\n", 0)] {
            current[ring].1 = source.as_bytes();
            let inputs = read_plane(&current, files, &changes).unwrap();
            let text = inputs.current.text(RING).unwrap();
            let names = crate::source_entry::reg::imports::reported(text).unwrap();
            let imports = indexmap::IndexMap::from([(RING.to_owned(), names)]);
            let findings = crate::finding_order::scoped_stratum_imports(
                &imports,
                |names| names,
                |path| inputs.current.files.contains_key(path),
            )
            .unwrap();
            let mut stage = render::Stage::default();
            for finding in findings {
                stage.diagnostics.push(render::Diagnostic {
                    rule: 1,
                    title: "Stratum import closure".into(),
                    severity: 2,
                    effect: 1,
                    path: render::Text(finding.path),
                    message: render::Text(finding.message),
                });
            }
            let out = render::completed(stage, &inputs.observations).unwrap();
            assert_eq!(out.exit, exit);
            if exit == 1 {
                assert_eq!(
                    out.stderr,
                    format!("SL-001 {RING}: stratum closure may not import D5/S4/Z.lean\n")
                );
            } else {
                assert!(out.stderr.is_empty());
            }
            assert_mixed(&out);
        }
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
