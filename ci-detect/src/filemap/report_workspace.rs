//! Source modules staged by the scoped-report workspace before invoking the Inspector.
use super::{Registry, Result, facts, lean_report, release, scope::Scope};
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
    let registration = release::read_plain_source(package, "runtime-files.txt")?;
    let paths: BTreeSet<_> = std::str::from_utf8(&registration)
        .map_err(|error| format!("runtime-files.txt: {error}"))?
        .lines()
        .collect();
    if let Some((path, _)) = sources.iter().find(|(path, _)| !paths.contains(path)) {
        return Err(format!(
            "runtime-files.txt: missing scoped-report source {path}"
        ));
    }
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
                && !facts::host_owns(root, path, &claimed)?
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
    facts::supply_published_with_modes(root, rows, files)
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
        fs::remove_file(&file).unwrap();
        symlink(directory.join(sources[0].0), file).unwrap();
        assert!(members(&package, &digest, variable, sources).is_err());
    }
}
