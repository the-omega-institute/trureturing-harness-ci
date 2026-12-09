use super::{Registry, Result, facts, release, scope::Scope, workspace_package};
use std::collections::BTreeSet;
use std::path::Path;

const PROFILE: &str = "Meta/lean-build-workspace/mise.toml";
const GIT_READER: &str = "tools/scripts/worktree/lean-git/git";
const DIGEST: &str = "TRURETURING_FILEMAP_LEAN_BUILD_GIT_SHA256";
const READOUT_DIGEST: &str = "TRURETURING_FILEMAP_DEPENDENCY_READOUT_SHA256";
const READOUT_SOURCES: &[(&str, u32)] = &[
    ("tools/lean-inspector/DependencyReadoutMain.lean", 0o644),
    (
        "tools/lean-inspector/LeanInformationAudit/DependencyReadout.lean",
        0o644,
    ),
];
const PACKAGE: workspace_package::Package = workspace_package::Package {
    profile: PROFILE,
    label: "public Lean build",
    version: "0.1.0-alpha.10.pr.229",
    assets: &[
        (
            "linux-arm64",
            "sha256:0ae161fa8e0f8ad48ba0c234b1fb22eaa6407c27b964a75dfd9988b68f072c5b",
            "67cfc9da341fcb72c764dd4f1da5231581bebf814447e9efb895add2dc43f91f",
        ),
        (
            "linux-x64",
            "sha256:02696032cde25a33de9dc27af9dcadb9c965ce7de574dfd4e404f24c54570f25",
            "557426471749656106f29f4b7d3823085230bcfc03b1736876216991c6522710",
        ),
        (
            "macos-arm64",
            "sha256:7f5767eaf98ca3ae0c4f6e95265c3657716b60e560d8f15161d7559d35611c12",
            "a04fb0ad87dadb8dc31d73112fcab6eb451bdd7566c1666cfb40d57b73d4990d",
        ),
    ],
};

fn reader(package: &std::os::fd::OwnedFd, expected: &str) -> Result<Vec<u8>> {
    workspace_package::require_registered_sources(
        package,
        &[(GIT_READER, 0o755)],
        "public Lean build",
    )?;
    release::verified_package_member(package, GIT_READER, Some(0o755), expected)
}

fn readout_sources(
    package: &std::os::fd::OwnedFd,
    expected: &str,
) -> Result<Vec<(String, facts::Mode, Vec<u8>)>> {
    workspace_package::require_registered_sources(
        package,
        READOUT_SOURCES,
        "compiled dependency readout",
    )?;
    release::registered_source_files(
        package,
        READOUT_SOURCES,
        expected,
        "compiled dependency readout",
    )
}

/// The compiled-dependencies command builds the Lake entry and its readout module
/// from the workspace selected by the public Lean build profile.
pub(super) fn supply_readout(
    host: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let Some(expected) = std::env::var_os(READOUT_DIGEST) else {
        return Ok(());
    };
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE)) {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(host, rows)?;
    let mut needed = BTreeSet::new();
    for &(path, _) in READOUT_SOURCES {
        if scope.includes(path)
            && registry.registered_judge_program(path)
            && !facts::host_owns(host, path, &claimed)?
        {
            needed.insert(path);
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let host = std::path::absolute(host).map_err(|error| error.to_string())?;
    let package = PACKAGE.open(&host)?;
    let expected = expected
        .to_str()
        .filter(|value| crate::policy::tools_release_digest(value.as_bytes()))
        .ok_or_else(|| format!("{READOUT_DIGEST}: expected a SHA-256 digest"))?;
    let files = readout_sources(&package, expected)?;
    facts::supply_published_with_modes(
        &host,
        rows,
        files
            .into_iter()
            .filter(|(path, _, _)| needed.contains(path.as_str())),
    )
}

/// The public build workspace stages this executable for the Lake subprocess.
pub(super) fn supply(
    host: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let Some(digest) = std::env::var_os(DIGEST) else {
        return Ok(());
    };
    if !scope.includes(GIT_READER)
        || !registry.registered_judge_program(GIT_READER)
        || !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE))
        || facts::host_owns(host, GIT_READER, &facts::indexed_tools_paths(host, rows)?)?
    {
        return Ok(());
    }
    let host = std::path::absolute(host).map_err(|error| error.to_string())?;
    let package = PACKAGE.open(&host)?;
    let expected = digest
        .to_str()
        .filter(|value| crate::policy::tools_release_digest(value.as_bytes()))
        .ok_or_else(|| format!("{DIGEST}: expected a SHA-256 digest"))?;
    let contents = reader(&package, expected)?;
    facts::supply_published_with_modes(
        &host,
        rows,
        [(GIT_READER.to_owned(), facts::Mode::Executable, contents)],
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
    fn readout_requires_both_registered_modules_with_their_bound_bytes() {
        let fixture = tempfile::tempdir().unwrap();
        let package = release::open_root(fixture.path()).unwrap();
        let mut record = Vec::new();
        let mut registration = String::new();
        for &(path, mode) in READOUT_SOURCES {
            let file = fixture.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, path).unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
            registration.push_str(path);
            registration.push('\n');
            for field in [path, "100644", &crate::sha256_hex(path.as_bytes())] {
                record.extend_from_slice(field.as_bytes());
                record.push(0);
            }
        }
        let manifest = fixture.path().join("runtime-files.txt");
        fs::write(&manifest, &registration).unwrap();
        let expected = crate::sha256_hex(&record);
        let files = readout_sources(&package, &expected).unwrap();
        assert_eq!(files.len(), 2);
        for (name, mode, contents) in files {
            assert_eq!(mode.name(), "100644");
            assert_eq!(contents, name.as_bytes());
        }
        fs::write(&manifest, READOUT_SOURCES[0].0).unwrap();
        assert!(readout_sources(&package, &expected).is_err());
        fs::write(manifest, registration).unwrap();
        fs::write(fixture.path().join(READOUT_SOURCES[1].0), "changed").unwrap();
        assert!(readout_sources(&package, &expected).is_err());
    }

    #[test]
    fn public_lean_build_requires_the_registered_executable_git_reader() {
        let root = tempfile::tempdir().unwrap();
        let package = release::open_root(root.path()).unwrap();
        let path = root.path().join(GIT_READER);
        let registration = root.path().join("runtime-files.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&registration, GIT_READER).unwrap();
        let contents = b"issued git reader";
        let digest = crate::sha256_hex(contents);
        assert!(reader(&package, &digest).is_err());
        fs::write(&path, contents).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(reader(&package, &digest).unwrap(), contents);
        assert!(reader(&package, &crate::sha256_hex(b"other")).is_err());
        fs::write(&registration, "").unwrap();
        assert!(reader(&package, &digest).is_err());
        fs::write(&registration, GIT_READER).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(reader(&package, &digest).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let same = root.path().join("same-reader");
        fs::rename(&path, &same).unwrap();
        symlink(same, path).unwrap();
        assert!(reader(&package, &digest).is_err());
    }
}
