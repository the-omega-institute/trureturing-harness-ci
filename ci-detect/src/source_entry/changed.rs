//! ChangedPaths for current and delta admission. The optional prepared
//! comparison is the same repository observation that supplied the baseline.
use super::{Prepared, Result, git, process};
use crate::{git_release, policy, report_agreement};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

// File.ReadAllBytes resolves dot segments before opening the file. Do not
// canonicalize through symlinks or require the discarded segments to exist.
pub(super) fn full_path(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
    let mut full = PathBuf::new();
    for part in absolute.components() {
        if part == Component::ParentDir {
            full.pop();
        } else {
            full.push(part);
        }
    }
    if path.as_os_str().as_encoded_bytes().ends_with(b"/") {
        full.push("");
    }
    Ok(full)
}

pub(super) fn read_manifest(path: &Path) -> Result<Vec<String>> {
    let full = full_path(path)?;
    let bytes = fs::read(&full).map_err(|error| super::read_error(&full, error))?;
    let text = process::strict(&bytes)?;
    match policy::path_manifest(&text.encode_utf16().collect::<Vec<_>>()) {
        0 => Ok(text.split_terminator('\0').map(str::to_owned).collect()),
        1 => Err(format!(
            "expected a NUL-terminated path manifest: {}",
            path.display()
        )),
        2 => Err(format!("empty path in manifest: {}", path.display())),
        _ => Err("invalid native path manifest result".into()),
    }
}

