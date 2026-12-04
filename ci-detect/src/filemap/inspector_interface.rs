//! Read the Inspector interface inputs from the host's selected report workspace.
use super::{Registry, Result, facts, lean_report, ordinal, release};
use crate::{policy, sha256_hex};
use std::{collections::BTreeSet, fs, io, os::fd::OwnedFd, path::Path, process::Command};

const DIRECTORY: &str = "tools/lean-inspector-interface";
const DIGEST: &str = "TRURETURING_FILEMAP_INSPECTOR_INTERFACE_SHA256";

fn members(root: &OwnedFd, expected: &str) -> Result<Vec<(String, Vec<u8>)>> {
    if !policy::tools_release_digest(expected.as_bytes()) {
        return Err(format!("{DIGEST}: expected a SHA-256 digest"));
    }
    let manifest = release::read_package_file(root, "runtime-files.txt", Some(0o644))?
        .ok_or("report workspace lacks runtime-files.txt")?;
    let manifest = std::str::from_utf8(&manifest).map_err(|error| error.to_string())?;
    let prefix = format!("{DIRECTORY}/");
    let mut paths = BTreeSet::new();
    for path in manifest.lines().filter(|path| path.starts_with(&prefix)) {
        if !facts::repo_path(path) || !paths.insert(path) {
            return Err(format!("invalid Inspector interface member: {path}"));
        }
    }
    if paths.is_empty() {
        return Err("report workspace has no registered Inspector interface members".into());
    }
    let mut records = Vec::new();
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = release::read_package_file(root, path, Some(0o644))?
            .ok_or_else(|| format!("missing Inspector interface input {path}"))?;
        // Bind every package name, normalized Git mode and actual file contents.
        records.extend_from_slice(path.as_bytes());
        records.push(0);
        records.extend_from_slice(b"100644\0");
        records.extend_from_slice(sha256_hex(&bytes).as_bytes());
        records.push(0);
        files.push((path.to_owned(), bytes));
    }
    if sha256_hex(&records) != expected {
        return Err(
            "Inspector interface inputs differ from the registered report workspace".into(),
        );
    }
    Ok(files)
}

fn staged_deletions(root: &Path) -> Result<BTreeSet<String>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "diff",
            "--cached",
            "--no-renames",
            "--name-only",
            "--diff-filter=D",
            "-z",
            "--",
            "tools",
        ])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "read staged Inspector interface deletions: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let names = std::str::from_utf8(&output.stdout).map_err(|error| error.to_string())?;
    Ok(names.split_terminator('\0').map(str::to_owned).collect())
}

fn host_owns(root: &Path, name: &str, claimed: &BTreeSet<String>) -> Result<bool> {
    let child_prefix = format!("{name}/");
    if claimed.iter().any(|path| path.starts_with(&child_prefix)) {
        return Ok(true);
    }
    let mut relative = std::path::PathBuf::new();
    for part in name.split('/') {
        relative.push(part);
        if relative.to_str().is_some_and(|path| claimed.contains(path)) {
            return Ok(true);
        }
        match fs::symlink_metadata(root.join(&relative)) {
            Ok(info) if relative == Path::new(name) || !info.is_dir() => return Ok(true),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", relative.display())),
        }
    }
    Ok(false)
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    let Some(expected) = std::env::var_os(DIGEST) else {
        return Ok(());
    };
    let expected = expected
        .to_str()
        .ok_or_else(|| format!("{DIGEST}: invalid digest"))?;
    let profile = lean_report::WORKSPACE_PROFILE;
    if !registry.tracked_judge_program(profile, rows.iter().find(|row| row.path == profile)) {
        return Ok(());
    }
    let physical = std::path::absolute(root).map_err(|error| error.to_string())?;
    let pins = lean_report::workspace_profile(&physical)?;
    let executable = lean_report::workspace_validator(&physical, &pins)?
        .ok_or("Inspector interface requires the host's registered report workspace executable")?;
    let package = release::open_root(executable.parent().unwrap())?;
    let published = members(&package, expected)?;
    let mut claimed = staged_deletions(root)?;
    claimed.extend(
        rows.iter()
            .filter(|row| {
                row.path.starts_with(DIRECTORY)
                    || DIRECTORY
                        .strip_prefix(&row.path)
                        .is_some_and(|tail| tail.starts_with('/'))
            })
            .map(|row| row.path.clone()),
    );
    let original_len = rows.len();
    for (name, contents) in published {
        if !host_owns(root, &name, &claimed)? {
            rows.push(facts::WorktreeRow {
                path: name,
                index_mode: None,
                kind: facts::FileKind::Regular,
                effective_mode: Some(facts::Mode::Plain),
                link_target: None,
                published_contents: Some(contents),
            });
        }
    }
    if rows.len() != original_len {
        rows.sort_unstable_by(|left, right| ordinal(&left.path, &right.path));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn write_file(root: &Path, name: &str, contents: &[u8]) {
        let dest = root.join(name);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(&dest, contents).unwrap();
        fs::set_permissions(dest, fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn package_paths_content_and_modes_are_bound_together() {
        let directory = tempfile::tempdir().unwrap();
        let name = format!("{DIRECTORY}/Contract.lean");
        write_file(directory.path(), &name, b"first");
        write_file(
            directory.path(),
            "runtime-files.txt",
            format!("LICENSE\n{name}\n").as_bytes(),
        );
        let digest =
            sha256_hex(format!("{name}\x00100644\x00{}\x00", sha256_hex(b"first")).as_bytes());
        let root = release::open_root(directory.path()).unwrap();
        assert_eq!(
            members(&root, &digest).unwrap(),
            [(name.clone(), b"first".to_vec())]
        );
        write_file(directory.path(), &name, b"changed");
        assert!(members(&root, &digest).is_err());
        write_file(directory.path(), &name, b"first");
        fs::set_permissions(
            directory.path().join(&name),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        assert!(members(&root, &digest).is_err());
        write_file(directory.path(), "runtime-files.txt", b"LICENSE\n");
        assert!(members(&root, &digest).is_err());
        write_file(
            directory.path(),
            "runtime-files.txt",
            format!("{name}\n{name}\n").as_bytes(),
        );
        assert!(members(&root, &digest).is_err());
        write_file(
            directory.path(),
            "runtime-files.txt",
            format!("{DIRECTORY}/../outside\n").as_bytes(),
        );
        assert!(members(&root, &digest).is_err());
    }

    #[test]
    fn live_inputs_and_staged_or_unstaged_removal_take_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let name = format!("{DIRECTORY}/Contract.lean");
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        git(&["init", "--quiet"]);
        let claimed = BTreeSet::new();
        assert!(!host_owns(root, &name, &claimed).unwrap());
        write_file(root, &name, b"local change");
        assert!(host_owns(root, &name, &claimed).unwrap());
        git(&["add", &name]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "interface",
        ]);
        fs::remove_file(root.join(&name)).unwrap();
        assert!(host_owns(root, &name, &BTreeSet::from([name.clone()])).unwrap());
        git(&["add", "-u"]);
        assert!(host_owns(root, &name, &staged_deletions(root).unwrap()).unwrap());
        fs::remove_dir(root.join(DIRECTORY)).unwrap();
        symlink(dir.path(), root.join(DIRECTORY)).unwrap();
        assert!(host_owns(root, &name, &claimed).unwrap());
    }
}
