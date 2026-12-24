//! Source modules staged by the scoped-report workspace before invoking the Inspector.
use super::{Registry, Result, facts, lean_report, release, scope::Scope, workspace_package};
use facts::{Mode, WorktreeRow};
use std::{collections::BTreeSet, os::fd::OwnedFd, path::Path};

const DIGEST: &str = "TRURETURING_FILEMAP_REPORT_WORKSPACE_INSPECTOR_SHA256";
const SOURCES: &[(&str, u32)] = &[
    ("tools/lean-inspector/cached_roots.py", 0o644),
    ("tools/lean-inspector/compiled_scope.py", 0o644),
    ("tools/lean-inspector/direct_report.py", 0o644),
    ("tools/lean-inspector/independent.py", 0o644),
    ("tools/lean-inspector/program_inputs.py", 0o644),
    ("tools/lean-inspector/projection_cache.py", 0o644),
    ("tools/lean-inspector/report_trace.py", 0o644),
    ("tools/lean-inspector/report_workspace.py", 0o644),
    ("tools/lean-inspector/scoped.py", 0o755),
];

const LEAN_DIGEST: &str = "TRURETURING_FILEMAP_REPORT_WORKSPACE_LEAN_SHA256";
const LEAN_SOURCES: &[(&str, u32)] = &[
    ("tools/lean-inspector/Inspector.lean", 0o644),
    (
        "tools/lean-inspector/LeanInformationAudit/ArtifactAssessment.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/ArtifactRegistration.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/BindingRecords.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/BindingWire.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CatalogData.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledAssessment.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledAxioms.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledEvidence.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledMetadata.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledRegistration.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledSeal.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledSnapshots.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledSourceContract.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledSourceOperands.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/CompiledSourceScope.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/EscapeEvidence.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/FrozenDependencies.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/InputTypes.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/RawArtifacts.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/ReadoutProvenance.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/RegistrationData.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/RegistrationRelations.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Sha256.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/SnapshotTypes.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/SourceSelection.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/TemplateData.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/TemplateEnrollment.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/TemplateWire.lean",
        0o644,
    ),
    ("tools/lean-inspector/ReportWorkspace.lean", 0o644),
];

const SUPERVISOR_DIGEST: &str = "TRURETURING_FILEMAP_REPORT_SUPERVISOR_SHA256";
const SUPERVISOR_SOURCES: &[(&str, u32)] = &[
    ("tools/scripts/lib/resource-observation-lib.sh", 0o644),
    ("tools/scripts/report/report-supervisor.sh", 0o755),
];

const LAKE_DIGEST: &str = "TRURETURING_FILEMAP_REPORT_WORKSPACE_LAKE_SHA256";
const LAKE_MANIFEST: &str = "tools/lean-inspector/lake-manifest.json";
const LAKE_SOURCES: &[(&str, u32)] = &[
    (LAKE_MANIFEST, 0o644),
    ("tools/lean-inspector/lakefile.lean", 0o644),
];

