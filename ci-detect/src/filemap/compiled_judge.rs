use super::{
    Registry, Result,
    entry::{Kind, Plane},
    facts::read_error,
    release,
};
use crate::{policy, sha256_hex};
use rustix::{
    fd::OwnedFd,
    fs::{Mode, OFlags, openat},
};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::PermissionsExt,
    path::Path,
};

pub(super) const LEAN_BUILD: &str = "lean-build";
pub(super) const SOURCE: &str = "tools/scripts/worktree/lean-cache-run.sh";
const PROVIDER: &str = "TRURETURING_FILEMAP_COMPILED_JUDGE_RUNTIME";
const RUNTIME: &str = "trureturing-compiled-judge-runtime";
const DRIVER: &str = "trureturing-compiled-judge";

fn launcher_digest() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "aarch64") => {
            Ok("ce4a2711a5bd9b092e39a9d058f25ba3688ef74709620fa85c26e4dd5eab62b4")
        }
        ("linux", "x86_64") => {
            Ok("d79dbd658e219094cf7a9cc08a549a0a94d9acc167cb07b1c7c89491f38aa82b")
        }
        ("macos", "aarch64") => {
            Ok("5167803b13e75acb210222cb06f46edb094f2fd3124af87976f7f02e7cb6f8db")
        }
        _ => Err("unsupported compiled-judge runtime platform".into()),
    }
}

fn selected_version(host: &Path, name: &str) -> Result<String> {
    let config = name.strip_prefix("trureturing-").unwrap();
    let path = host.join(format!(".config/mise/conf.d/{config}.toml"));
    let text = fs::read_to_string(&path).map_err(|error| read_error(&path, error))?;
    let pin: toml::Table = text
        .parse()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    pin.get("tools")
        .and_then(|tools| tools.get(format!("http:{name}")))
        .and_then(|tool| tool.get("version"))
        .and_then(toml::Value::as_str)
        .filter(|version| !version.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("{}: missing {name} version", path.display()))
}

fn verify_member(package: &OwnedFd, path: &str, executable: bool, digest: &str) -> Result<()> {
    let parent = path
        .rsplit_once('/')
        .map(|(directory, _)| {
            release::open_directory(package, directory, path)?
                .ok_or_else(|| format!("missing runtime package directory for {path}"))
        })
        .transpose()?;
    let name = path.rsplit('/').next().unwrap();
    let descriptor = openat(
        parent.as_ref().unwrap_or(package),
        name,
        release::READ_FILE | OFlags::NOFOLLOW,
        Mode::empty(),
    )
    .map_err(|error| format!("{path}: {error}"))?;
    let mut file = File::from(descriptor);
    let metadata = file
        .metadata()
        .map_err(|error| format!("{path}: {error}"))?;
    if !metadata.is_file() || executable && metadata.permissions().mode() & 0o7777 != 0o755 {
        return Err(format!(
            "{path}: expected a regular runtime package file with its published mode"
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("{path}: {error}"))?;
    if sha256_hex(&bytes) != digest {
        return Err(format!(
            "{path}: SHA-256 differs from the published #117 runtime"
        ));
    }
    Ok(())
}

fn verify_provider(host: &Path, reference: &Path) -> Result<()> {
    if !reference.is_absolute() {
        return Err("expected an absolute executable path".into());
    }
    let executable = reference
        .canonicalize()
        .map_err(|error| read_error(reference, error))?;
    if executable.file_name() != Some(OsStr::new(RUNTIME)) {
        return Err(format!("expected the published {RUNTIME} executable"));
    }
    selected_version(host, DRIVER)?;
    if selected_version(host, RUNTIME)? != "0.1.0-alpha.1.pr.117" {
        return Err("host does not select the supported compiled-judge runtime".into());
    }
    let package = release::open_root(executable.parent().unwrap())?;
    verify_member(&package, RUNTIME, true, launcher_digest()?)?;
    // These exact files bind the audited tools revision and the launcher's
    // staging manifest to the source bytes used through the host's Lean recipe.
    for (path, executable, digest) in [
        (
            "provenance.json",
            false,
            "00e52cd888f2844ac5219e6141f4ab08e4c420f5b061a3b0671483183abaa795",
        ),
        (
            "runtime-files.txt",
            false,
            "5e2ffa3678f3522d1b48ccb42c2b5289f41d11f6c60bec8aceb4d6d224195771",
        ),
        (
            SOURCE,
            true,
            "0d2c772e13ebc3576fde8f9c49531f956d16f0027cd63b6757df58db270c254b",
        ),
    ] {
        verify_member(&package, path, executable, digest)?;
    }
    Ok(())
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(read_error(path, error)),
    }
}

fn observe(host: &Path, aggregate: bool, reference: Option<&OsStr>) -> Result<bool> {
    let Some(reference) = reference else {
        return Ok(false);
    };
    let aggregate = aggregate || exists(&host.join(release::PIN))?;
    let live = !aggregate && exists(&host.join(SOURCE))?;
    if !policy::filemap_scoped_lean_source_selected(aggregate, live) {
        return Ok(false);
    }
    verify_provider(host, Path::new(reference))?;
    Ok(true)
}

pub(super) fn selected_source(host: &Path, aggregate: bool) -> Result<bool> {
    observe(host, aggregate, std::env::var_os(PROVIDER).as_deref())
        .map_err(|error| format!("{PROVIDER}: {error}"))
}

pub(super) fn registered_program(registry: &Registry) -> bool {
    matches!(registry.matches(SOURCE).as_slice(), [entry]
        if entry.pattern() == SOURCE
            && entry.kind == Kind::Program
            && entry.plane == Plane::Judge
            && entry.row.runtime_disposition == "committed-source"
            && entry.link.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn the_aggregate_and_existing_source_supersede_a_bad_reference() {
        let host = tempfile::tempdir().unwrap();
        let root = host.path();
        let invalid = Some(OsStr::new("relative"));

        assert!(!observe(root, false, None).unwrap());
        assert!(observe(root, false, invalid).is_err());
        assert!(!observe(root, true, invalid).unwrap());

        let pin = root.join(release::PIN);
        fs::create_dir(pin.parent().unwrap()).unwrap();
        symlink("missing", &pin).unwrap();
        assert!(!observe(root, false, invalid).unwrap());
        fs::remove_file(pin).unwrap();

        let live = root.join(SOURCE);
        fs::create_dir_all(live.parent().unwrap()).unwrap();
        fs::write(&live, b"existing source").unwrap();
        assert!(!observe(root, false, invalid).unwrap());
        assert_eq!(fs::read(&live).unwrap(), b"existing source");
        fs::remove_file(&live).unwrap();
        assert!(observe(root, false, invalid).is_err());
    }

    #[test]
    fn package_member_requires_the_observed_bytes_and_executable_mode() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let package = release::open_root(&root).unwrap();
        let script = root.join(SOURCE);
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        let digest = sha256_hex(b"observed bytes");
        let verify = || verify_member(&package, SOURCE, true, &digest);
        assert!(verify().is_err());
        fs::write(&script, b"observed bytes").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(verify().unwrap_err().contains("published mode"));
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        verify().unwrap();
        fs::write(&script, b"changed bytes").unwrap();
        assert!(verify().unwrap_err().contains("SHA-256"));
        fs::rename(&script, root.join("other")).unwrap();
        symlink(root.join("other"), &script).unwrap();
        assert!(verify().is_err());
    }
}
