use super::{
    Registry, Result,
    facts::{self, entry_exists, read_error},
    release,
    scope::Scope,
    workspace_package::{staged_program_matches, supply_snapshot},
};
use crate::policy;
use rustix::fd::OwnedFd;
use std::{ffi::OsStr, fs, path::Path};

pub(super) const LEAN_BUILD: &str = "lean-build";
pub(super) const SOURCE: &str = "tools/scripts/worktree/lean-cache-run.sh";
const PARTITION: &str = "tools/scripts/worktree/lean-cache-input.sh";
const SOURCE_DIGEST: &str = "0d2c772e13ebc3576fde8f9c49531f956d16f0027cd63b6757df58db270c254b";
const PARTITION_DIGEST: &str = "04c0587304c61849c8e7d5ca7e94fb3928018d1ff009d7ca9aa22165d998225f";
const PROVIDER: &str = "TRURETURING_FILEMAP_COMPILED_JUDGE_RUNTIME";
const RUNTIME: &str = "trureturing-compiled-judge-runtime";
const DRIVER: &str = "trureturing-compiled-judge";

pub(super) fn runtime_platform() -> Result<(&'static str, &'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "aarch64") => Ok((
            "linux-arm64",
            "linux-aarch64",
            "ce4a2711a5bd9b092e39a9d058f25ba3688ef74709620fa85c26e4dd5eab62b4",
        )),
        ("linux", "x86_64") => Ok((
            "linux-x64",
            "linux-x86_64",
            "d79dbd658e219094cf7a9cc08a549a0a94d9acc167cb07b1c7c89491f38aa82b",
        )),
        ("macos", "aarch64") => Ok((
            "macos-arm64",
            "macos-aarch64",
            "5167803b13e75acb210222cb06f46edb094f2fd3124af87976f7f02e7cb6f8db",
        )),
        _ => Err("unsupported compiled-judge runtime platform".into()),
    }
}

pub(super) fn selected_tool(host: &Path, name: &str) -> Result<toml::Table> {
    let config = name.strip_prefix("trureturing-").unwrap();
    let path = host.join(format!(".config/mise/conf.d/{config}.toml"));
    let text = fs::read_to_string(&path).map_err(|error| read_error(&path, error))?;
    let pin: toml::Table = text
        .parse()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    pin.get("tools")
        .and_then(|tools| tools.get(format!("http:{name}")))
        .and_then(toml::Value::as_table)
        .filter(|tool| {
            tool.get("version")
                .and_then(toml::Value::as_str)
                .is_some_and(|v| !v.is_empty())
        })
        .cloned()
        .ok_or_else(|| format!("{}: missing {name} version", path.display()))
}

pub(super) fn verify_runtime_pin(tool: &toml::Table, platform: &str, asset: &str) -> Result<()> {
    verify_transport(tool, platform, asset, false)
}

pub(super) fn verify_transport(
    tool: &toml::Table,
    platform: &str,
    asset: &str,
    lake: bool,
) -> Result<()> {
    let version = tool
        .get("version")
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let fixed = version.starts_with(|c: char| c.is_ascii_digit())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b));
    let layout = tool
        .get("strip_components")
        .and_then(toml::Value::as_integer)
        == Some(0)
        && tool.get("bin_path").and_then(toml::Value::as_str) == Some(".");
    let (prefix, name) = if lake {
        ("lake-build-runtime", "lake")
    } else {
        ("compiled-judge-runtime", RUNTIME)
    };
    let url = format!(
        "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/{prefix}-v{version}/{name}-{asset}.tar.gz"
    );
    let transport = tool.get("platforms").and_then(|p| p.get(platform));
    let canonical = transport
        .and_then(|t| t.get("url"))
        .and_then(toml::Value::as_str)
        == Some(&url);
    let digest = transport
        .and_then(|t| t.get("checksum"))
        .and_then(toml::Value::as_str)
        .and_then(|v| v.strip_prefix("sha256:"))
        .unwrap_or("");
    if !policy::filemap_scoped_lean_runtime_pin(fixed, layout, canonical, digest.as_bytes()) {
        return Err(
            "expected a checksum-pinned compiled-judge runtime from its published platform release"
                .into(),
        );
    }
    Ok(())
}

