//! Package the native executable and its hash-checked reference inputs.
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path, process::Command};
use trureturing_check_fast::{MATERIALS, Result, check_selection, filter, policy::same_bytes};

const SOURCE: &str = "9f4354443e8c3688fbbcc0266b1744ca8f4c9030";
const SHA256: &str = "cfb1ffdf614cdae4876e6ba2e081cc218f03054ad514e149853b9ec102373cef";

fn run(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{command:?} failed with {status}").into());
    }
    Ok(())
}

fn extract(pack: &Path, root: &Path, source: &Path) -> Result<()> {
    let bytes = fs::read(pack)?;
    let actual = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if !same_bytes(actual.as_bytes(), SHA256.as_bytes()) {
        return Err("check-fast source pack SHA-256 mismatch".into());
    }
    fs::write(root.join("verified.pack"), bytes)?;
    let git = || {
        let mut command = Command::new("git");
        command
            .current_dir(root)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .args(["--no-replace-objects", "--git-dir=input.git"]);
        command
    };
    run(git().args([
        "init",
        "-q",
        "--bare",
        "--template=",
        "--object-format=sha1",
    ]))?;
    fs::write(root.join("input.git/shallow"), format!("{SOURCE}\n"))?;
    run(git()
        .args(["index-pack", "--stdin"])
        .stdin(fs::File::open(root.join("verified.pack"))?))?;
    run(git()
        .args([
            "archive",
            "--format=tar",
            "--output=source.tar",
            SOURCE,
            "--",
        ])
        .args(include_str!("../../inputs.txt").lines()))?;
    tar::Archive::new(fs::File::open(root.join("source.tar"))?).unpack(source)?;
    Ok(())
}

fn package(source: &Path, binary: &Path, out: &Path) -> Result<()> {
    let makefile = fs::read_to_string(source.join("tools/Makefile"))?;
    let selection = filter(&makefile)?;
    check_selection(selection)?;
    let staged = tempfile::NamedTempFile::new_in(out.parent().ok_or("expected an archive path")?)?;
    let mut archive = tar::Builder::new(GzEncoder::new(staged.as_file(), Compression::default()));
    let mut add = |name: &str, bytes: &[u8]| -> Result<()> {
        let mut header = tar::Header::new_ustar();
        header.set_mode(if name == "trureturing-admission" {
            0o755
        } else {
            0o644
        });
        header.set_size(bytes.len() as u64);
        archive.append_data(&mut header, name, bytes)?;
        Ok(())
    };
    add("trureturing-admission", &fs::read(binary)?)?;
    add("LICENSE", &fs::read(source.join("LICENSE"))?)?;
    add("check-fast/filter", selection.as_bytes())?;
    for (path, directory) in MATERIALS {
        add(
            &format!("{directory}/{path}"),
            &fs::read(source.join(path))?,
        )?;
    }
    archive.into_inner()?.finish()?;
    staged.persist_noclobber(out)?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [pack, out] = args.as_slice() else {
        return Err("usage: package-check-fast tools-226.pack OUTPUT.tar.gz".into());
    };
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let source = root.join("source");
    extract(Path::new(pack), &root, &source)?;
    let binary = env::current_exe()?.with_file_name("trureturing-admission");
    package(&source, &binary, Path::new(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_source_is_refused_before_git() {
        let root = tempfile::tempdir().unwrap();
        let pack = root.path().join("input");
        let src = root.path().join("src");
        for bytes in [b"".as_slice(), b"PACK"] {
            fs::write(&pack, bytes).unwrap();
            assert_eq!(
                extract(&pack, root.path(), &src).unwrap_err().to_string(),
                "check-fast source pack SHA-256 mismatch"
            );
            assert!(!src.exists());
            assert!(!root.path().join("verified.pack").exists());
        }
    }
}