/// Parse the manifest before resolving the archive. A supplied pin takes
/// part in the protected comparison, but is not a semantic Lean change.
/// The caller owns the original archive comparison and its failures.
pub fn read_changed_paths(
    manifest: &Path,
    prepared: Option<&Prepared>,
    compare_archive: impl FnOnce(&str) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    let mut supplied = read_manifest(manifest)?;
    let pin = supplied.iter().any(|s| s == git::PIN);
    if pin {
        let Some(base) = prepared else {
            return Err("a tools release change requires a base commit".into());
        };
        supplied.retain(|path| !git_release::tool(path));
        if let Some(paths) = &base.retired {
            supplied.extend_from_slice(paths);
        } else {
            supplied.extend(compare_archive(&base.revision)?);
        }
    }
    git::validate_changes(supplied.iter())?;
    if let Some(base) = prepared {
        let expected = git_release::changed_paths(&base.changes);
        let units = |path: &String| path.encode_utf16().collect::<Vec<_>>();
        if !report_agreement::protected_paths_match([
            expected.map(units).collect(),
            supplied.iter().map(units).collect(),
        ]) {
            return Err("changed-path manifest differs from the protected-base delta".into());
        }
    }
    if pin {
        supplied.retain(|path| path != git::PIN);
    }
    Ok(supplied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_release::Changes;
    use std::cell::Cell;

    fn comparison(rows: &[(&str, u8)]) -> git::Prepared {
        git::Prepared {
            revision: "ab".repeat(20),
            changes: rows
                .iter()
                .map(|&(p, k)| (p.to_owned(), k))
                .collect::<Changes>(),
            retired: None,
            git_changes_before_release_expansion: None,
            retired_archive: None,
        }
    }

    fn unexpected(_: &str) -> Result<Vec<String>> {
        panic!("unexpected archive comparison")
    }

    #[test]
    fn file_errors_use_the_full_path_and_manifest_errors_keep_the_argument() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let nested = root.join("absent/../list");
        assert_eq!(
            read_manifest(&nested).unwrap_err(),
            format!("Could not find file '{}'.", root.join("list").display())
        );
        fs::write(root.join("list"), b"path").unwrap();
        assert_eq!(
            read_manifest(&nested).unwrap_err(),
            format!(
                "expected a NUL-terminated path manifest: {}",
                nested.display()
            )
        );
        let folder = root.join("absent/../");
        assert_eq!(
            read_manifest(&folder).unwrap_err(),
            format!("Access to the path '{}/' is denied.", root.display())
        );
        fs::write(root.join("list"), b"path\0").unwrap();
        assert_eq!(read_manifest(&nested).unwrap(), ["path"]);
        assert_eq!(read_manifest(&root.join("list/.")).unwrap(), ["path"]);
    }

    #[test]
    fn input_errors_precede_path_validation_and_comparison() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paths");
        let read = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            read_changed_paths(&path, None, unexpected)
        };
        assert!(read(b"").unwrap().is_empty());
        assert_eq!(read("z\0雪\0".as_bytes()).unwrap(), ["z", "雪"]);
        assert_eq!(
            read(b"\0\xff").unwrap_err(),
            process::strict(b"\0\xff").unwrap_err()
        );
        assert_eq!(
            read(b"\0a").unwrap_err(),
            format!(
                "expected a NUL-terminated path manifest: {}",
                path.display()
            )
        );
        assert_eq!(
            read(b"a\0\0").unwrap_err(),
            format!("empty path in manifest: {}", path.display())
        );
        assert_eq!(
            read(b"a/../b\0").unwrap_err(),
            "Invalid raw changed path: a/../b (Parameter 'entries')"
        );
        for (data, duplicate) in [(b"A\0a\0", "a"), (b"A\0A\0", "A")] {
            assert_eq!(
                read(data).unwrap_err(),
                format!(
                    "Duplicate or case-colliding changed path: {duplicate} (Parameter 'entries')"
                )
            );
        }
        assert_eq!(
            read(b"../x\0Meta/tools-release.json\0").unwrap_err(),
            "a tools release change requires a base commit"
        );
        assert_eq!(read(b"ok\0").unwrap(), ["ok"]);
    }

    #[test]
    fn only_copy_provenance_is_excluded_and_supplied_order_survives() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paths");
        let base = comparison(&[("src", 3), ("copy", 0), ("old", 2), ("new", 0), ("body", 1)]);
        let read = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            read_changed_paths(&path, Some(&base), unexpected)
        };
        for bytes in [
            b"new\0body\0copy\0old\0src\0".as_slice(),
            b"new\0body\0copy\0",
            b"new\0body\0copy\0OLD\0",
        ] {
            assert_eq!(
                read(bytes).unwrap_err(),
                "changed-path manifest differs from the protected-base delta"
            );
        }
        assert_eq!(
            read(b"new\0body\0copy\0old\0").unwrap(),
            ["new", "body", "copy", "old"]
        );
    }

    #[test]
    fn modified_copy_source_is_required_in_either_git_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paths");
        for data in [b"C100\0src\0copy\0M\0src\0", b"M\0src\0C100\0src\0copy\0"] {
            let mut base = comparison(&[]);
            base.changes = git_release::status(data).unwrap();
            fs::write(&path, b"copy\0").unwrap();
            assert_eq!(
                read_changed_paths(&path, Some(&base), unexpected).unwrap_err(),
                "changed-path manifest differs from the protected-base delta"
            );
            fs::write(&path, b"copy\0src\0").unwrap();
            assert_eq!(
                read_changed_paths(&path, Some(&base), unexpected).unwrap(),
                ["copy", "src"]
            );
        }
    }

    #[test]
    fn retirement_substitutes_members_only_when_the_pin_is_supplied() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paths");
        let mut base = comparison(&[(git::PIN, 2), ("tools/a", 2), ("tools/z", 2), ("x", 1)]);
        base.retired = Some(vec!["tools/z".into(), "tools/a".into()]);
        fs::write(&path, b"tools/a\0x\0tools/z\0").unwrap();
        assert_eq!(
            read_changed_paths(&path, Some(&base), unexpected).unwrap_err(),
            "changed-path manifest differs from the protected-base delta"
        );
        fs::write(&path, b"tools/other\0Meta/tools-release.json\0x\0").unwrap();
        assert_eq!(
            read_changed_paths(&path, Some(&base), unexpected).unwrap(),
            ["x", "tools/z", "tools/a"]
        );
        base.retired = None;
        let called = Cell::new(false);
        assert_eq!(
            read_changed_paths(&path, Some(&base), |revision| {
                assert_eq!(revision, base.revision);
                called.set(true);
                Err("archive read failed".into())
            })
            .unwrap_err(),
            "archive read failed"
        );
        assert!(called.get());
        assert_eq!(
            read_changed_paths(&path, Some(&base), |_| Ok(vec![
                "tools/a".into(),
                "tools/z".into()
            ]))
            .unwrap(),
            ["x", "tools/a", "tools/z"]
        );
    }
}
