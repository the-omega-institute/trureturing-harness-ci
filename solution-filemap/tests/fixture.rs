use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use tempfile::tempdir_in;
use trureturing_solution_filemap::{Git, Result, fixture};

const MAP: &str = "Meta/FILEMAP.toml";
const BASE: &str = "d51db8586676b5dad1a304791accc57478e0c288";

#[derive(Default)]
struct MockGit {
    replies: HashMap<Vec<String>, Vec<u8>>,
    applied: RefCell<Vec<Vec<u8>>>,
}

impl MockGit {
    fn reply(mut self, args: &[&str], bytes: impl Into<Vec<u8>>) -> Self {
        self.replies.insert(
            args.iter().map(|arg| (*arg).to_owned()).collect(),
            bytes.into(),
        );
        self
    }
}

impl Git for MockGit {
    fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
        self.replies
            .get(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
            .cloned()
            .ok_or_else(|| format!("unexpected mock Git read: {args:?}").into())
    }

    fn apply(&self, patch: &[u8]) -> Result<()> {
        self.applied.borrow_mut().push(patch.to_vec());
        Err("mock patch application must not be reached by rejection tests".into())
    }
}

fn base_git() -> MockGit {
    MockGit::default()
        .reply(
            ["ls-tree", "HEAD", "--", MAP].as_slice(),
            format!("100644 blob {BASE}\t{MAP}\n"),
        )
        .reply(
            ["ls-files", "--stage", "--", MAP].as_slice(),
            format!("100644 {BASE} 0\t{MAP}\n"),
        )
        .reply(
            ["hash-object", "--no-filters", "--", MAP].as_slice(),
            format!("{BASE}\n"),
        )
}

fn base_map(root: &Path) -> Result<()> {
    fs::create_dir_all(root.join("Meta"))?;
    fs::write(root.join(MAP), b"base")?;
    Ok(())
}

#[test]
fn prepare_rejects_retired_bundle_before_patch_lookup() -> Result<()> {
    let dir = tempdir_in(std::env::temp_dir().canonicalize()?)?;
    base_map(dir.path())?;
    fs::write(dir.path().join("Meta/tools-release.json"), b"old")?;
    let git = base_git();
    let error = fixture::prepare(dir.path(), &git, "revision").expect_err("old bundle must reject");
    assert!(error.to_string().contains("retired tools pin"));
    assert!(git.applied.borrow().is_empty());
    Ok(())
}

#[test]
fn prepare_rejects_linked_map_before_apply() -> Result<()> {
    let dir = tempdir_in(std::env::temp_dir().canonicalize()?)?;
    fs::create_dir_all(dir.path().join("Meta"))?;
    let target = dir.path().join("target");
    fs::write(&target, b"base")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, dir.path().join(MAP))?;
    #[cfg(unix)]
    {
        let git = base_git();
        let error =
            fixture::prepare(dir.path(), &git, "revision").expect_err("linked map must reject");
        assert!(
            error.to_string().contains("regular file")
                || error.to_string().contains("link ancestor")
        );
    }
    Ok(())
}

#[test]
fn prepare_rejects_patch_that_is_not_the_fixed_pair() -> Result<()> {
    let dir = tempdir_in(std::env::temp_dir().canonicalize()?)?;
    base_map(dir.path())?;
    let git = base_git()
        .reply(
            ["ls-tree", "revision", "--", "Meta/solution-filemap.patch"].as_slice(),
            b"100644 blob deadbeef\tMeta/solution-filemap.patch\n".to_vec(),
        )
        .reply(
            ["cat-file", "blob", "revision:Meta/solution-filemap.patch"].as_slice(),
            b"diagnostic mismatch".to_vec(),
        );
    let error =
        fixture::prepare(dir.path(), &git, "revision").expect_err("mismatched patch must reject");
    assert!(error.to_string().contains("fixed diagnostic"));
    assert!(git.applied.borrow().is_empty());
    Ok(())
}

#[test]
fn check_rejects_old_bundle_before_paired_read() -> Result<()> {
    let dir = tempdir_in(std::env::temp_dir().canonicalize()?)?;
    base_map(dir.path())?;
    fs::write(dir.path().join("Meta/tools-release.json"), b"old")?;
    let git = base_git();
    let error = fixture::check(dir.path(), &git).expect_err("old bundle must reject");
    assert!(error.to_string().contains("retired tools pin"));
    Ok(())
}
