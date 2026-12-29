//! The project-specific tools overlay for a current FILEMAP snapshot.

use super::Result;
use crate::policy::{tools_archive_executable, tools_install_executable, tools_release_digest};
use crate::sha256_hex;
use flate2::read::MultiGzDecoder;
use rustix::{
    fd::{AsFd, OwnedFd},
    fs::{AtFlags, FileType, Mode, OFlags, open, openat, statat},
    io::Errno,
};
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs::File,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::Path,
};
use tar::Archive;

pub(super) const PIN: &str = "Meta/tools-release.json";
pub(super) const READ_FILE: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK);

pub struct ReleaseMembers {
    files: BTreeMap<String, ReleaseMember>,
}

pub struct ReleaseMember {
    executable: bool,
    body: Vec<u8>,
}

impl ReleaseMember {
    pub(super) fn effective_mode(&self) -> super::facts::Mode {
        if self.executable {
            super::facts::Mode::Executable
        } else {
            super::facts::Mode::Plain
        }
    }
}

impl ReleaseMembers {
    /// Open the current pin and its local archive. A checkout without a pin
    /// uses its ordinary Git inventory, including any historical tracked tools.
    pub fn current(root: &Path) -> Result<Option<Self>> {
        let descriptor = open_root(root)?;
        let Some(pin) = read_input(&descriptor, PIN)? else {
            return Ok(None);
        };
        // The historical judge consumes only sha256. Other pin fields belong
        // to the release installer and do not select or validate this archive.
        let fields: BTreeMap<String, Box<RawValue>> =
            serde_json::from_slice(&pin).map_err(|error| format!("{PIN}: {error}"))?;
        let digest = fields
            .get("sha256")
            .and_then(|value| serde_json::from_str::<String>(value.get()).ok())
            .filter(|value| tools_release_digest(value.as_bytes()))
            .ok_or_else(|| format!("invalid SHA-256 in {PIN}"))?;
        let path = format!("build/tools-releases/{digest}.tar.gz");
        let compressed = read_input(&descriptor, &path)?.ok_or_else(|| {
            super::facts::read_error(&root.join(&path), std::io::ErrorKind::NotFound.into())
        })?;
        // Decode the same bytes that were authenticated, without reopening the path.
        if sha256_hex(&compressed) != digest {
            return Err(format!("tools release digest mismatch: {path}"));
        }
        Self::read_archive(&compressed).map(Some)
    }

    pub fn members(&self) -> &BTreeMap<String, ReleaseMember> {
        &self.files
    }

    /// Supply all paths with an index entry, including paths absent on disk.
    /// Every release member is probed, including ignored members. Pass
    /// `|_| false` for the no-argument FILEMAP projection. Its separately
    /// retained FILEMAP document paths cannot be release members.
    pub fn verify_installed<'a>(
        &self,
        root: &Path,
        indexed_paths: impl IntoIterator<Item = &'a str>,
        mut read_contents: impl FnMut(&str) -> bool,
    ) -> Result<()> {
        if indexed_paths
            .into_iter()
            .any(|path| self.files.contains_key(path))
        {
            return Err("candidate contains both tracked tools and a tools release pin".into());
        }

        let root = open_root(root)?;
        let mut files: Vec<_> = self.files.iter().collect();
        files.sort_unstable_by(|(left, _), (right, _)| {
            left.encode_utf16().cmp(right.encode_utf16())
        });
        for (path, member) in files {
            let mismatch = || format!("installed file differs from pinned tools release: {path}");
            let (parent, name) = path.rsplit_once('/').expect("validated tools member");
            let parent = open_directory(&root, parent, path)?.ok_or_else(mismatch)?;
            let stat = match statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(stat) => stat,
                Err(Errno::NOENT) => return Err(mismatch()),
                Err(error) => return Err(format!("{path}: {error}")),
            };
            if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
                || tools_install_executable(u32::from(stat.st_mode)) != member.executable
            {
                return Err(mismatch());
            }
            if read_contents(path) {
                let mut file = File::from(
                    openat(&parent, name, READ_FILE | OFlags::NOFOLLOW, Mode::empty())
                        .map_err(|error| format!("{path}: {error}"))?,
                );
                let stat = file
                    .metadata()
                    .map_err(|error| format!("{path}: {error}"))?;
                if !stat.is_file()
                    || tools_install_executable(stat.permissions().mode()) != member.executable
                {
                    return Err(mismatch());
                }
                let mut body = Vec::new();
                file.read_to_end(&mut body)
                    .map_err(|error| format!("{path}: {error}"))?;
                if body != member.body {
                    return Err(mismatch());
                }
            }
        }
        Ok(())
    }

    fn read_archive(compressed: &[u8]) -> Result<Self> {
        let archive_error = |error| format!("invalid tools release archive: {error}");
        let mut archive = Archive::new(MultiGzDecoder::new(compressed));
        let mut files = BTreeMap::new();
        for entry in archive.entries().map_err(archive_error)? {
            let mut entry = entry.map_err(archive_error)?;
            let kind = entry.header().entry_type();
            if kind.is_dir() {
                continue;
            }
            let name = entry.path_bytes();
            let invalid = || {
                format!(
                    "invalid tools release member: {}",
                    String::from_utf8_lossy(&name)
                )
            };
            let path = std::str::from_utf8(&name).map_err(|_| invalid())?;
            // RepositoryPathSyntax.IsValid, with the tools prefix also ensuring
            // the path is nonempty and relative.
            if !kind.is_file()
                || !path.starts_with("tools/")
                || path.contains(['\\', '\0'])
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            {
                return Err(invalid());
            }
            let slot = match files.entry(path.to_owned()) {
                Entry::Vacant(slot) => slot,
                Entry::Occupied(_) => {
                    return Err(format!("duplicate tools release member: {path}"));
                }
            };
            let size = i32::try_from(entry.size())
                .map_err(|_| format!("tools release member exceeds supported size: {path}"))?;
            let executable =
                tools_archive_executable(entry.header().mode().map_err(archive_error)?);
            let mut body = Vec::new();
            entry.read_to_end(&mut body).map_err(archive_error)?;
            if body.len() != size as usize {
                return Err(format!("incomplete tools release member: {}", slot.key()));
            }
            slot.insert(ReleaseMember { executable, body });
        }
        if files.is_empty() {
            return Err("empty tools release".into());
        }
        Ok(Self { files })
    }
}

