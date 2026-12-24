use std::cell::Cell;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use tempfile::tempdir;
use trureturing_solution_filemap::{Git, Result, inventory::snapshot};

const STAGE: &[&str] = &["ls-files", "--stage", "-z"];
const PATHS: &[&str] = &[
    "ls-files",
    "--cached",
    "--others",
    "--exclude-standard",
    "-z",
];
const ENTRY: &[u8] = b"100644 0123456789012345678901234567890123456789 0\t";

struct Inventory<'a> {
    stage: &'a [u8],
    paths: &'a [u8],
    reads: Cell<usize>,
    fail: Option<usize>,
}

impl<'a> Inventory<'a> {
    fn new(stage: &'a [u8], paths: &'a [u8]) -> Self {
        Self {
            stage,
            paths,
            reads: Cell::new(0),
            fail: None,
        }
    }
}

impl Git for Inventory<'_> {
    fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
        let call = self.reads.get();
        self.reads.set(call + 1);
        let (expected, bytes) = match call {
            0 => (STAGE, self.stage),
            1 => (PATHS, self.paths),
            _ => panic!("unexpected read: {args:?}"),
        };
        assert_eq!(args, expected);
        if self.fail == Some(call) {
            return Err("mock Git read failed".into());
        }
        Ok(bytes.to_vec())
    }

    fn apply(&self, _: &[u8]) -> Result<()> {
        panic!("a snapshot must not apply a patch")
    }
}

fn observe(root: &Path, stage: &[u8], paths: &[u8]) -> Result<[u8; 32]> {
    let git = Inventory::new(stage, paths);
    let digest = snapshot(root, &git)?;
    assert_eq!(git.reads.get(), 2);
    Ok(digest)
}

#[test]
fn index_and_worktree_changes_are_independent_and_reversible() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let file = root.join("tracked");
    let paths = b"tracked\0";
    let stage = [ENTRY, paths].concat();
    fs::write(&file, b"one\0")?;
    let original = observe(root, &stage, paths)?;

    let mut restaged = stage.clone();
    restaged[7] = b'a';
    assert_ne!(original, observe(root, &restaged, paths)?);
    restaged = stage.clone();
    restaged[..6].copy_from_slice(b"100755");
    assert_ne!(original, observe(root, &restaged, paths)?);
    assert_ne!(original, observe(root, b"", paths)?);

    fs::write(&file, b"two\0")?;
    assert_ne!(original, observe(root, &stage, paths)?);
    fs::write(&file, b"one\0")?;
    let perms = fs::metadata(&file)?.permissions();
    fs::set_permissions(&file, fs::Permissions::from_mode(perms.mode() ^ 0o100))?;
    assert_ne!(original, observe(root, &stage, paths)?);
    fs::set_permissions(&file, perms)?;
    assert_eq!(original, observe(root, &stage, paths)?);
    Ok(())
}

#[test]
fn missing_empty_and_untracked_inputs_remain_distinct() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let paths = b"sub/item\0";
    let stage = [ENTRY, paths].concat();
    let missing = observe(root, &stage, paths)?;
    fs::create_dir(root.join("sub"))?;
    assert_eq!(missing, observe(root, &stage, paths)?);
    fs::write(root.join("sub/item"), b"")?;
    let empty = observe(root, &stage, paths)?;
    assert_ne!(missing, empty);
    fs::write(root.join("extra"), b"one")?;
    let both = b"extra\0sub/item\0";
    let added = observe(root, &stage, both)?;
    assert_ne!(empty, added);
    fs::write(root.join("extra"), b"two")?;
    assert_ne!(added, observe(root, &stage, both)?);
    fs::remove_file(root.join("sub/item"))?;
    assert_eq!(missing, observe(root, &stage, paths)?);
    Ok(())
}

#[test]
fn names_are_raw_bytes_in_both_lists() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let mut digests = Vec::new();
    // APFS rejects ill-formed UTF-8 at creation. Keep byte sequences on Linux.
    let names: Vec<&[u8]> = vec![" sub/ a\tb\n中 ".as_bytes(), " sub/ a\tb\n文 ".as_bytes()];
    #[cfg(target_os = "linux")]
    let names = [
        names,
        vec![b" sub/ a\tb\n\xfe ".as_slice(), b" sub/ a\tb\n\xff "],
    ]
    .concat();
    for raw in names {
        let path = root.join(OsStr::from_bytes(raw));
        fs::create_dir_all(root.join(" sub"))?;
        fs::write(&path, b"same")?;
        let paths = [raw, b"\0"].concat();
        let stage = [ENTRY, &paths].concat();
        let digest = observe(root, &stage, &paths)?;
        assert_ne!(digest, observe(root, b"", &paths)?);
        digests.push(observe(root, b"", &paths)?);
    }
    assert_eq!(
        digests
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        digests.len()
    );
    Ok(())
}