pub(super) fn verified_workspace(
    host: &Path,
    registry: &Registry,
    rows: &[facts::WorktreeRow],
) -> Result<OwnedFd> {
    for path in [
        ".config/mise/conf.d/compiled-judge-runtime.toml",
        ".config/mise/conf.d/compiled-judge.toml",
    ] {
        if !registry.tracked_judge_program(path, rows.iter().find(|row| row.path == path)) {
            return Err(format!("{path}: missing registered compiled workspace"));
        }
    }
    let command = std::env::var_os(PROVIDER).ok_or_else(|| format!("missing {PROVIDER}"))?;
    open_package(host, Path::new(&command), true)
}

const WORKSPACE_ARCHIVES: &[(&str, &str)] = &[
    (
        "linux-arm64",
        "sha256:a002826d155daecf398c13a00ac1f2f54e881e47c74461f89d8ef2dcf1f60abe",
    ),
    (
        "linux-x64",
        "sha256:6aea30c992ae2fa4138f3a5e480071157e25da839c6be8c00bcc8c36af518a21",
    ),
    (
        "macos-arm64",
        "sha256:7c73d94b76f523db2ee829cbfb5f63f6faaf5c9f05b5d95b51356451638bfacd",
    ),
];

fn verify_reader_pin(tool: &toml::Table, platform: &str) -> Result<()> {
    let version = tool
        .get("version")
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let checksum = tool
        .get("platforms")
        .and_then(|p| p.get(platform))
        .and_then(|p| p.get("checksum"))
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    if !WORKSPACE_ARCHIVES.iter().any(|&(name, digest)| {
        policy::filemap_workspace_release(
            version,
            platform,
            checksum,
            "0.1.0-alpha.66.pr.839.from.459",
            name,
            digest,
        )
    }) {
        return Err("expected the issued compiled workspace for shared readers".into());
    }
    Ok(())
}

fn verified_package(host: &Path, reference: &Path) -> Result<OwnedFd> {
    open_package(host, reference, false)
}

fn open_package(host: &Path, reference: &Path, shared_readers: bool) -> Result<OwnedFd> {
    if !reference.is_absolute() {
        return Err("expected an absolute executable path".into());
    }
    let executable = reference
        .canonicalize()
        .map_err(|error| read_error(reference, error))?;
    if executable.file_name() != Some(OsStr::new(RUNTIME)) {
        return Err(format!("expected the published {RUNTIME} executable"));
    }
    selected_tool(host, DRIVER)?;
    let (platform, asset, launcher) = runtime_platform()?;
    let runtime = selected_tool(host, RUNTIME)?;
    verify_runtime_pin(&runtime, platform, asset)?;
    if shared_readers {
        verify_reader_pin(&runtime, platform)?;
    }
    let package = release::open_root(executable.parent().unwrap())?;
    release::verified_package_member(&package, RUNTIME, Some(0o755), launcher)?;
    // These exact files bind the audited tools revision and the launcher's
    // staging manifest to the source bytes used through the host's Lean recipe.
    for (path, mode, digest) in [
        (
            "provenance.json",
            0o644,
            "00e52cd888f2844ac5219e6141f4ab08e4c420f5b061a3b0671483183abaa795",
        ),
        (
            "runtime-files.txt",
            0o644,
            "5e2ffa3678f3522d1b48ccb42c2b5289f41d11f6c60bec8aceb4d6d224195771",
        ),
    ] {
        release::verified_package_member(&package, path, Some(mode), digest)?;
    }
    Ok(package)
}

pub(super) struct Launcher {
    package: OwnedFd,
    contents: Vec<u8>,
}

