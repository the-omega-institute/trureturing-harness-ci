//! Resolve the framework host for the first executable dotnet on PATH.
//! Only the installed nethost chooses a version. Never run a PATH entry.
use super::{Handle, Library};
use crate::policy::dispatch::{HostCandidate, host_candidate, host_library};
use rustix::fs::{Access, access};
use std::env;
use std::ffi::{CStr, CString, OsStr, c_char};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

#[cfg(target_os = "macos")]
const NETHOST: &str = "libnethost.dylib";
#[cfg(not(target_os = "macos"))]
const NETHOST: &str = "libnethost.so";
#[cfg(target_os = "macos")]
const HOSTFXR: &str = "libhostfxr.dylib";
#[cfg(not(target_os = "macos"))]
const HOSTFXR: &str = "libhostfxr.so";

pub(super) fn locate(root: &Path, managed: &Path) -> Result<PathBuf, String> {
    locate_with(root, managed, env::var_os("PATH").as_deref(), discover)
}

fn locate_with(
    root: &Path,
    managed: &Path,
    search: Option<&OsStr>,
    resolve: impl FnOnce(&Path, &Path) -> Result<PathBuf, String>,
) -> Result<PathBuf, String> {
    if !root.is_absolute() || !managed.is_absolute() {
        return Err("Absolute repository and Scribe installation paths required".into());
    }
    let repo = real(root)?;
    let installation = dotnet(&repo, search)?;
    let directory = external(managed, &repo)?;
    if managed.is_symlink() || !directory.is_dir() {
        return Err(format!(
            "Untrusted Scribe installation {}",
            managed.display()
        ));
    }
    let library = installed_file(&directory.join(NETHOST), &repo)?;
    let host = resolve(&library, &installation)?;
    // get_hostfxr_path can also report a host already loaded in this process.
    // Bind only the selected muxer's host/fxr/<version>/<library>.
    let prefix = installation.join("host/fxr");
    let valid = host.strip_prefix(prefix).is_ok_and(|tail| {
        let mut parts = tail.components();
        matches!(parts.next(), Some(Component::Normal(_)))
            && parts.next() == Some(Component::Normal(OsStr::new(HOSTFXR)))
            && parts.next().is_none()
    });
    if !valid {
        return Err(format!("Unexpected .NET host path {}", host.display()));
    }
    installed_file(&host, &repo)
}

fn real(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|e| format!("Cannot resolve {}: {e}", path.display()))
}

// A system symlink to an installed muxer is normal. Checking only the final
// realpath would also allow a repository-controlled link in the middle.
fn external(path: &Path, repo: &Path) -> Result<PathBuf, String> {
    let actual = real(path)?;
    let root = repo.metadata().map_err(|e| e.to_string())?;
    let mut pending = path.to_owned();
    let mut seen = std::collections::HashSet::new();
    'resolve: while seen.insert(pending.clone()) {
        let mut prefix = PathBuf::new();
        let mut parts = pending.components();
        while let Some(part) = parts.next() {
            prefix.push(part);
            let info = prefix.symlink_metadata().map_err(|e| e.to_string())?;
            if (info.dev(), info.ino()) == (root.dev(), root.ino()) {
                return Err(format!(
                    "Repository-controlled .NET path {}",
                    path.display()
                ));
            }
            if info.is_symlink() {
                let target = prefix.read_link().map_err(|e| e.to_string())?;
                prefix.pop();
                prefix.push(target);
                prefix.push(parts.as_path());
                pending = prefix;
                continue 'resolve;
            }
        }
        return Ok(actual);
    }
    Err(format!("Cyclic .NET path {}", path.display()))
}

fn installed_file(path: &Path, repo: &Path) -> Result<PathBuf, String> {
    let actual = real(path)?;
    if !host_library(actual == path, actual.starts_with(repo), actual.is_file()) {
        return Err(format!("Invalid .NET installation file {}", path.display()));
    }
    Ok(actual)
}

fn dotnet(repo: &Path, search: Option<&OsStr>) -> Result<PathBuf, String> {
    // Preserve the launch diagnostic only when every PATH entry reported
    // ENOENT. An unset PATH or an inaccessible candidate is not that case.
    let mut all_missing = search.is_some();
    for dir in search.into_iter().flat_map(env::split_paths) {
        // Empty and relative elements are relative to the caller's repository.
        // A non-candidate in such a directory must not mask a later installation.
        let candidate = repo.join(&dir).join("dotnet");
        let metadata = candidate.metadata();
        all_missing &= matches!(&metadata, Err(e) if e.raw_os_error() == Some(libc::ENOENT));
        let executable =
            metadata.is_ok_and(|m| m.is_file()) && access(&candidate, Access::EXEC_OK).is_ok();
        match host_candidate(executable, dir.is_absolute()) {
            HostCandidate::Skip => continue,
            HostCandidate::Reject => return Err("Absolute dotnet location required on PATH".into()),
            HostCandidate::Inspect => {}
        }
        let executable = external(&candidate, repo)?;
        if executable.file_name() != Some(OsStr::new("dotnet")) {
            return Err(format!(
                "Untrusted dotnet executable {}",
                candidate.display()
            ));
        }
        return executable
            .parent()
            .map(Path::to_owned)
            .ok_or_else(|| "Missing dotnet root".into());
    }
    if all_missing {
        let error = std::io::Error::from_raw_os_error(libc::ENOENT);
        return Err(format!("cannot start current admission: {error}"));
    }
    Err("Cannot find executable dotnet on PATH".into())
}

// nethost.h uses size_t and char_t = char on the supported Unix targets.
#[repr(C)]
struct Parameters {
    size: usize,
    assembly_path: *const c_char,
    dotnet_root: *const c_char,
}
type GetPath = unsafe extern "C" fn(*mut c_char, *mut usize, *const Parameters) -> i32;

fn discover(library: &Path, installation: &Path) -> Result<PathBuf, String> {
    // SAFETY: this file belongs to the trusted installed application.
    let lib = unsafe { Library::open(library)? };
    let symbol = lib.symbol(c"get_hostfxr_path")?;
    // SAFETY: the installed Microsoft export has the nethost.h signature.
    let get = unsafe { std::mem::transmute::<Handle, GetPath>(symbol) };
    query(installation, |buffer, size, params| {
        // SAFETY: lib and the C string in params outlive this synchronous
        // call. size describes the writable buffer in single-byte units.
        unsafe { get(buffer.as_mut_ptr().cast(), size, params) }
    })
}

fn query(
    installation: &Path,
    get: impl FnOnce(&mut [u8], &mut usize, &Parameters) -> i32,
) -> Result<PathBuf, String> {
    let root = CString::new(installation.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let params = Parameters {
        size: size_of::<Parameters>(),
        assembly_path: std::ptr::null(),
        dotnet_root: root.as_ptr(),
    };
    // A successful nethost reply includes its terminating NUL in the count.
    let mut buffer = [0xff; libc::PATH_MAX as usize];
    let mut size = buffer.len();
    let status = get(&mut buffer, &mut size, &params);
    if status != 0 {
        return Err(format!("Scribe get_hostfxr_path failed ({status:#010x})"));
    }
    let value = buffer
        .get(..size)
        .and_then(|bytes| CStr::from_bytes_with_nul(bytes).ok())
        .filter(|s| !s.to_bytes().is_empty())
        .ok_or("Invalid get_hostfxr_path response")?;
    Ok(OsStr::from_bytes(value.to_bytes()).into())
}

#[cfg(test)]
mod tests;