// Search-only directory descriptors also support directories with no read permission.
fn directory_flags() -> OFlags {
    #[cfg(target_os = "linux")]
    let access = OFlags::PATH;
    #[cfg(target_os = "macos")]
    let access = OFlags::from_bits_retain(libc::O_SEARCH as _);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let access = OFlags::RDONLY;
    access | OFlags::CLOEXEC | OFlags::DIRECTORY
}

pub(super) fn open_root(root: &Path) -> Result<OwnedFd> {
    open(root, directory_flags(), Mode::empty())
        .map_err(|error| format!("{}: {error}", root.display()))
}

pub(super) fn open_directory(
    root: &OwnedFd,
    directory: &str,
    path: &str,
) -> Result<Option<OwnedFd>> {
    let mut parent: Option<OwnedFd> = None;
    for component in directory.split('/') {
        let at = parent.as_ref().unwrap_or(root).as_fd();
        match openat(
            at,
            component,
            directory_flags() | OFlags::NOFOLLOW,
            Mode::empty(),
        ) {
            Ok(child) => parent = Some(child),
            Err(error) => {
                if statat(at, component, AtFlags::SYMLINK_NOFOLLOW)
                    .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::Symlink)
                {
                    return Err(format!(
                        "non-regular repository entry {path}: repository entry has a symlink ancestor"
                    ));
                }
                if matches!(error, Errno::NOENT | Errno::NOTDIR) {
                    return Ok(None);
                }
                return Err(format!("{path}: {error}"));
            }
        }
    }
    Ok(parent)
}

pub(super) fn read_package_file(
    root: &OwnedFd,
    path: &str,
    mode: Option<u32>,
) -> Result<Option<Vec<u8>>> {
    read_package_member(root, path, |permissions| {
        mode.is_none_or(|mode| permissions & 0o7777 == mode)
    })
}

/// Read regular files at their registered Git modes and authenticate the complete set.
pub(super) fn registered_source_files(
    package: &OwnedFd,
    sources: &[(&str, u32)],
    expected: &str,
    label: &str,
) -> Result<Vec<(String, super::facts::Mode, Vec<u8>)>> {
    let mut records = Vec::new();
    let mut files = Vec::new();
    for &(path, permissions) in sources {
        let bytes = read_package_file(package, path, Some(permissions))?
            .ok_or_else(|| format!("missing {label} source {path}"))?;
        let mode = if permissions == 0o755 {
            super::facts::Mode::Executable
        } else {
            super::facts::Mode::Plain
        };
        for field in [path, mode.name(), &crate::sha256_hex(&bytes)] {
            records.extend_from_slice(field.as_bytes());
            records.push(0);
        }
        files.push((path.to_owned(), mode, bytes));
    }
    if crate::sha256_hex(&records) != expected {
        return Err(format!(
            "{label} sources differ from their registered digest"
        ));
    }
    Ok(files)
}