fn observe(
    host: &Path,
    aggregate: bool,
    reference: Option<&OsStr>,
    rows: &[facts::WorktreeRow],
) -> Result<Option<Launcher>> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    let aggregate = aggregate || entry_exists(&host.join(release::PIN))?;
    let live = !aggregate
        && !staged_program_matches(
            host,
            SOURCE,
            SOURCE_DIGEST,
            &facts::indexed_tools_paths(host, rows)?,
        )?;
    if !policy::filemap_package_source_selected(aggregate, live) {
        return Ok(None);
    }
    let package = verified_package(host, Path::new(reference))?;
    let contents = release::verified_package_member(&package, SOURCE, Some(0o755), SOURCE_DIGEST)?;
    Ok(Some(Launcher { package, contents }))
}

// Reject malformed configuration before starting the inventory process.
// An existing source still gets to supersede a broken provider.
pub(super) fn launcher_reference(
    host: &Path,
    aggregate: bool,
) -> Result<Option<std::ffi::OsString>> {
    if aggregate {
        return Ok(None);
    }
    let reference = std::env::var_os(PROVIDER);
    if reference
        .as_ref()
        .is_some_and(|s| !Path::new(s).is_absolute())
        && !entry_exists(&host.join(SOURCE))?
    {
        return Err(format!("{PROVIDER}: expected an absolute executable path"));
    }
    Ok(reference)
}

pub(super) fn selected_launcher(
    host: &Path,
    reference: Option<&OsStr>,
    rows: &[facts::WorktreeRow],
) -> Result<Option<Launcher>> {
    observe(host, false, reference, rows).map_err(|error| format!("{PROVIDER}: {error}"))
}

