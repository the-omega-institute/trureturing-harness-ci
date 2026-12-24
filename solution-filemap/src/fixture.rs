use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{Git, Result};

const MAP: &str = "Meta/FILEMAP.toml";
const PATCH: &str = "Meta/solution-filemap.patch";
const BASE: &str = "d51db8586676b5dad1a304791accc57478e0c288";
const PATCH_SHA256: &str = "65225ff93ead3914f59816fc156a7a5b26622213c7b989852a318b6b6b8ec5ce";
const PAIRED: &str = "927e2704ea7f7905d378609c76d15355135cb29074aa5732d5d413b1adb69ff4";

fn failure(message: impl Into<String>) -> Box<dyn std::error::Error> {
    io::Error::other(message.into()).into()
}

fn require(condition: bool, message: impl Into<String>) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(failure(message))
    }
}

fn absolute_without_links(path: &Path, name: &str) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let canonical = path
        .canonicalize()
        .map_err(|error| failure(format!("{name} cannot be canonicalized: {error}")))?;
    require(canonical == absolute, format!("{name} has a link ancestor"))?;
    Ok(absolute)
}

#[cfg(unix)]
fn executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &fs::Metadata) -> bool {
    false
}

fn regular_map(root: &Path) -> Result<PathBuf> {
    absolute_without_links(root, "solution root")?;
    let map = root.join(MAP);
    let absolute = absolute_without_links(&map, MAP)?;
    let metadata = fs::symlink_metadata(&map)?;
    require(
        metadata.is_file() && !metadata.file_type().is_symlink(),
        format!("{MAP} is not a regular file"),
    )?;
    require(
        !executable(&metadata),
        format!("{MAP} must not be executable"),
    )?;
    Ok(absolute)
}

fn reject_old_bundle(root: &Path) -> Result<()> {
    match fs::symlink_metadata(root.join("Meta/tools-release.json")) {
        Ok(_) => Err(failure("retired tools pin is present")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn verify_base_git(root: &Path, git: &dyn Git, worktree_hash: bool) -> Result<()> {
    let _ = regular_map(root)?;
    reject_old_bundle(root)?;
    let tree = format!("100644 blob {BASE}\t{MAP}\n");
    require(
        git.read(&["ls-tree", "HEAD", "--", MAP])? == tree.as_bytes(),
        "HEAD FILEMAP is not the fixed base",
    )?;
    let index = format!("100644 {BASE} 0\t{MAP}\n");
    require(
        git.read(&["ls-files", "--stage", "--", MAP])? == index.as_bytes(),
        "index FILEMAP is not the fixed base",
    )?;
    if worktree_hash {
        require(
            git.read(&["hash-object", "--no-filters", "--", MAP])?
                == format!("{BASE}\n").as_bytes(),
            "worktree FILEMAP is not the fixed base",
        )?;
    }
    Ok(())
}

fn verify_paired(root: &Path) -> Result<()> {
    let map = regular_map(root)?;
    let digest = crate::digest(&fs::read(map)?);
    require(digest == PAIRED, "FILEMAP is not the paired result")
}

pub fn prepare(root: &Path, git: &dyn crate::Git, revision: &str) -> crate::Result<()> {
    verify_base_git(root, git, true)?;
    require(
        !revision.is_empty() && !revision.contains('\0'),
        "invalid source revision",
    )?;
    let entry = git.read(&["ls-tree", revision, "--", PATCH])?;
    require(
        std::str::from_utf8(&entry).ok().is_some_and(|value| {
            value.starts_with("100644 blob ") && value.ends_with(&format!("\t{PATCH}\n"))
        }),
        "missing or invalid solution FILEMAP patch",
    )?;
    let revision_patch = format!("{revision}:{PATCH}");
    let patch = git.read(&["cat-file", "blob", &revision_patch])?;
    require(
        crate::digest(&patch) == PATCH_SHA256,
        "solution FILEMAP patch does not match the fixed diagnostic",
    )?;
    git.apply(&patch)?;
    verify_paired(root)
}

pub fn check(root: &Path, git: &dyn crate::Git) -> crate::Result<()> {
    verify_base_git(root, git, false)?;
    verify_paired(root)
}
