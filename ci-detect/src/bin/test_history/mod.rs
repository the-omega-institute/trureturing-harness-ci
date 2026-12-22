use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Output};
use trureturing_ci_detect::{Result, policy};

const PIN: &str = "Meta/tools-release.json";
const INSTALLER: &str = ".github/scripts/install-tools.py";

fn output(command: &mut Command) -> Result<Vec<u8>> {
    let result = command.output()?;
    if result.status.success() {
        Ok(result.stdout)
    } else {
        Err(format!(
            "{command:?}: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        )
        .into())
    }
}

fn installer(base: &OsStr) -> Command {
    let mut command = Command::new("python3");
    command.args(["-I", "-B", INSTALLER, "--cache-revision"]);
    command.arg(base);
    command
}

fn historical_digest(base: &OsStr) -> Result<Option<String>> {
    if !policy::valid_local_identity(base.as_encoded_bytes(), true) {
        return Err("historical prefetch requires a full base commit SHA".into());
    }
    let mut revision = base.to_owned();
    revision.push("^{commit}");
    let commit = output(
        Command::new("git")
            .args(["rev-parse", "--verify", "--end-of-options"])
            .arg(revision),
    )?;
    if commit.strip_suffix(b"\n") != Some(base.as_encoded_bytes()) {
        return Err("historical prefetch base must identify the commit itself".into());
    }

    // Reuse the legacy transport's reader for the Git entry and complete pin contract.
    let reader = "\
import runpy
import sys
pin = runpy.run_path(sys.argv[1])['read_pin'](sys.argv[2])
if pin is not None:
    print(pin['sha256'])
";
    let digest = output(
        Command::new("python3")
            .args(["-I", "-B", "-c", reader, INSTALLER])
            .arg(base),
    )?;
    if digest.is_empty() {
        return Ok(None);
    }
    let digest = std::str::from_utf8(&digest)?
        .strip_suffix('\n')
        .ok_or("invalid historical digest output")?;
    if digest.len() != 64 || !policy::valid_local_identity(digest.as_bytes(), false) {
        return Err("invalid historical archive digest".into());
    }
    Ok(Some(digest.to_owned()))
}

fn digest_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug, PartialEq, Eq)]
enum CachedArchive {
    Missing,
    Verified,
    Damaged,
}

fn cached_archive(root: &Path, digest: &str) -> Result<CachedArchive> {
    for parent in ["build", "build/tools-releases"] {
        let path = root.join(parent);
        match path.symlink_metadata() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(CachedArchive::Missing);
            }
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(format!("invalid tools cache directory {}", path.display()).into()),
            Err(error) => return Err(error.into()),
        }
    }
    let archive = root
        .join("build/tools-releases")
        .join(format!("{digest}.tar.gz"));
    let entry = match archive.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(CachedArchive::Missing);
        }
        Err(error) => return Err(error.into()),
        Ok(metadata) => metadata,
    };
    if !archive.metadata()?.is_file() {
        return Err(format!("invalid historical tools archive {}", archive.display()).into());
    }
    let mut hasher = Sha256::new();
    let mut file = File::open(&archive)?;
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if digest_hex(&hasher.finalize()) == digest {
        return Ok(CachedArchive::Verified);
    }
    if entry.is_file() {
        return Ok(CachedArchive::Damaged);
    }
    Err(format!("tools release digest mismatch: {}", archive.display()).into())
}

fn absent(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
        Ok(_) => Ok(false),
    }
}

fn retired(base: &OsStr) -> Result<bool> {
    if !absent(Path::new(PIN))? {
        return Ok(false);
    }
    match Path::new("tools").symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Ok(false),
        Err(error) => return Err(error.into()),
    }
    // The planner and admission both discover the effective Git paths, which
    // exclude ignored products of the independently installed workspaces.
    let current = output(Command::new("git").args([
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
        PIN,
        "tools",
    ]))?;
    let previous = output(
        Command::new("git")
            .arg("ls-tree")
            .arg(base)
            .args(["--", "tools"]),
    )?;
    Ok(current.is_empty() && previous.is_empty())
}

fn dotnet_host_architecture(info: &str) -> Option<&str> {
    let (_, host) = info.split_once("\nHost:\n")?;
    host.lines()
        .take_while(|line| line.starts_with(' '))
        .find_map(|line| {
            line.trim_start()
                .strip_prefix("Architecture:")
                .map(str::trim)
        })
}

fn scribe_selector(scribe: &Path) -> Result<Option<std::path::PathBuf>> {
    let (platform, architecture) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("macos-aarch64", "arm64"),
        ("linux", "aarch64") => ("linux-aarch64", "arm64"),
        ("linux", "x86_64") => ("linux-x86_64", "x64"),
        _ => return Ok(None),
    };
    let Some(package) = scribe.parent().and_then(Path::parent) else {
        return Ok(None);
    };
    let selector = package
        .join("libexec")
        .join(format!("tools-release-members-{platform}"));
    if absent(&selector)? {
        return Ok(None);
    }
    // Scribe names its helper using the architecture of the dotnet on its PATH.
    let info = output(
        Command::new("dotnet")
            .arg("--info")
            .env("DOTNET_CLI_UI_LANGUAGE", "en-US"),
    )?;
    Ok(
        (dotnet_host_architecture(&String::from_utf8_lossy(&info)) == Some(architecture))
            .then_some(selector),
    )
}