fn partition_source(package: &OwnedFd) -> Result<Vec<u8>> {
    // The shell entry delegates partition and partition-path to this sibling.
    release::verified_package_member(
        package,
        "tools/scripts/worktree/lean_cache.py",
        Some(0o644),
        "f6b1c5a77b8ed75c7348c90051302677c676b0c326c39aeacbb4d8a9c2b1a5ac",
    )?;
    release::verified_package_member(package, PARTITION, Some(0o755), PARTITION_DIGEST)
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    inspection: &Scope,
    rows: &mut Vec<facts::WorktreeRow>,
    launcher: Option<Launcher>,
) -> Result<()> {
    let in_scope = |name| {
        policy::filemap_issued_program_in_scope(
            registry.registered_judge_program(name),
            inspection.includes(name),
        )
    };
    let mut members = Vec::new();
    if in_scope(PARTITION)
        && let Some(reference) = std::env::var_os(PROVIDER)
        && !entry_exists(&root.join(release::PIN))?
        && staged_program_matches(
            root,
            PARTITION,
            PARTITION_DIGEST,
            &facts::indexed_tools_paths(root, rows)?,
        )?
    {
        let contents = match launcher.as_ref() {
            Some(selected) => partition_source(&selected.package),
            None => {
                verified_package(root, Path::new(&reference)).and_then(|p| partition_source(&p))
            }
        }
        .map_err(|error| format!("{PROVIDER}: {error}"))?;
        members.push((PARTITION.to_owned(), facts::Mode::Executable, contents));
    }
    if in_scope(SOURCE)
        && let Some(selected) = launcher
    {
        members.push((
            SOURCE.to_owned(),
            facts::Mode::Executable,
            selected.contents,
        ));
    }
    if !members.is_empty() {
        supply_snapshot(root, rows, members)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256_hex;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::fs::symlink;

    #[test]
    fn shared_readers_require_the_selected_compiled_workspace() {
        for &(platform, _) in WORKSPACE_ARCHIVES {
            for &(other, checksum) in WORKSPACE_ARCHIVES {
                let pin = format!(
                    r#"
                    version = "0.1.0-alpha.66.pr.839.from.459"
                    [platforms.{platform}]
                    checksum = "{checksum}"
                "#
                );
                assert_eq!(
                    verify_reader_pin(&pin.parse().unwrap(), platform).is_ok(),
                    platform == other
                );
                for wrong in [
                    pin.replace(".459", ".451"),
                    pin.replace("sha256:", ""),
                    pin.replace(platform, "unknown"),
                ] {
                    assert!(verify_reader_pin(&wrong.parse().unwrap(), platform).is_err());
                }
            }
        }
    }

    #[test]
    fn transport_version_selects_the_pinned_release_and_platform() {
        let (platform, asset, _) = runtime_platform().unwrap();
        for version in [
            "0.1.0-alpha.1.pr.117",
            "0.1.0-alpha.3.pr.132",
            "0.1.0-alpha.4.pr.134",
        ] {
            let checksum = "0123456789abcdef".repeat(4);
            let raw = format!(
                r#"
                version = "{version}"
                strip_components = 0
                bin_path = "."
                [platforms.{platform}]
                url = "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/compiled-judge-runtime-v{version}/{RUNTIME}-{asset}.tar.gz"
                checksum = "sha256:{checksum}"
            "#
            );
            let check = |pin: &str| verify_runtime_pin(&pin.parse().unwrap(), platform, asset);
            check(&raw).unwrap();
            for bad in [
                raw.replace("github.com/", "example.invalid/"),
                raw.replace(
                    "releases/download/compiled-judge-runtime-v",
                    "releases/download/different-v",
                ),
                raw.replace(&format!("-{asset}.tar.gz"), "-other.tar.gz"),
                raw.replace(&checksum, "abcd"),
                raw.replace("sha256:", "sha1:"),
                raw.replace("strip_components = 0", "strip_components = 1"),
                raw.replace("bin_path = \".\"", "bin_path = \"bin\""),
                raw.replace(version, "../other"),
            ] {
                assert!(check(&bad).is_err(), "{bad}");
            }
        }
    }

    #[test]
    fn the_aggregate_and_existing_source_supersede_a_bad_reference() {
        let host = tempfile::tempdir().unwrap();
        let root = host.path();
        let invalid = Some(OsStr::new("relative"));
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let observe = |host: &Path, aggregate, reference| observe(host, aggregate, reference, &[]);

        assert!(observe(root, false, None).unwrap().is_none());
        assert!(observe(root, false, invalid).is_err());
        assert!(observe(root, true, invalid).unwrap().is_none());

        let pin = root.join(release::PIN);
        fs::create_dir(pin.parent().unwrap()).unwrap();
        symlink("missing", &pin).unwrap();
        assert!(observe(root, false, invalid).unwrap().is_none());
        fs::remove_file(pin).unwrap();

        let live = root.join(SOURCE);
        fs::create_dir_all(live.parent().unwrap()).unwrap();
        fs::write(&live, b"existing source").unwrap();
        assert!(observe(root, false, invalid).unwrap().is_none());
        assert_eq!(fs::read(&live).unwrap(), b"existing source");
        fs::remove_file(&live).unwrap();
        assert!(observe(root, false, invalid).is_err());
    }

    #[test]
    fn a_staged_launcher_deletion_supersedes_a_bad_provider() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .current_dir(root)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "-q"]);
        let source = root.join(SOURCE);
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, b"tracked").unwrap();
        git(&["add", "-f", SOURCE]);
        git(&[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "--no-gpg-sign",
            "-qm",
            "launcher",
        ]);
        git(&["rm", "-q", SOURCE]);
        assert!(
            observe(root, false, Some(OsStr::new("/missing")), &[])
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn package_member_requires_the_observed_bytes_and_executable_mode() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let package = release::open_root(&root).unwrap();
        let script = root.join(SOURCE);
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        let digest = sha256_hex(b"observed bytes");
        let verify = || release::verified_package_member(&package, SOURCE, Some(0o755), &digest);
        assert!(verify().is_err());
        fs::write(&script, b"observed bytes").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(verify().unwrap_err().contains("published mode"));
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(verify().unwrap(), b"observed bytes");
        fs::write(&script, b"changed bytes").unwrap();
        assert!(verify().unwrap_err().contains("SHA-256"));
        fs::rename(&script, root.join("other")).unwrap();
        symlink(root.join("other"), &script).unwrap();
        assert!(verify().is_err());
    }
}