fn members(
    package: &OwnedFd,
    expected: &str,
    variable: &str,
    sources: &[(&str, u32)],
) -> Result<Vec<(String, Mode, Vec<u8>)>> {
    if !crate::policy::tools_release_digest(expected.as_bytes()) {
        return Err(format!("{variable}: expected a SHA-256 digest"));
    }
    workspace_package::require_registered_sources(package, sources, "scoped-report")?;
    release::registered_source_files(package, sources, expected, "scoped-report workspace")
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let enabled: Vec<_> = [
        (DIGEST, SOURCES),
        (LEAN_DIGEST, LEAN_SOURCES),
        (SUPERVISOR_DIGEST, SUPERVISOR_SOURCES),
        (LAKE_DIGEST, LAKE_SOURCES),
    ]
    .into_iter()
    .filter_map(|(variable, sources)| {
        std::env::var_os(variable).map(|value| (variable, sources, value))
    })
    .collect();
    let profile = lean_report::WORKSPACE_PROFILE;
    if enabled.is_empty()
        || !registry.tracked_judge_program(profile, rows.iter().find(|row| row.path == profile))
    {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(root, rows)?;
    let mut selected = Vec::new();
    for (variable, sources, value) in enabled {
        let mut needed = BTreeSet::new();
        for &(path, _) in sources {
            let registration = match path {
                LAKE_MANIFEST => "tools/lean-inspector/**/*.json",
                _ => path,
            };
            if scope.includes(path)
                && registry.registered_judge_program_pattern(path, registration)
                && !facts::claimed_path(path, &claimed)
            {
                needed.insert(path);
            }
        }
        if !needed.is_empty() {
            selected.push((variable, sources, value, needed));
        }
    }
    if selected.is_empty() {
        return Ok(());
    }
    let host = std::path::absolute(root).map_err(|e| e.to_string())?;
    let pins = lean_report::workspace_profile(&host)?;
    let executable = lean_report::workspace_validator(&host, &pins)?
        .ok_or("missing registered scoped-report workspace executable")?;
    let package = release::open_root(executable.parent().unwrap())?;
    let mut files = Vec::new();
    for (variable, sources, digest, needed) in selected {
        let expected = digest
            .to_str()
            .ok_or_else(|| format!("{variable}: expected a SHA-256 digest"))?;
        files.extend(
            members(&package, expected, variable, sources)?
                .into_iter()
                .filter(|(path, _, _)| needed.contains(path.as_str())),
        );
    }
    workspace_package::supply_snapshot(root, rows, files)
}

const PREPARE_PROFILE: &str = "Meta/report-prepare-workspace/mise.toml";
const PREPARE_SELECTOR: &str = "Meta/report-prepare/mise.toml";
const PREPARE_SCRIPT: &str = "tools/lean-inspector/build_inputs.py";
const PREPARE_DIGEST: &str = "TRURETURING_FILEMAP_REPORT_PREPARE_SOURCE_SHA256";

const PREPARE_PACKAGE: workspace_package::Package = workspace_package::Package {
    profile: PREPARE_PROFILE,
    label: "report preparation",
    releases: &[
        workspace_package::Release {
            version: "0.1.0-alpha.5.pr.186",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:15aedc835b0c5458eb3c63226c09a01188ea7b59a32968953ac8df91a93608f4",
                    "d5e9de12b7c61ed013e5ed0408a3dcafe2722902b0fbd873deca3442f9faa11f",
                ),
                (
                    "linux-x64",
                    "sha256:f3cf2aad4e7766d03ad4d7b9214f0ef187942a1d692476db0e4788babe90cf2d",
                    "852a5dc479564784816a67b8d495ef68aab616c5baf4fa25509f75ef4f7693ed",
                ),
                (
                    "macos-arm64",
                    "sha256:fd2488379b9ca2c785d33b75998935030156288ee708a7d7b7eb5ef29148bcca",
                    "1af5d55cdf00254e570ff79016f6ce8a737d3aab3d55a84043db02c6d162291a",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-alpha.6.pr.298",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:3832c6eca081aeec35ce6e3b1080e80f3db2a01ae2ccb07f630c79f6e053aff9",
                    "7fa6d027d7fbbf2614a2c3adbf9586bc0b53d100df47e387a00ff32b727c6216",
                ),
                (
                    "linux-x64",
                    "sha256:49daa3f1b8090c3b5b47a0303c5588c3543e1e5af3f21bdba195834aecade3be",
                    "5793b96aad312688af1fd9c8763dfea40d5cffbc39cb0b0a84eea6d607af96f8",
                ),
                (
                    "macos-arm64",
                    "sha256:351701fce6f429237f8c8cf3eec8f9df00422cc4198c25066b72af4c21209beb",
                    "72d12e7c3c540ac99442ccffc2aea7cd7c586e6c0cec719fbea3c0658812cb0e",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-alpha.7.pr.301",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:b0632ed4717bd2c380ce4f0ffa3fa1dac77a272675420cf492daa15fe2434f40",
                    "de072da2d250b1cb12498be42cec645e21856673b9fad6dab0a129aeaa293ea7",
                ),
                (
                    "linux-x64",
                    "sha256:5437e4b4369c7e9b86603081af8d0ec90313d0094aca83b6dcbf9e75adef307d",
                    "406b02e7b9bfaba9fd5d38ac1ac340b588987224187c30faf50a6080789c39a8",
                ),
                (
                    "macos-arm64",
                    "sha256:be449a6de6a527b63b940370ff4364c88602add190ad01c8b5139be8fa197172",
                    "886ebe2ab0013ad755b58b69ab8d3d707c0355f42a09d861e391832433af98d7",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-alpha.9.pr.337",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:dc7a58db961472521084137f196cff2c89dbc04f231627e8229527bfc6623552",
                    "e8368f359dbdc4197535ccabecba4ebe84e2ee6529dc02606254a8d5ee6e0642",
                ),
                (
                    "linux-x64",
                    "sha256:ebd6c42f3c9e3265d09bd352a0a0fcc2c8899349ddab65cdd7e451ffdc40784d",
                    "8e57f5ebafed0a402e58f9222ef7c310266934f894d4c4ac5926fff3e75da042",
                ),
                (
                    "macos-arm64",
                    "sha256:8aff54636b3b235a152e014ed114756e18ac835f648c5a78e9cc68304371d1d7",
                    "03de8f138410c71078242c0e81c1cc5582fa7f2f694584be1134cad6254205aa",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-alpha.66.pr.839.from.337",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:2c43fcd915aae6497fac74f50edc86ba8643520c5d54ddfeb331001e4e7ba52d",
                    "e8368f359dbdc4197535ccabecba4ebe84e2ee6529dc02606254a8d5ee6e0642",
                ),
                (
                    "linux-x64",
                    "sha256:90d94bbc396539c3eea8e576b9bee41f068dab9f3b1326cf8f20010a42c9ae95",
                    "8e57f5ebafed0a402e58f9222ef7c310266934f894d4c4ac5926fff3e75da042",
                ),
                (
                    "macos-arm64",
                    "sha256:717717351efb91705dfa6aac7920086f679bb56f4234ee90f8020fc2ee8358f0",
                    "03de8f138410c71078242c0e81c1cc5582fa7f2f694584be1134cad6254205aa",
                ),
            ],
        },
    ],
};

