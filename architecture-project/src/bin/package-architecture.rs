//! Package the locked native command identified by the build's SHA-256.
use flate2::{Compression, GzBuilder};
use rustix::fs::{Mode, OFlags, open};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::File,
    io::{self, Read},
    os::unix::fs::PermissionsExt,
    path::Path,
};
use trureturing_architecture_project::{Result, policy};

const COMMAND: &str = "trureturing-admission";
// Sanity check for the native builds. The expected digest binds the exact command.
const MAGIC: [u8; 4] = if cfg!(target_os = "macos") {
    [0xcf, 0xfa, 0xed, 0xfe]
} else {
    *b"\x7fELF"
};
const LICENSE: &[u8] = include_bytes!("../../LICENSE");

// Hash exactly the bytes passed to tar. A path replacement cannot redirect
// the copy between verification and archiving.
struct Payload {
    source: io::Take<File>,
    hash: Sha256,
}

impl Read for Payload {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.source.read(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}

fn header(name: &str, len: u64) -> Result<tar::Header> {
    let mut header = tar::Header::new_ustar();
    header.set_path(name)?;
    header.set_mode(policy::package_mode(name.as_bytes()).ok_or("unexpected package member")?);
    header.set_size(len);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    header.set_cksum();
    Ok(header)
}

fn package(command: &Path, expected: &[u8], output: &Path) -> Result<()> {
    let file = File::from(open(
        command,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
    )?);
    let meta = file.metadata()?;
    let size = meta.len();
    if !policy::package_source(meta.is_file(), meta.permissions().mode(), size) {
        return Err("expected a nonempty executable trureturing-admission file".into());
    }
    let mut payload = Payload {
        source: file.take(size),
        hash: Sha256::new(),
    };
    let mut magic = [0; 4];
    payload.read_exact(&mut magic)?;
    if magic != MAGIC {
        return Err("expected a native trureturing-admission executable".into());
    }
    let mut scratch =
        tempfile::NamedTempFile::new_in(output.parent().ok_or("missing output directory")?)?;
    let compressor = GzBuilder::new()
        .mtime(0)
        .write(&mut scratch, Compression::default());
    let mut archive = tar::Builder::new(compressor);
    archive.append(
        &header(COMMAND, size)?,
        magic.as_slice().chain(&mut payload),
    )?;
    let digest: String = payload
        .hash
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !policy::package_matches(
        payload.source.limit(),
        size,
        payload.source.get_ref().metadata()?.len(),
        digest.as_bytes(),
        expected,
    ) {
        return Err("trureturing-admission changed or does not match the release SHA-256".into());
    }
    archive.append(&header("LICENSE", LICENSE.len() as u64)?, LICENSE)?;
    archive.into_inner()?.finish()?;
    scratch.persist_noclobber(output)?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [expected, output] = args.as_slice() else {
        return Err("usage: package-architecture EXPECTED_SHA256 OUTPUT.tar.gz".into());
    };
    package(
        &env::current_exe()?.with_file_name(COMMAND),
        expected.as_encoded_bytes(),
        Path::new(output),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::{fs, os::unix::fs::symlink};

    fn image() -> Vec<u8> {
        [MAGIC.as_slice(), &[0x42; 8193]].concat()
    }

    fn pin(bytes: &[u8]) -> Vec<u8> {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            .into_bytes()
    }

    fn executable(path: &Path, bytes: &[u8]) -> Result<()> {
        fs::write(path, bytes)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    #[test]
    fn only_command_and_license_have_fixed_paths_modes_and_bytes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let binary = root.join(COMMAND);
        let data = image();
        executable(&binary, &data)?;
        fs::write(root.join("other"), b"must not ship")?;
        let first = root.join("first");
        let second = root.join("second");
        package(&binary, &pin(&data), &first)?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
        package(&binary, &pin(&data), &second)?;
        assert_eq!(fs::read(&first)?, fs::read(second)?);
        let mut archive = tar::Archive::new(GzDecoder::new(File::open(first)?));
        let mut entries = archive.entries()?;
        for (name, mode, bytes) in [
            ("trureturing-admission", 0o755, data.as_slice()),
            ("LICENSE", 0o644, LICENSE),
        ] {
            let mut item = entries.next().unwrap()?;
            assert_eq!(item.path()?.as_ref(), Path::new(name));
            let h = item.header();
            assert!(h.entry_type().is_file());
            assert_eq!(h.mode()?, mode);
            assert_eq!((h.mtime()?, h.uid()?, h.gid()?), (0, 0, 0));
            let mut actual = Vec::new();
            item.read_to_end(&mut actual)?;
            assert_eq!(actual, bytes);
        }
        assert!(entries.next().is_none());
        assert!(header("project-tests/example.dll", 1).is_err());
        Ok(())
    }

    #[test]
    fn reject_substitutions_without_publishing_or_leaking_temporary_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let binary = root.join(COMMAND);
        let output = root.join("archive");
        let data = image();
        let digest = pin(&data);
        let reject = |expected: &[u8]| {
            assert!(package(&binary, expected, &output).is_err());
            assert!(!output.exists());
        };
        reject(&digest);
        fs::create_dir(&binary)?;
        reject(&digest);
        fs::remove_dir(&binary)?;
        #[cfg(target_os = "linux")]
        {
            rustix::fs::mkfifoat(rustix::fs::CWD, &binary, Mode::RUSR | Mode::XUSR)?;
            reject(&digest);
            fs::remove_file(&binary)?;
        }
        let other = root.join("other");
        executable(&other, &data)?;
        symlink(&other, &binary)?;
        reject(&digest);
        fs::remove_file(&binary)?;
        for wrong in [b"".as_slice(), b"#!/bin/sh\n", b"PK"] {
            executable(&binary, wrong)?;
            reject(&pin(wrong));
        }
        executable(&binary, &data)?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o644))?;
        reject(&digest);
        executable(&binary, &data[..data.len() - 1])?;
        reject(&digest);
        executable(&binary, &data)?;
        reject(&digest[1..]);
        reject(&digest.to_ascii_uppercase());
        reject(&pin(b"wrong"));
        assert_eq!(root.read_dir()?.count(), 2);
        package(&binary, &digest, &output)?;
        Ok(())
    }

    #[test]
    fn refuse_occupied_output_and_recover_at_the_same_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let binary = dir.path().join(COMMAND);
        let output = dir.path().join("package");
        let data = image();
        let digest = pin(&data);
        executable(&binary, &data)?;
        fs::write(&output, b"existing")?;
        assert!(package(&binary, &digest, &output).is_err());
        assert_eq!(fs::read(&output)?, b"existing");
        fs::remove_file(&output)?;
        symlink(&binary, &output)?;
        assert!(package(&binary, &digest, &output).is_err());
        assert_eq!(fs::read_link(&output)?, binary);
        assert_eq!(fs::read(&binary)?, data);
        fs::remove_file(&output)?;
        package(&binary, &digest, &output)?;
        assert_eq!(dir.path().read_dir()?.count(), 2);
        assert!(!policy::package_matches(1, 9, 9, &digest, &digest));
        assert!(!policy::package_matches(0, 9, 10, &digest, &digest));
        Ok(())
    }
}
