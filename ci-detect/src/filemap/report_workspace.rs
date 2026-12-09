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

fn members(package: &OwnedFd, expected: &str) -> Result<Vec<(String, Mode, Vec<u8>)>> {
    if !crate::policy::tools_release_digest(expected.as_bytes()) {
        return Err(format!("{DIGEST}: expected a SHA-256 digest"));
    }
    let registration = release::read_plain_source(package, "runtime-files.txt")?;
    let paths: BTreeSet<_> = std::str::from_utf8(&registration)
        .map_err(|error| format!("runtime-files.txt: {error}"))?
        .lines()
        .collect();
    let mut records = Vec::new();
    let mut files = Vec::new();
    for &(path, permissions) in SOURCES {
        if !paths.contains(path) {
            return Err(format!(
                "runtime-files.txt: missing scoped-report source {path}"
            ));
        }
        let bytes = release::read_package_file(package, path, Some(permissions))?
            .ok_or_else(|| format!("missing scoped-report workspace source {path}"))?;
        let mode = if permissions == 0o755 {
            Mode::Executable
        } else {
            Mode::Plain
        };
        for field in [path, mode.name(), &crate::sha256_hex(&bytes)] {
            records.extend_from_slice(field.as_bytes());
            records.push(0);
        }
        files.push((path.to_owned(), mode, bytes));
    }
    if crate::sha256_hex(&records) != expected {
        return Err("scoped-report workspace sources differ from their registered digest".into());
    }
    Ok(files)
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let Some(digest) = std::env::var_os(DIGEST) else {
        return Ok(());
    };
    let profile = lean_report::WORKSPACE_PROFILE;
    if !registry.tracked_judge_program(profile, rows.iter().find(|row| row.path == profile)) {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(root, rows)?;
    let mut needed = BTreeSet::new();
    for &(path, _) in SOURCES {
        if scope.includes(path)
            && registry.registered_judge_program(path)
            && !facts::host_owns(root, path, &claimed)?
        {
            needed.insert(path);
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let host = std::path::absolute(root).map_err(|e| e.to_string())?;
    let pins = lean_report::workspace_profile(&host)?;
    let executable = lean_report::workspace_validator(&host, &pins)?
        .ok_or("missing registered scoped-report workspace executable")?;
    let package = release::open_root(executable.parent().unwrap())?;
    let expected = digest
        .to_str()
        .ok_or_else(|| format!("{DIGEST}: expected a SHA-256 digest"))?;
    let files = members(&package, expected)?;
    facts::supply_published_with_modes(
        root,
        rows,
        files
            .into_iter()
            .filter(|(path, _, _)| needed.contains(path.as_str())),
    )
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
        let install = tempfile::tempdir().unwrap();
        let directory = install.path();
        fs::create_dir_all(directory.join("tools/lean-inspector")).unwrap();
        let mut records = Vec::new();
        let mut registered = String::new();
        for &(path, mode) in SOURCES {
            let file = directory.join(path);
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
        let files = members(&package, &digest).unwrap();
        assert_eq!(files.len(), SOURCES.len());
        assert!(files.last().unwrap().1 == Mode::Executable);
        for &(path, mode) in SOURCES {
            let file = directory.join(path);
            fs::remove_file(&file).unwrap();
            assert!(members(&package, &digest).is_err());
            fs::write(&file, "altered").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            assert!(members(&package, &digest).is_err());
            fs::write(&file, path).unwrap();
            assert!(members(&package, &digest).is_ok());
        }
        let (path, _) = SOURCES.last().unwrap();
        let file = directory.join(path);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(members(&package, &digest).is_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            directory.join("runtime-files.txt"),
            registered.replace(path, "unregistered"),
        )
        .unwrap();
        assert!(members(&package, &digest).is_err());
        fs::write(directory.join("runtime-files.txt"), registered).unwrap();
        fs::remove_file(&file).unwrap();
        symlink(directory.join(SOURCES[0].0), file).unwrap();
        assert!(members(&package, &digest).is_err());
    }
}
