//! Fresh architecture inputs. Catalog selection belongs to the caller.
#![forbid(unsafe_code)]

mod git;
pub use git::ToolListing;
mod links;
mod policy;
mod projection;
mod release;
#[cfg(test)]
#[path = "../tests/cases/mod.rs"]
mod tests;

use std::collections::HashSet;
use std::io::Read;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::{fmt, fs, io};

/// One logical key and the physical path selected by the checkout or catalog.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct File {
    pub relative_path: String,
    pub full_path: PathBuf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureKind {
    Argument,
    DirectoryNotFound,
    FileNotFound,
    UnauthorizedAccess,
    Io,
    InvalidOperation,
    InvalidData,
    DecoderFallback,
    Json,
    KeyNotFound,
    Timeout,
    Process,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Failure {}
pub type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
    fn invalid(message: impl Into<String>) -> Self {
        Self::new(FailureKind::InvalidOperation, message)
    }
    fn data(message: impl Into<String>) -> Self {
        Self::new(FailureKind::InvalidData, message)
    }
    fn io(path: &Path, e: io::Error) -> Self {
        use io::ErrorKind::*;
        let p = path.display();
        match e.kind() {
            NotFound if path.parent().is_some_and(Path::is_dir) => Self::new(
                FailureKind::FileNotFound,
                format!("Could not find file '{p}'."),
            ),
            NotFound | NotADirectory => Self::new(
                FailureKind::DirectoryNotFound,
                format!("Could not find a part of the path '{p}'."),
            ),
            PermissionDenied | IsADirectory => Self::new(
                FailureKind::UnauthorizedAccess,
                format!("Access to the path '{p}' is denied."),
            ),
            _ => Self::new(FailureKind::Io, format!("{p}: {e}")),
        }
    }
}

/// Return the absolute lookup path used for the current checkout and file reads.
/// Path.GetFullPath cancels parent components before following directory links.
/// Git queries that require the original spelling still receive that spelling.
pub fn probe_root(root: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(root).map_err(|e| Failure::io(root, e))?;
    if !absolute
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return Ok(absolute);
    }
    let parts: Vec<_> = absolute.components().skip(1).collect();
    let parents: Vec<_> = parts
        .iter()
        .map(|part| *part == std::path::Component::ParentDir)
        .collect();
    let mut normalized = PathBuf::from("/");
    for i in policy::root_parts(&parents) {
        normalized.push(parts[i]);
    }
    Ok(normalized)
}

// Existence uses the full lexical path. Consumers receive the original spelling.
fn inventory_file(root: &Path, base: &Path, name: &str, effective: bool) -> Option<File> {
    let path = base.join(name);
    policy::present(effective, effective && exists(&path)).then(|| File {
        relative_path: name.to_owned(),
        full_path: if root.as_os_str() == base.as_os_str() {
            path
        } else {
            root.join(name)
        },
    })
}

/// Validate the caller's explicit checkout without canonicalizing its spelling.
pub fn find_root(checkout: &Path) -> Result<PathBuf> {
    if !checkout.is_absolute() || !probe_root(checkout).is_ok_and(|base| base.is_dir()) {
        return Err(Failure::new(
            FailureKind::DirectoryNotFound,
            format!(
                "Expected an absolute architecture test checkout at '{}'.",
                checkout.display()
            ),
        ));
    }
    Ok(checkout.to_owned())
}

/// Direct lookup has the opposite precedence to enumeration. A hit requires no checkout I/O.
pub fn file_path(checkout: &Path, registered: &[File], relative: &str) -> Result<PathBuf> {
    let keys: Vec<_> = registered
        .iter()
        .map(|f| f.relative_path.as_bytes())
        .collect();
    if let Some(index) = policy::lookup(&keys, relative.as_bytes()) {
        return Ok(registered[index].full_path.clone());
    }
    Ok(find_root(checkout)?.join(relative))
}

/// Execute one query at a time against the invoking checkout. The runner
/// supplies the same resolved Git program as the copy and cold-build cases.
#[derive(Clone, Copy)]
pub struct Checkout<'a> {
    pub root: &'a Path,
    pub registered: &'a [File],
    pub git: &'a Path,
}

impl Checkout<'_> {
    fn inventory<'a>(&'a self, cancelled: &'a AtomicUsize) -> Result<git::System<'a>> {
        find_root(self.root)?;
        if !self.git.is_absolute() {
            return Err(Failure::new(
                FailureKind::Process,
                "expected an absolute Git executable",
            ));
        }
        Ok(git::System(self.git, Some(cancelled)))
    }

    pub fn enumerate(&self) -> Result<Vec<File>> {
        self.enumerate_cancellable(&AtomicUsize::new(0))
    }

    /// Like enumerate, with a caller-owned cancellation flag for Git.
    pub fn enumerate_cancellable(&self, cancelled: &AtomicUsize) -> Result<Vec<File>> {
        current(
            self.root,
            self.root,
            self.registered,
            &self.inventory(cancelled)?,
        )
    }

    pub fn enumerate_declared(&self, prefix: &str) -> Result<Vec<File>> {
        self.enumerate_declared_cancellable(prefix, &AtomicUsize::new(0))
    }

    /// Like enumerate_declared, with a caller-owned cancellation flag for Git.
    pub fn enumerate_declared_cancellable(
        &self,
        prefix: &str,
        cancelled: &AtomicUsize,
    ) -> Result<Vec<File>> {
        declared(
            self.root,
            self.root,
            self.registered,
            prefix,
            &self.inventory(cancelled)?,
        )
    }

    pub fn enumerate_tracked(&self) -> Result<Vec<File>> {
        self.enumerate_tracked_cancellable(&AtomicUsize::new(0))
    }

    /// Like enumerate_tracked, with a caller-owned cancellation flag for Git.
    pub fn enumerate_tracked_cancellable(&self, cancelled: &AtomicUsize) -> Result<Vec<File>> {
        tracked(self.root, &self.inventory(cancelled)?)
    }
}