#[test]
fn links_bind_the_target_bytes_without_reading_the_referent() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let link = root.join("link");
    let target = OsStr::from_bytes("target 中".as_bytes());
    let paths = b"link\0";
    symlink(target, &link)?;
    let dangling = observe(root, b"", paths)?;
    fs::write(root.join(target), b"content")?;
    assert_eq!(dangling, observe(root, b"", paths)?);
    fs::remove_file(&link)?;
    symlink(OsStr::from_bytes("target 文".as_bytes()), &link)?;
    assert_ne!(dangling, observe(root, b"", paths)?);
    fs::remove_file(&link)?;
    fs::write(&link, "target 中".as_bytes())?;
    assert_ne!(dangling, observe(root, b"", paths)?);
    Ok(())
}

#[test]
fn rejects_linked_ancestors_even_for_missing_children_and_in_tree_aliases() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("real"))?;
    symlink("real", root.join("alias"))?;
    assert!(observe(root, b"", b"alias/missing\0").is_err());
    fs::write(root.join("real/item"), b"data")?;
    assert!(observe(root, b"", b"alias/item\0").is_err());
    assert!(observe(root, b"", b"real\0").is_err());
    assert!(observe(root, b"", b"real/item/sub\0").is_err());
    Ok(())
}

#[test]
fn rejects_unsafe_or_malformed_path_records() -> Result<()> {
    let dir = tempdir()?;
    for bad in [
        b"unterminated".as_slice(),
        b"\0",
        b"a\0\0",
        b"a\0a\0",
        b"/abs\0",
        b"../other\0",
        b"sub/../item\0",
        b"sub//item\0",
        b"./file\0",
        b"file/\0",
    ] {
        assert!(observe(dir.path(), b"", bad).is_err(), "{bad:?}");
        let stage = [ENTRY, bad].concat();
        assert!(observe(dir.path(), &stage, b"ok\0").is_err(), "{bad:?}");
    }
    Ok(())
}

#[test]
fn rejects_truncated_malformed_and_inconsistent_index_data() -> Result<()> {
    let dir = tempdir()?;
    let row = [ENTRY, b"item\0"].concat();
    for bad in [
        b"\0".as_slice(),
        b"item\0",
        b"100644 deadbeef 0\titem\0",
        b"100644 012345678901234567890123456789012345678x 0\titem\0",
        b"160000 0123456789012345678901234567890123456789 0\titem\0",
        b"100644 0123456789012345678901234567890123456789 9\titem\0",
        &row[..row.len() - 1],
    ] {
        assert!(observe(dir.path(), bad, b"item\0").is_err(), "{bad:?}");
    }
    assert!(observe(dir.path(), &row, b"other\0").is_err());
    assert!(observe(dir.path(), &row.repeat(2), b"item\0").is_err());
    Ok(())
}

#[test]
fn propagates_either_git_error_without_fallback() -> Result<()> {
    let dir = tempdir()?;
    for fail in 0..2 {
        let mut git = Inventory::new(b"", b"");
        git.fail = Some(fail);
        let error = snapshot(dir.path(), &git).unwrap_err();
        assert_eq!(error.to_string(), "mock Git read failed");
        assert_eq!(git.reads.get(), fail + 1);
    }
    Ok(())
}

#[test]
fn rejects_escaping_links_but_preserves_raw_relative_targets() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("sub"))?;
    let link = root.join("sub/link");
    let name = b"sub/link\0";
    for target in ["/outside", "../../outside"] {
        symlink(target, &link)?;
        assert!(observe(root, b"", name).is_err());
        fs::remove_file(&link)?;
    }
    symlink("../item", &link)?;
    let direct = observe(root, b"", name)?;
    fs::remove_file(&link)?;
    symlink(".././item", &link)?;
    assert_ne!(direct, observe(root, b"", name)?);
    Ok(())
}

#[test]
fn empty_inventory_and_missing_record_have_distinct_framing() -> Result<()> {
    use sha2::{Digest, Sha256};

    let dir = tempdir()?;
    let root = dir.path();
    let empty: [u8; 32] = Sha256::digest(0u64.to_be_bytes()).into();
    assert_eq!(observe(root, b"", b"")?, empty);
    let paths = b"missing\0";
    let stage = [ENTRY, paths].concat();
    let mut expected = Sha256::new();
    expected.update((stage.len() as u64).to_be_bytes());
    expected.update(&stage);
    expected.update(paths);
    expected.update(0u32.to_be_bytes());
    let missing: [u8; 32] = expected.finalize().into();
    assert_eq!(observe(root, &stage, paths)?, missing);
    assert_ne!(empty, missing);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn non_utf8_link_targets_are_distinct_and_reversible() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let link = root.join("link");
    let paths = b"link\0";
    let stage = b"120000 0123456789012345678901234567890123456789 0\tlink\0";
    let first = OsStr::from_bytes(b"target \xfe");
    let second = OsStr::from_bytes(b"target \xff");
    symlink(first, &link)?;
    let before = observe(root, stage, paths)?;
    fs::remove_file(&link)?;
    symlink(second, &link)?;
    assert_ne!(before, observe(root, stage, paths)?);
    fs::remove_file(&link)?;
    symlink(first, &link)?;
    assert_eq!(before, observe(root, stage, paths)?);
    Ok(())
}