fn preparation_registered(registry: &Registry, rows: &[WorktreeRow]) -> bool {
    [PREPARE_PROFILE, PREPARE_SELECTOR]
        .iter()
        .all(|&path| registry.tracked_judge_program(path, rows.iter().find(|row| row.path == path)))
}

/// Make executes this workspace's staged Python source when both preparation profiles are tracked.
pub(super) fn supply_prepare(
    host: &Path,
    registry: &Registry,
    rows: &mut Vec<WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let Some(digest) = std::env::var_os(PREPARE_DIGEST) else {
        return Ok(());
    };
    if !scope.includes(PREPARE_SCRIPT)
        || !registry.registered_judge_program(PREPARE_SCRIPT)
        || !preparation_registered(registry, rows)
        || facts::claimed_path(PREPARE_SCRIPT, &facts::indexed_tools_paths(host, rows)?)
    {
        return Ok(());
    }
    let host = std::path::absolute(host).map_err(|e| e.to_string())?;
    let package = PREPARE_PACKAGE.open(&host)?;
    let digest = digest
        .to_str()
        .ok_or_else(|| format!("{PREPARE_DIGEST}: expected a SHA-256 digest"))?;
    let sources = members(&package, digest, PREPARE_DIGEST, &[(PREPARE_SCRIPT, 0o644)])?;
    workspace_package::supply_snapshot(&host, rows, sources)
}