fn inventory_response(result: Output) -> Result<Option<Vec<u8>>> {
    if result.stderr.is_empty() {
        match result.status.code() {
            Some(0) if !result.stdout.is_empty() => return Ok(Some(result.stdout)),
            Some(1) if result.stdout.is_empty() => return Ok(None),
            _ => {}
        }
    }
    Err(format!(
        "historical membership selector failed ({}): {}",
        result.status,
        String::from_utf8_lossy(&result.stderr).trim()
    )
    .into())
}

fn inventory(selector: Option<&Path>, digest: &str) -> Result<Option<Vec<u8>>> {
    let Some(selector) = selector else {
        return Ok(None);
    };
    if absent(selector)? {
        return Ok(None);
    }
    inventory_response(Command::new(selector).args([digest, "empty"]).output()?)
        .map_err(|error| format!("{}: {error}", selector.display()).into())
}

pub(super) fn run(base: &OsStr, scribe: &Path) -> Result<u8> {
    let Some(digest) = historical_digest(base)? else {
        return Ok(0);
    };
    let cache = cached_archive(Path::new("."), &digest)?;
    if cache == CachedArchive::Verified {
        println!("CI_TEST_HISTORY cached-archive {digest}");
        return Ok(0);
    }
    if cache == CachedArchive::Missing && retired(base)? {
        let admission = std::env::var_os("TRURETURING_ADMISSION")
            .filter(|p| !p.is_empty())
            .map(|p| {
                Path::new(&p)
                    .with_file_name("managed")
                    .join("tools-release-members")
            });
        let planner = inventory(scribe_selector(scribe)?.as_deref(), &digest)?;
        let current = inventory(admission.as_deref(), &digest)?;
        match policy::test_history(planner.is_some(), current.is_some(), planner == current) {
            policy::TestHistory::Inventory => {
                println!("CI_TEST_HISTORY installed-inventories {digest}");
                return Ok(0);
            }
            policy::TestHistory::Disagree => {
                return Err("historical membership inventories disagree".into());
            }
            policy::TestHistory::Fetch => {}
        }
    }
    println!("CI_TEST_HISTORY fetch-archive {digest}");
    Ok(super::shell_exit(installer(base).status()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    #[test]
    fn prefetch_requires_matching_installed_membership() {
        use policy::TestHistory::*;
        assert!(matches!(policy::test_history(true, true, true), Inventory));
        assert!(matches!(policy::test_history(true, true, false), Disagree));
        assert!(matches!(policy::test_history(false, true, false), Fetch));
        assert!(matches!(policy::test_history(true, false, false), Fetch));
        assert!(matches!(policy::test_history(false, false, true), Fetch));
    }

    #[test]
    fn selector_misses_and_errors_are_distinct() {
        let run = |code, stdout: &[u8], stderr: &[u8]| {
            inventory_response(Output {
                status: ExitStatus::from_raw(code << 8),
                stdout: stdout.to_vec(),
                stderr: stderr.to_vec(),
            })
        };
        assert!(run(1, b"", b"").unwrap().is_none());
        assert_eq!(run(0, b"tools/a\n", b"").unwrap().unwrap(), b"tools/a\n");
        assert!(run(1, b"tools/a\n", b"").is_err());
        assert!(run(1, b"", b"corrupt").is_err());
        assert!(run(2, b"", b"").is_err());
        assert!(run(0, b"", b"").is_err());
    }

    #[test]
    fn dotnet_architecture_uses_the_host_process() {
        for architecture in ["arm64", "x64"] {
            let info = format!(
                "SDK:\n  Architecture: wrong\n\nHost:\n  Version: 10.0.3\n  Architecture: {architecture}\n\nOther architectures found:\n  Architecture: wrong\n"
            );
            assert_eq!(dotnet_host_architecture(&info), Some(architecture));
        }
        assert_eq!(
            dotnet_host_architecture("Runtime Environment:\n RID: osx-arm64\n"),
            None
        );
    }

    #[test]
    fn a_damaged_regular_archive_is_distinct_from_a_missing_archive() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let digest = digest_hex(&Sha256::digest(b"valid archive"));
        assert_eq!(
            cached_archive(root, &digest).unwrap(),
            CachedArchive::Missing
        );
        let cache = root.join("build/tools-releases");
        fs::create_dir_all(&cache).unwrap();
        let archive = cache.join(format!("{digest}.tar.gz"));
        fs::write(&archive, b"valid archive").unwrap();
        assert_eq!(
            cached_archive(root, &digest).unwrap(),
            CachedArchive::Verified
        );
        fs::write(archive, b"damaged archive").unwrap();
        assert_eq!(
            cached_archive(root, &digest).unwrap(),
            CachedArchive::Damaged
        );
    }

    #[test]
    fn invalid_cache_entries_remain_errors() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let digest = digest_hex(&Sha256::digest(b"valid archive"));
        let cache = root.join("build/tools-releases");
        fs::create_dir_all(&cache).unwrap();
        let archive = cache.join(format!("{digest}.tar.gz"));
        fs::create_dir(&archive).unwrap();
        assert!(cached_archive(root, &digest).is_err());
        fs::remove_dir(&archive).unwrap();

        let target = root.join("target");
        std::os::unix::fs::symlink(&target, &archive).unwrap();
        assert!(cached_archive(root, &digest).is_err());
        fs::write(&target, b"damaged archive").unwrap();
        assert!(cached_archive(root, &digest).is_err());
        fs::write(&target, b"valid archive").unwrap();
        assert_eq!(
            cached_archive(root, &digest).unwrap(),
            CachedArchive::Verified
        );

        fs::remove_file(&archive).unwrap();
        fs::remove_dir(&cache).unwrap();
        std::os::unix::fs::symlink(root, &cache).unwrap();
        assert!(cached_archive(root, &digest).is_err());
    }
}
