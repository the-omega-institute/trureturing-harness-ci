//! Build the platform-independent runner contract consumed by Admission #439.
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{fs, io, io::Write, path::Path};
use tar::{Builder, EntryType, Header};
use tempfile::NamedTempFile;

mod policy;

const COMMAND: &str = "bin/trureturing-cache-publish-contracts";

macro_rules! sources {
    ($($path:literal),+ $(,)?) => {
        &[$(($path, include_bytes!(concat!("../source/", $path)))),+]
    };
}

// Keep the archive independent of checkout modes, directory contents and Git.
const SOURCES: &[(&str, &[u8])] = sources![
    "LICENSE",
    "bin/trureturing-cache-publish-contracts",
    "lib/build_work_contract.py",
    "lib/cache_fixture.py",
    "lib/cache_material_contract.py",
    "lib/cache_publication_contract.py",
    "lib/cache_snapshot_contract.py",
    "lib/judge_producer_contract.py",
    "lib/lean_build_lock_contract.py",
    "lib/lean_input_contract.py",
    "lib/lean_release_legacy.py",
    "lib/lean_release_verification.py",
    "lib/lean_seed_contract.py",
    "lib/lean_seed_support.py",
    "lib/lean_seed_transport.py",
    "lib/lean_seed_transport_fake.py",
    "lib/pr_cache_contract.py",
    "lib/runner_diagnostics_contract.py",
];

fn encode(sources: &[(&str, &[u8])]) -> io::Result<Vec<u8>> {
    let mut tar = Builder::new(Vec::new());
    for &(name, data) in sources {
        let mut header = Header::new_ustar();
        header.set_path(name)?;
        header.set_entry_type(EntryType::Regular);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_mode(if name == COMMAND { 0o755 } else { 0o644 });
        header.set_size(data.len() as u64);
        header.set_cksum();
        // Python tarfile uses six octal digits, a NUL and a space for this field.
        let checksum = format!("{:06o}\0 ", header.cksum()?);
        header
            .as_ustar_mut()
            .expect("header created as ustar")
            .cksum
            .copy_from_slice(checksum.as_bytes());
        tar.append(&header, data)?;
    }
    let mut bytes = tar.into_inner()?;
    // tarfile closes on a full 20-block record, including the two end blocks.
    bytes.resize(bytes.len().next_multiple_of(20 * 512), 0);
    let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
    gzip.write_all(&bytes)?;
    gzip.finish()
}

fn install(output: &Path, bytes: &[u8]) -> io::Result<()> {
    let digest = Sha256::digest(bytes).into();
    let approved = policy::for_admission(bytes, &digest).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "wrong released cache diagnostics contract archive",
        )
    })?;
    replace(output, |file| file.write_all(approved))
}

fn replace(output: &Path, write: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<()> {
    let parent = output
        .parent()
        .ok_or_else(|| io::Error::other("missing output filename"))?;
    fs::create_dir_all(parent)?;
    let mut staged = NamedTempFile::new_in(parent)?;
    write(staged.as_file_mut())?;
    staged.persist(output).map_err(|e| e.error)?;
    Ok(())
}

/// Atomically replace the output with the pinned archive after verification.
///
/// ```
/// # fn main() -> std::io::Result<()> {
/// let root = tempfile::tempdir()?;
/// let path = root.path().join("trureturing-cache-publish-contracts.tar.gz");
/// package_cache_contracts::build(&path)?;
/// assert_eq!(path.metadata()?.len(), 91_719);
/// # Ok(()) }
/// ```
pub fn build(output: &Path) -> io::Result<()> {
    install(output, &encode(SOURCES)?)
}

#[cfg(test)]
#[path = "../tests/archive.rs"]
mod tests;