const NATIVE: &str = "tools/lean-inspector/native.py";
const NATIVE_DIGEST: &str = "TRURETURING_FILEMAP_REPORT_NATIVE_SHA256";

/// Both workspaces stage an executable. The Inspector imports its own module to aggregate reports.
fn native_program(
    prepare: &OwnedFd,
    workspace: &OwnedFd,
    inspector: &OwnedFd,
    expected: &str,
) -> Result<Vec<u8>> {
    let mut records = Vec::new();
    let mut staged = Vec::new();
    for (profile, package, mode) in [
        (PREPARE_PROFILE, prepare, Mode::Executable),
        (lean_report::WORKSPACE_PROFILE, workspace, Mode::Executable),
        (lean_report::PIN, inspector, Mode::Plain),
    ] {
        let permissions = if mode == Mode::Executable {
            0o755
        } else {
            0o644
        };
        if mode == Mode::Executable {
            workspace_package::require_registered_sources(
                package,
                &[(NATIVE, permissions)],
                "scoped-report",
            )?;
        }
        let source = release::read_package_file(package, NATIVE, Some(permissions))?
            .ok_or_else(|| format!("{profile}: missing {NATIVE} at mode {permissions:o}"))?;
        for field in [profile, NATIVE, mode.name(), &crate::sha256_hex(&source)] {
            records.extend_from_slice(field.as_bytes());
            records.push(0);
        }
        if profile == lean_report::WORKSPACE_PROFILE {
            staged = source;
        }
    }
    if crate::sha256_hex(&records) != expected {
        return Err(format!(
            "{NATIVE}: report package sources differ from their registered digest"
        ));
    }
    Ok(staged)
}

