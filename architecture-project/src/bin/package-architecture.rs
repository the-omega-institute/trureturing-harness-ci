//! Assemble the four pinned catalogs and the selected test suite in the installed layout.
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use trureturing_architecture_project::{Result, policy::same_bytes};

// Digest of the complete package-architecture-inputs output, including the license.
const SOURCES: &str = "688e8472fe01f50d446882a33eddaa6dcf4a2b8046b764bd73949b6079cff4c1";

fn files(root: &Path, relative: &Path, entries: &mut Vec<PathBuf>) -> Result<()> {
    for item in fs::read_dir(root.join(relative))? {
        let item = item?;
        let path = relative.join(item.file_name());
        let ty = item.file_type()?;
        if ty.is_dir() {
            files(root, &path, entries)?;
        } else if ty.is_file() {
            entries.push(path);
        } else {
            return Err(format!("unexpected assembly entry {}", path.display()).into());
        }
    }
    Ok(())
}

fn package(binary: &Path, assemblies: &Path, sources: &[u8], output: &Path) -> Result<()> {
    let digest: String = Sha256::digest(sources)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !same_bytes(digest.as_bytes(), SOURCES.as_bytes()) {
        return Err("unexpected architecture source archive digest".into());
    }
    let mut entries = Vec::new();
    files(assemblies, Path::new(""), &mut entries)?;
    entries.sort();
    if !entries
        .iter()
        .map(|p| p.to_str().unwrap_or(""))
        .eq(include_str!("../../assemblies.txt").lines())
    {
        return Err("unexpected architecture runtime files".into());
    }

    let mut scratch =
        tempfile::NamedTempFile::new_in(output.parent().ok_or("missing output directory")?)?;
    let mut archive = tar::Builder::new(GzEncoder::new(&mut scratch, Compression::default()));
    for (path, source, mode) in
        std::iter::once((Path::new("trureturing-admission"), binary.to_owned(), 0o755)).chain(
            entries
                .iter()
                .map(|path| (path.as_path(), assemblies.join(path), 0o644)),
        )
    {
        let mut file = fs::File::open(source)?;
        let mut header = tar::Header::new_ustar();
        header.set_mode(mode);
        header.set_size(file.metadata()?.len());
        header.set_cksum();
        archive.append_data(&mut header, path, &mut file)?;
    }
    let mut catalog = tar::Archive::new(GzDecoder::new(sources));
    for item in catalog.entries()? {
        let mut item = item?;
        archive.append(&item.header().clone(), &mut item)?;
    }
    archive.into_inner()?.finish()?;
    scratch.persist_noclobber(output)?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [assemblies, sources, output] = args.as_slice() else {
        return Err("usage: package-architecture ASSEMBLIES INPUTS.tar.gz OUTPUT.tar.gz".into());
    };
    package(
        &env::current_exe()?.with_file_name("trureturing-admission"),
        Path::new(assemblies),
        &fs::read(sources)?,
        Path::new(output),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_archive_cannot_create_or_replace_a_delivery() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        let target = path.join("result.tar.gz");
        assert!(package(path, path, b"damaged", &target).is_err());
        assert!(!target.exists());
        fs::write(&target, "existing").unwrap();
        assert!(package(path, path, b"", &target).is_err());
        assert_eq!(fs::read(target).unwrap(), b"existing");
    }

    #[test]
    fn refuse_links_in_the_assembly_tree() {
        let temp = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("outside", temp.path().join("linked")).unwrap();
        assert!(files(temp.path(), Path::new(""), &mut Vec::new()).is_err());
    }
}
