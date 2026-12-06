use crate::command::Result;
use crate::policy::{input_admitted, preserve_lock};
use flate2::read::GzDecoder;
use rustix::fd::{AsFd, OwnedFd};
use rustix::fs::{linkat, mkdirat, open, openat, renameat, unlinkat, AtFlags, Mode, OFlags};
use rustix::io::Errno;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const READ: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);
static NEXT: AtomicU64 = AtomicU64::new(0);
fn unique() -> String {
    format!(
        ".restore-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
fn parent(root: &Path, path: &Path) -> Result<OwnedFd> {
    let mut dir = open(root, DIRECTORY, Mode::empty())?;
    for comp in path.parent().ok_or("missing input parent")?.components() {
        let Component::Normal(name) = comp else {
            return Err("unsafe restore input component".into());
        };
        match mkdirat(&dir, name, Mode::from_raw_mode(0o755)) {
            Ok(()) | Err(Errno::EXIST) => (),
            Err(e) => return Err(e.into()),
        }
        dir = openat(&dir, name, DIRECTORY, Mode::empty())?;
    }
    Ok(dir)
}
fn read_regular(dir: impl AsFd, name: &Path) -> Result<Option<Vec<u8>>> {
    let fd = match openat(dir, name, READ, Mode::empty()) {
        Ok(fd) => fd,
        Err(Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut file = File::from(fd);
    if !file.metadata()?.is_file() {
        return Err(format!("expected regular input {}", name.display()).into());
    }
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    Ok(Some(data))
}
fn install(dir: &OwnedFd, name: &Path, bytes: &[u8]) -> Result<()> {
    let prior = read_regular(dir, name)?;
    if !input_admitted(prior.is_some(), true, prior.as_deref() == Some(bytes)) {
        return Err(format!(
            "contributor file differs from restore input {}",
            name.display()
        )
        .into());
    }
    if prior.is_some() {
        return Ok(());
    }
    let temp = unique();
    let fd = openat(
        dir,
        temp.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o644),
    )?;
    let result = (|| -> Result<()> {
        File::from(fd).write_all(bytes)?;
        linkat(dir, temp.as_str(), dir, name, AtFlags::empty())?;
        Ok(())
    })();
    unlinkat(dir, temp.as_str(), AtFlags::empty())?;
    result
}
pub struct Solution {
    pub assets: Vec<PathBuf>,
    locks: BTreeMap<PathBuf, Vec<u8>>,
}
impl Solution {
    pub fn project(root: &Path, compressed: &[u8]) -> Result<Self> {
        let mut entries = BTreeSet::new();
        let mut result = Self {
            assets: Vec::new(),
            locks: BTreeMap::new(),
        };
        for item in tar::Archive::new(GzDecoder::new(compressed)).entries()? {
            let mut item = item?;
            let raw = item.path_bytes().into_owned();
            let text = std::str::from_utf8(&raw)?;
            let path = PathBuf::from(text);
            if !item.header().entry_type().is_file()
                || !text.starts_with("tools/")
                || text
                    .split('/')
                    .any(|s| s.is_empty() || s == "." || s == "..")
                || !entries.insert(path.clone())
            {
                return Err(format!("invalid restore archive entry {text}").into());
            }
            let dir = parent(root, &path)?;
            let name = Path::new(path.file_name().ok_or("missing restore filename")?);
            let mut data = Vec::new();
            item.read_to_end(&mut data)?;
            install(&dir, name, &data)?;
            if name == Path::new("packages.lock.json") {
                result.locks.insert(path, data);
            } else if path.extension().is_some_and(|e| e == "csproj") {
                result.assets.push(
                    root.join(path.parent().unwrap())
                        .join("obj/project.assets.json"),
                );
            }
        }
        if result.assets.is_empty() {
            return Err("restore archive has no projects".into());
        }
        Ok(result)
    }
    pub fn recover(&self, root: &Path) -> Result<()> {
        for (path, expected) in &self.locks {
            let dir = parent(root, path)?;
            let name = Path::new(path.file_name().unwrap());
            let prior = read_regular(&dir, name)?;
            if preserve_lock(prior.is_some(), prior.as_ref() == Some(expected)) {
                // Reserve a private sibling directory so the retained file cannot clobber user bytes.
                let bucket = tempfile::Builder::new()
                    .prefix(".failed-restore-")
                    .tempdir_in(root.join(path.parent().unwrap()))?
                    .keep();
                let dest = open(&bucket, DIRECTORY, Mode::empty())?;
                renameat(&dir, name, &dest, name)?;
                eprintln!("Preserved changed lock at {}", bucket.join(name).display());
            }
            install(&dir, name, expected)?;
        }
        Ok(())
    }
}
pub fn check_outputs(obj: &Path) -> Result<()> {
    match fs::symlink_metadata(obj) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Ok(m) if m.is_dir() => (),
        Ok(_) => return Err(format!("occupied restore output {}", obj.display()).into()),
        Err(e) => return Err(e.into()),
    }
    for e in fs::read_dir(obj)? {
        let e = e?;
        let kind = e.file_type()?;
        if kind.is_symlink() {
            return Err(format!("symlink in restore output {}", e.path().display()).into());
        }
        if kind.is_dir() {
            check_outputs(&e.path())?
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_conflict_and_interrupted_lock_repair_preserve_the_changed_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let relative = PathBuf::from("tools/project/packages.lock.json");
        let fd = parent(temp.path(), &relative).unwrap();
        let name = Path::new("packages.lock.json");
        install(&fd, name, b"pinned").unwrap();
        fs::write(temp.path().join(&relative), b"modified").unwrap();
        assert!(install(&fd, name, b"pinned").is_err());
        let solution = Solution {
            assets: Vec::new(),
            locks: BTreeMap::from([(relative.clone(), b"pinned".to_vec())]),
        };
        solution.recover(temp.path()).unwrap();
        assert_eq!(fs::read(temp.path().join(&relative)).unwrap(), b"pinned");
        let dirs: Vec<_> = fs::read_dir(temp.path().join(relative.parent().unwrap()))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|entry| entry.is_dir())
            .collect();
        assert_eq!(dirs.len(), 1);
        assert_eq!(fs::read(dirs[0].join(name)).unwrap(), b"modified");
    }
}
