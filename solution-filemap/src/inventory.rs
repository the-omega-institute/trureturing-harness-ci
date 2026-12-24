//! Observe the two Git inventories and the corresponding Unix filesystem entries.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

use sha2::{Digest, Sha256};

use crate::{Git, Result};

fn records(bytes: &[u8]) -> Result<impl Iterator<Item = &[u8]>> {
    let mut rows = bytes.split(|&byte| byte == 0);
    if rows.next_back() != Some(&[][..]) {
        return Err("unterminated ls-files record".into());
    }
    Ok(rows)
}

fn relative(name: &[u8]) -> Result<&Path> {
    // Path::components normalizes repeated separators and interior dots.
    if name
        .split(|&byte| byte == b'/')
        .any(|part| matches!(part, b"" | b"." | b"..") || part.eq_ignore_ascii_case(b".git"))
    {
        return Err(format!("invalid ls-files path {:?}", OsStr::from_bytes(name)).into());
    }
    Ok(Path::new(OsStr::from_bytes(name)))
}

fn index_paths(stage: &[u8]) -> Result<HashSet<&[u8]>> {
    let mut indexed = HashSet::new();
    for row in records(stage)? {
        // Only the first tab separates the index header from the raw name.
        let tab = row
            .iter()
            .position(|&byte| byte == b'\t')
            .ok_or("missing index path")?;
        let mut header = std::str::from_utf8(&row[..tab])?.split(' ');
        let mode = header.next();
        let oid = header.next().ok_or("missing index object id")?;
        if !matches!(mode, Some("100644" | "100755" | "120000"))
            || !matches!(oid.len(), 40 | 64)
            || !oid
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || header.next() != Some("0")
            || header.next().is_some()
        {
            return Err("invalid or unmerged index entry".into());
        }
        let name = &row[tab + 1..];
        relative(name)?;
        if !indexed.insert(name) {
            return Err("duplicate index path".into());
        }
    }
    Ok(indexed)
}

fn entry(root: &Path, path: &Path) -> Result<Option<fs::Metadata>> {
    let mut current = root.to_path_buf();
    let mut parts = path.iter().peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if parts.peek().is_none() {
            return Ok(Some(metadata));
        }
        if !metadata.is_dir() {
            return Err(format!("non-directory or symlink ancestor {current:?}").into());
        }
    }
    Err("empty inventory path".into())
}

fn content(root: &Path, path: &Path, metadata: &fs::Metadata) -> Result<[u8; 32]> {
    let full = root.join(path);
    if metadata.is_symlink() {
        let target = fs::read_link(&full)?;
        let mut depth = path.iter().count() - 1;
        for part in target.components() {
            match part {
                Component::Normal(_) => depth += 1,
                Component::CurDir => {}
                Component::ParentDir if depth > 0 => depth -= 1,
                _ => return Err(format!("link target outside checkout at {path:?}").into()),
            }
        }
        return Ok(Sha256::digest(target.as_os_str().as_bytes()).into());
    }
    if !metadata.is_file() {
        return Err(format!("non-regular inventory entry {path:?}").into());
    }
    let mut file = fs::File::open(full)?;
    let mut digest = Sha256::new();
    let mut bytes = [0; 16384];
    loop {
        let size = file.read(&mut bytes)?;
        if size == 0 {
            return Ok(digest.finalize().into());
        }
        digest.update(&bytes[..size]);
    }
}

/// Hash raw index records and all Git-visible working entries in Git's output order.
/// The index is length-prefixed. Each NUL-terminated path has a four-byte mode,
/// followed by a 32-byte content digest unless the mode is zero (absent).
pub fn snapshot(root: &Path, git: &dyn Git) -> Result<[u8; 32]> {
    let root = root.canonicalize()?;
    if !fs::metadata(&root)?.is_dir() {
        return Err("inventory root is not a directory".into());
    }

    let stage = git.read(&["ls-files", "--stage", "-z"])?;
    let mut indexed = index_paths(&stage)?;
    let names = git.read(&[
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
    ])?;
    let mut seen = HashSet::new();
    let mut tree = Sha256::new();
    tree.update((stage.len() as u64).to_be_bytes());
    tree.update(&stage);
    for name in records(&names)? {
        let path = relative(name)?;
        if !seen.insert(name) {
            return Err(format!("duplicate inventory path {path:?}").into());
        }
        indexed.remove(name);
        tree.update(name);
        tree.update([0]);
        match entry(&root, path)? {
            None => tree.update(0u32.to_be_bytes()),
            Some(metadata) => {
                tree.update(metadata.mode().to_be_bytes());
                tree.update(content(&root, path, &metadata)?);
            }
        }
    }
    if !indexed.is_empty() {
        return Err("inventory omitted an indexed path".into());
    }
    Ok(tree.finalize().into())
}