pub(super) fn supply_native(
    host: &Path,
    registry: &Registry,
    rows: &mut Vec<WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let Some(digest) = std::env::var_os(NATIVE_DIGEST) else {
        return Ok(());
    };
    if !scope.includes(NATIVE)
        || !registry.registered_judge_program(NATIVE)
        || !preparation_registered(registry, rows)
        || facts::claimed_path(NATIVE, &facts::indexed_tools_paths(host, rows)?)
    {
        return Ok(());
    }
    let Some((workspace, inspector)) = lean_report::ordinary_report_packages(registry, rows)?
    else {
        return Ok(());
    };
    let host = std::path::absolute(host).map_err(|error| error.to_string())?;
    let prepare = PREPARE_PACKAGE.open(&host)?;
    let expected = digest
        .to_str()
        .filter(|value| crate::policy::tools_release_digest(value.as_bytes()))
        .ok_or_else(|| format!("{NATIVE_DIGEST}: expected a SHA-256 digest"))?;
    let source = native_program(&prepare, &workspace, &inspector, expected)?;
    workspace_package::supply_snapshot(&host, rows, [(NATIVE.to_owned(), Mode::Executable, source)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn report_workspace_requires_all_nine_staged_inspector_sources_and_modes() {
        exercise(DIGEST, SOURCES);
    }

    #[test]
    fn report_workspace_requires_the_sources_compiled_by_the_lean_programs() {
        exercise(LEAN_DIGEST, LEAN_SOURCES);
    }

    #[test]
    fn report_supervisor_requires_its_launcher_and_resource_observer() {
        exercise(SUPERVISOR_DIGEST, SUPERVISOR_SOURCES);
    }

    #[test]
    fn native_report_validates_each_issued_copy_at_its_own_mode() {
        let dirs = [(); 3].map(|()| tempfile::tempdir().unwrap());
        let mut records = Vec::new();
        let mut roots = Vec::new();
        for (dir, (profile, mode, bytes)) in dirs.iter().zip([
            (PREPARE_PROFILE, 0o755, "prepared"),
            (lean_report::WORKSPACE_PROFILE, 0o755, "staged"),
            (lean_report::PIN, 0o644, "imported"),
        ]) {
            let path = dir.path().join(NATIVE);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, bytes).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            if mode == 0o755 {
                fs::write(dir.path().join("runtime-files.txt"), NATIVE).unwrap();
            }
            records.extend_from_slice(
                format!(
                    "{profile}\x00{NATIVE}\x00100{mode:o}\x00{}\x00",
                    crate::sha256_hex(bytes.as_bytes())
                )
                .as_bytes(),
            );
            roots.push(release::open_root(dir.path()).unwrap());
        }
        let expected = crate::sha256_hex(&records);
        let read = || native_program(&roots[0], &roots[1], &roots[2], &expected);
        assert_eq!(read().unwrap(), b"staged");
        for dir in &dirs {
            let path = dir.path().join(NATIVE);
            let source = fs::read(&path).unwrap();
            fs::write(&path, "changed").unwrap();
            assert!(read().is_err());
            fs::write(&path, source).unwrap();
            let backup = dir.path().join("same-content");
            fs::rename(&path, &backup).unwrap();
            assert!(read().is_err());
            symlink(&backup, &path).unwrap();
            assert!(read().is_err());
            fs::remove_file(&path).unwrap();
            fs::rename(&backup, &path).unwrap();
            let permissions = fs::metadata(&path).unwrap().permissions();
            let wrong = if permissions.mode() & 0o111 == 0 {
                0o755
            } else {
                0o644
            };
            fs::set_permissions(&path, fs::Permissions::from_mode(wrong)).unwrap();
            assert!(read().is_err());
            fs::set_permissions(&path, permissions).unwrap();
            assert_eq!(read().unwrap(), b"staged");
        }
        for dir in &dirs[..2] {
            let registration = dir.path().join("runtime-files.txt");
            fs::write(&registration, "").unwrap();
            assert!(read().is_err());
            fs::write(&registration, NATIVE).unwrap();
        }
    }

    #[test]
    fn prepare_workspace_accepts_only_the_matching_issued_asset() {
        let versions = [
            "0.1.0-alpha.5.pr.186",
            "0.1.0-alpha.6.pr.298",
            "0.1.0-alpha.7.pr.301",
            "0.1.0-alpha.9.pr.337",
            "0.1.0-alpha.66.pr.839.from.337",
        ];
        assert_eq!(versions.len(), PREPARE_PACKAGE.releases.len());
        for version in versions {
            let release = PREPARE_PACKAGE
                .releases
                .iter()
                .find(|r| r.version == version)
                .unwrap();
            assert_eq!(release.assets.len(), 3);
            for &(platform, checksum, executable) in release.assets {
                assert_eq!(
                    PREPARE_PACKAGE
                        .native_digest(version, platform, checksum)
                        .unwrap(),
                    executable
                );
                if version == "0.1.0-alpha.66.pr.839.from.337" {
                    let original = PREPARE_PACKAGE
                        .releases
                        .iter()
                        .find(|r| r.version == "0.1.0-alpha.9.pr.337")
                        .unwrap();
                    let &(_, _, native) = original.assets.iter().find(|a| a.0 == platform).unwrap();
                    assert_eq!(executable, native);
                }
                for &(other, _, _) in release.assets {
                    if other != platform {
                        assert!(
                            PREPARE_PACKAGE
                                .native_digest(version, other, checksum)
                                .is_err()
                        );
                    }
                }
                for other in versions.into_iter().filter(|other| *other != version) {
                    assert!(
                        PREPARE_PACKAGE
                            .native_digest(other, platform, checksum)
                            .is_err()
                    );
                }
                assert!(
                    PREPARE_PACKAGE
                        .native_digest(version, platform, "sha256:invalid")
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn prepare_workspace_requires_its_registered_python_entry() {
        exercise(PREPARE_DIGEST, &[(PREPARE_SCRIPT, 0o644)]);
    }

    #[test]
    fn report_workspace_requires_its_lake_project_and_manifest() {
        exercise(LAKE_DIGEST, LAKE_SOURCES);
    }

    #[test]
    fn lake_manifest_requires_its_unique_json_registration() {
        let pattern = "tools/lean-inspector/**/*.json";
        let entry = |selector: &str, extra: &str| {
            let table = format!(
                r#"pattern = "{selector}"
                kind = "program"
                admission_plane = "judge"
                produced_by = "none"
                consumed_by = ["Lean"]
                verified_by = ["lean-inspector"]
                artifact_id = "none"
                runtime_disposition = "committed-source"
                {extra}"#
            );
            super::super::entry::parse(&table.parse().unwrap(), "manifest registration")
                .ok()
                .unwrap()
        };
        let mut registry = Registry {
            entries: vec![entry(pattern, "")],
            evidence: Vec::new(),
            residence_violations: 0,
            documents: Vec::new(),
        };
        assert!(registry.registered_judge_program_pattern(LAKE_MANIFEST, pattern));
        assert!(!registry.registered_judge_program(LAKE_MANIFEST));
        registry.entries.push(entry(LAKE_MANIFEST, ""));
        assert!(!registry.registered_judge_program_pattern(LAKE_MANIFEST, pattern));
        registry.entries = vec![entry(pattern, &format!("exclude = [\"{LAKE_MANIFEST}\"]"))];
        assert!(!registry.registered_judge_program_pattern(LAKE_MANIFEST, pattern));
    }

    fn exercise(variable: &str, sources: &[(&str, u32)]) {
        let install = tempfile::tempdir().unwrap();
        let directory = install.path();
        fs::create_dir_all(directory.join("tools/lean-inspector")).unwrap();
        let mut records = Vec::new();
        let mut registered = String::new();
        for &(path, mode) in sources {
            let file = directory.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, path).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            registered.push_str(&format!("{path}\n"));
            records.extend_from_slice(
                format!(
                    "{path}\x00100{mode:o}\x00{}\x00",
                    crate::sha256_hex(path.as_bytes())
                )
                .as_bytes(),
            );
        }
        fs::write(directory.join("runtime-files.txt"), &registered).unwrap();
        let package = release::open_root(directory).unwrap();
        let digest = crate::sha256_hex(&records);
        let files = members(&package, &digest, variable, sources).unwrap();
        assert_eq!(files.len(), sources.len());
        for ((_, mode, _), (_, permissions)) in files.iter().zip(sources) {
            assert_eq!(mode.name(), format!("100{permissions:o}"));
        }
        for &(path, mode) in sources {
            let file = directory.join(path);
            fs::remove_file(&file).unwrap();
            assert!(members(&package, &digest, variable, sources).is_err());
            fs::write(&file, "altered").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            assert!(members(&package, &digest, variable, sources).is_err());
            fs::write(&file, path).unwrap();
            assert!(members(&package, &digest, variable, sources).is_ok());
        }
        let (path, permissions) = sources.last().unwrap();
        let other = if *permissions == 0o755 { 0o644 } else { 0o755 };
        let file = directory.join(path);
        fs::set_permissions(&file, fs::Permissions::from_mode(other)).unwrap();
        assert!(members(&package, &digest, variable, sources).is_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(*permissions)).unwrap();
        fs::write(
            directory.join("runtime-files.txt"),
            registered.replace(path, "unregistered"),
        )
        .unwrap();
        assert!(members(&package, &digest, variable, sources).is_err());
        fs::write(directory.join("runtime-files.txt"), registered).unwrap();
        let sibling = directory.join("matching-source");
        fs::rename(&file, &sibling).unwrap();
        symlink(sibling, file).unwrap();
        assert!(members(&package, &digest, variable, sources).is_err());
    }
}