/// Read a selected file as a regular file at its lexical absolute path.
/// The inventory keeps the original spelling for identity and diagnostics.
pub fn read_input(path: &Path) -> Result<Vec<u8>> {
    read_body(&probe_root(path)?)
}

/// Read the complete candidate and append missing registered keys in caller order.
pub fn enumerate(root: &Path, checkout: &Path, registered: &[File]) -> Result<Vec<File>> {
    current(
        root,
        checkout,
        registered,
        &git::System(Path::new("git"), None),
    )
}

/// Re-read the complete candidate before applying the literal prefix plus slash.
pub fn enumerate_declared(
    root: &Path,
    checkout: &Path,
    registered: &[File],
    prefix: &str,
) -> Result<Vec<File>> {
    declared(
        root,
        checkout,
        registered,
        prefix,
        &git::System(Path::new("git"), None),
    )
}

fn declared(
    root: &Path,
    checkout: &Path,
    registered: &[File],
    prefix: &str,
    git: &dyn git::Git,
) -> Result<Vec<File>> {
    let mut files = current(root, checkout, registered, git)?;
    files.retain(|f| policy::declared(f.relative_path.as_bytes(), prefix.as_bytes()));
    Ok(files)
}

/// The engine's topology input. Registration appends its own missing sources later.
pub fn enumerate_tracked(root: &Path) -> Result<Vec<File>> {
    tracked(root, &git::System(Path::new("git"), None))
}

/// As in `enumerate_tracked`, with a caller-owned cancellation flag for Git.
/// A nonzero value stops the Git query and uses the same process group
/// cleanup and direct child wait as a timeout. No signal handlers are installed.
pub fn enumerate_tracked_cancellable(
    root: &Path,
    cancelled: &std::sync::atomic::AtomicUsize,
) -> Result<Vec<File>> {
    tracked(root, &git::System(Path::new("git"), Some(cancelled)))
}

fn current(
    root: &Path,
    checkout: &Path,
    registered: &[File],
    git: &dyn git::Git,
) -> Result<Vec<File>> {
    if root.as_os_str().as_encoded_bytes().is_empty()
        || root.to_str().is_some_and(|s| s.trim().is_empty())
    {
        return Err(Failure::new(
            FailureKind::Argument,
            "Expected a nonempty repositoryRoot.",
        ));
    }
    let mut files = projection::read(root, git)?;
    // Path equality collapses dots and repeated separators. Checkout matching must not.
    let same = policy::equal(
        root.as_os_str().as_encoded_bytes(),
        checkout.as_os_str().as_encoded_bytes(),
    );
    if !registered.is_empty() {
        let mut seen: HashSet<_> = files.iter().map(|f| f.relative_path.as_str()).collect();
        let occupied: Vec<_> = registered
            .iter()
            .map(|f| !seen.insert(f.relative_path.as_str()))
            .collect();
        files.extend(
            policy::additions(same, &occupied)
                .into_iter()
                .map(|i| registered[i].clone()),
        );
    }
    Ok(files)
}

fn tracked(root: &Path, git: &dyn git::Git) -> Result<Vec<File>> {
    // The engine passes the unmodified working directory to the Git process.
    let mut names: Vec<_> = git::index(root, git)?.into_keys().collect();
    let base = probe_root(root)?;
    // This route keeps index/release duplicates. It never asks Git for other files.
    names.extend(release::members(&base)?.into_keys());
    order(&mut names);
    Ok(names
        .iter()
        .filter_map(|name| inventory_file(root, &base, name, true))
        .collect())
}

fn order(names: &mut [String]) {
    names.sort_by_cached_key(|name| Ordinal(name.encode_utf16().collect()));
}

#[derive(Eq, PartialEq)]
struct Ordinal(Vec<u16>);
impl PartialOrd for Ordinal {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Ordinal {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        policy::ordinal(&self.0, &other.0).cmp(&0)
    }
}

fn exists(path: &Path) -> bool {
    let meta = fs::metadata(path);
    policy::file_exists(
        meta.is_ok(),
        meta.as_ref().is_ok_and(|m| m.is_dir()),
        meta.is_err() && path.is_symlink(),
    )
}

fn supports_file(meta: &fs::Metadata, body: bool) -> bool {
    let ty = meta.file_type();
    policy::supports_file(ty.is_file(), ty.is_fifo(), ty.is_socket(), body)
}

// Reject special files before open. O_NONBLOCK and a descriptor check also
// prevent a pipe substituted between the probe and open from stalling a read.
/// Open an explicit path for streaming, preserving kernel path resolution.
pub fn open_regular(path: &Path) -> Result<fs::File> {
    let error = |e| Failure::io(path, e);
    let check = |meta: fs::Metadata| {
        if meta.is_dir() {
            return Err(error(io::ErrorKind::IsADirectory.into()));
        }
        if !supports_file(&meta, true) {
            return Err(Failure::invalid(format!(
                "non-regular repository entry {} is not a plain file",
                path.display()
            )));
        }
        Ok(())
    };
    check(fs::metadata(path).map_err(error)?)?;
    let input = fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)
        .map_err(error)?;
    check(input.metadata().map_err(error)?)?;
    Ok(input)
}

fn read_body(path: &Path) -> Result<Vec<u8>> {
    let mut input = open_regular(path)?;
    let error = |e| Failure::io(path, e);
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes).map_err(error)?;
    Ok(bytes)
}