pub(super) fn read_plain_source(root: &OwnedFd, path: &str) -> Result<Vec<u8>> {
    read_package_member(root, path, |mode| !tools_install_executable(mode))?
        .ok_or_else(|| format!("missing package member {path}"))
}

pub(super) fn read_package_member(
    root: &OwnedFd,
    path: &str,
    accepts_mode: impl FnOnce(u32) -> bool,
) -> Result<Option<Vec<u8>>> {
    let (directory, name) = path.rsplit_once('/').unwrap_or(("", path));
    let parent = if directory.is_empty() {
        None
    } else {
        let Some(parent) = open_directory(root, directory, path)? else {
            return Ok(None);
        };
        Some(parent)
    };
    let mut file = match openat(
        parent.as_ref().unwrap_or(root),
        name,
        READ_FILE | OFlags::NOFOLLOW,
        Mode::empty(),
    ) {
        Ok(descriptor) => File::from(descriptor),
        Err(Errno::NOENT) => return Ok(None),
        Err(error) => return Err(format!("{path}: {error}")),
    };
    let metadata = file
        .metadata()
        .map_err(|error| format!("{path}: {error}"))?;
    if !metadata.is_file() || !accepts_mode(metadata.permissions().mode()) {
        return Err(format!(
            "{path}: expected a regular package file with its published mode"
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("{path}: {error}"))?;
    Ok(Some(bytes))
}

pub(super) fn verified_package_member(
    root: &OwnedFd,
    path: &str,
    mode: Option<u32>,
    digest: &str,
) -> Result<Vec<u8>> {
    let bytes = read_package_file(root, path, mode)?
        .ok_or_else(|| format!("missing package member {path}"))?;
    if sha256_hex(&bytes) != digest {
        return Err(format!(
            "{path}: SHA-256 differs from the published package member"
        ));
    }
    Ok(bytes)
}

fn read_input(root: &OwnedFd, path: &str) -> Result<Option<Vec<u8>>> {
    let (parent, name) = path.rsplit_once('/').expect("release input has a parent");
    let Some(parent) = open_directory(root, parent, path)? else {
        return Ok(None);
    };
    let mut file = match openat(&parent, name, READ_FILE, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(Errno::NOENT | Errno::NOTDIR) => return Ok(None),
        Err(error) => return Err(format!("{path}: {error}")),
    };
    if !file
        .metadata()
        .map_err(|error| format!("{path}: {error}"))?
        .is_file()
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("{path}: {error}"))?;
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::{fs, os::unix::fs::symlink};
    use tar::{Builder, EntryType, Header};
    use tempfile::TempDir;

    fn archive(members: &[(&str, EntryType, u32, &[u8])]) -> Vec<u8> {
        let mut tar = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
        for &(path, kind, mode, body) in members {
            let mut header = Header::new_ustar();
            header.set_path(path).unwrap();
            header.set_entry_type(kind);
            header.set_mode(mode);
            header.set_size(body.len() as u64);
            header.set_cksum();
            tar.append(&header, body).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    fn pin(root: &Path, sha256: &str) {
        fs::create_dir_all(root.join("Meta")).unwrap();
        fs::write(
            root.join(PIN),
            serde_json::json!({"sha256": sha256, "version": "v0.1.1-preview"}).to_string(),
        )
        .unwrap();
    }

    fn cache(root: &Path, bytes: &[u8]) {
        let digest = sha256_hex(bytes);
        let cache = root.join("build/tools-releases");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join(format!("{digest}.tar.gz")), bytes).unwrap();
        pin(root, &digest);
    }

    fn install(root: &Path, path: &str, mode: u32, body: &[u8]) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn absence_and_bad_pin_are_distinct() {
        let directory = TempDir::new().unwrap();
        let root = directory.path();
        assert!(ReleaseMembers::current(root).unwrap().is_none());
        fs::create_dir_all(root.join("Meta")).unwrap();
        fs::create_dir(root.join(PIN)).unwrap();
        assert!(ReleaseMembers::current(root).unwrap().is_none());
        fs::remove_dir(root.join(PIN)).unwrap();
        pin(root, &"A".repeat(64));
        assert_eq!(
            ReleaseMembers::current(root).err().unwrap(),
            "invalid SHA-256 in Meta/tools-release.json"
        );
        pin(root, &"a".repeat(64));
        assert!(
            ReleaseMembers::current(root)
                .err()
                .unwrap()
                .contains("Could not find")
        );
    }

    #[test]
    fn validates_compressed_bytes_and_archive_members() {
        let directory = TempDir::new().unwrap();
        let root = directory.path();
        let regular = ("tools/plain file", EntryType::Regular, 0o011, &b"body"[..]);
        let bytes = archive(&[("dir", EntryType::Directory, 0o755, &[]), regular]);
        cache(root, &bytes);
        let release = ReleaseMembers::current(root).unwrap().unwrap();
        assert_eq!(release.members().len(), 1);
        assert_eq!(
            release.members()[regular.0].effective_mode().name(),
            "100644"
        );
        let path = format!("build/tools-releases/{}.tar.gz", sha256_hex(&bytes));
        fs::write(
            root.join(path),
            archive(&[("tools/other", EntryType::Regular, 0o644, &[])]),
        )
        .unwrap();
        assert!(
            ReleaseMembers::current(root)
                .err()
                .unwrap()
                .contains("digest mismatch")
        );

        for (members, expected) in [
            (
                vec![("dir", EntryType::Directory, 0o755, &[][..])],
                "empty tools release",
            ),
            (
                vec![regular, regular],
                "duplicate tools release member: tools/plain file",
            ),
            (
                vec![("README.md", EntryType::Regular, 0o644, &[][..])],
                "invalid tools release member: README.md",
            ),
            (
                vec![("tools/alias", EntryType::Symlink, 0o777, &[][..])],
                "invalid tools release member: tools/alias",
            ),
        ] {
            cache(root, &archive(&members));
            assert_eq!(ReleaseMembers::current(root).err().unwrap(), expected);
        }
    }

    #[test]
    fn current_projection_checks_ignored_members_and_exact_index_overlap() {
        let directory = TempDir::new().unwrap();
        let root = directory.path();
        let tool = "tools/bin/run";
        cache(
            root,
            &archive(&[(tool, EntryType::Regular, 0o700, b"original")]),
        );
        let release = ReleaseMembers::current(root).unwrap().unwrap();
        assert_eq!(release.members()[tool].effective_mode().name(), "100755");
        assert_eq!(
            release
                .verify_installed(root, [tool], |_| false)
                .unwrap_err(),
            "candidate contains both tracked tools and a tools release pin"
        );
        let mismatch = format!("installed file differs from pinned tools release: {tool}");
        assert_eq!(
            release.verify_installed(root, [], |_| false).unwrap_err(),
            mismatch
        );
        install(root, tool, 0o640, b"original");
        assert_eq!(
            release.verify_installed(root, [], |_| false).unwrap_err(),
            mismatch
        );
        install(root, tool, 0o610, b"original");
        release
            .verify_installed(root, ["tools/nonmember"], |path| path == tool)
            .unwrap();
        install(root, tool, 0o601, b"changed");
        release.verify_installed(root, [], |_| false).unwrap();
        assert_eq!(
            release.verify_installed(root, [], |_| true).unwrap_err(),
            mismatch
        );
    }

    #[test]
    fn installed_leaf_and_ancestors_must_be_plain() {
        let directory = TempDir::new().unwrap();
        let root = directory.path();
        let tool = "tools/bin/run";
        cache(
            root,
            &archive(&[(tool, EntryType::Regular, 0o644, b"tool")]),
        );
        let release = ReleaseMembers::current(root).unwrap().unwrap();
        install(root, "local/bin/run", 0o644, b"tool");
        fs::create_dir_all(root.join(tool)).unwrap();
        let mismatch = format!("installed file differs from pinned tools release: {tool}");
        assert_eq!(
            release.verify_installed(root, [], |_| false).unwrap_err(),
            mismatch
        );
        fs::remove_dir(root.join(tool)).unwrap();
        symlink("../../local/bin/run", root.join(tool)).unwrap();
        assert_eq!(
            release.verify_installed(root, [], |_| false).unwrap_err(),
            mismatch
        );
        fs::remove_file(root.join(tool)).unwrap();
        fs::remove_dir(root.join("tools/bin")).unwrap();
        symlink("../local/bin", root.join("tools/bin")).unwrap();
        assert_eq!(
            release.verify_installed(root, [], |_| false).unwrap_err(),
            format!("non-regular repository entry {tool}: repository entry has a symlink ancestor")
        );
    }
}
