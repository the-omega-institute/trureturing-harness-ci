use super::{
    Registry, Result,
    facts::{self, entry_exists, read_error},
    release,
    scope::Scope,
};
use crate::policy;
use rustix::fd::OwnedFd;
use std::{ffi::OsStr, fs, path::Path};

pub(super) const LEAN_BUILD: &str = "lean-build";
pub(super) const SOURCE: &str = "tools/scripts/worktree/lean-cache-run.sh";
const PARTITION: &str = "tools/scripts/worktree/lean-cache-input.sh";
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
    let tag = format!("compiled-judge-runtime-v{version}");
    let url = format!(
        "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/{tag}/{RUNTIME}-{asset}.tar.gz"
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

fn verified_package(host: &Path, reference: &Path) -> Result<OwnedFd> {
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
    verify_runtime_pin(&selected_tool(host, RUNTIME)?, platform, asset)?;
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

fn observe(
    host: &Path,
    aggregate: bool,
    reference: Option<&OsStr>,
    need_partition: bool,
) -> Result<Option<PublishedSources>> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    let aggregate = aggregate || entry_exists(&host.join(release::PIN))?;
    let live = !aggregate && entry_exists(&host.join(SOURCE))?;
    let need_launcher = policy::filemap_package_source_selected(aggregate, live);
    if aggregate || (!need_launcher && !need_partition) {
        return Ok(None);
    }
    let package = verified_package(host, Path::new(reference))?;
    let launcher = need_launcher
        .then(|| {
            release::verified_package_member(
                &package,
                SOURCE,
                Some(0o755),
                "0d2c772e13ebc3576fde8f9c49531f956d16f0027cd63b6757df58db270c254b",
            )
        })
        .transpose()?;
    let partition = need_partition
        .then(|| partition_source(&package))
        .transpose()?;
    Ok(Some(PublishedSources {
        launcher,
        partition,
    }))
}

struct PublishedSources {
    launcher: Option<Vec<u8>>,
    partition: Option<Vec<u8>>,
}

fn partition_source(package: &OwnedFd) -> Result<Vec<u8>> {
    // The shell entry delegates partition and partition-path to this sibling.
    release::verified_package_member(
        package,
        "tools/scripts/worktree/lean_cache.py",
        Some(0o644),
        "f6b1c5a77b8ed75c7348c90051302677c676b0c326c39aeacbb4d8a9c2b1a5ac",
    )?;
    release::verified_package_member(
        package,
        PARTITION,
        Some(0o755),
        "04c0587304c61849c8e7d5ca7e94fb3928018d1ff009d7ca9aa22165d998225f",
    )
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    inspection: &Scope,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<bool> {
    let reference = std::env::var_os(PROVIDER);
    if reference.is_none() || entry_exists(&root.join(release::PIN))? {
        return Ok(false);
    }
    let in_scope = |name| {
        policy::filemap_issued_program_in_scope(
            registry.registered_judge_program(name),
            inspection.includes(name),
        )
    };
    let need_partition = in_scope(PARTITION)
        && !facts::host_owns(root, PARTITION, &facts::indexed_tools_paths(root, rows)?)?;
    let Some(sources) = observe(root, false, reference.as_deref(), need_partition)
        .map_err(|error| format!("{PROVIDER}: {error}"))?
    else {
        return Ok(false);
    };
    let verified_launcher = sources.launcher.is_some();
    let members = [
        (SOURCE, sources.launcher.filter(|_| in_scope(SOURCE))),
        (PARTITION, sources.partition),
    ];
    let selected = members.into_iter().filter_map(|(name, bytes)| {
        bytes.map(|bytes| (name.to_owned(), facts::Mode::Executable, bytes))
    });
    facts::supply_published_with_modes(root, rows, selected)?;
    Ok(verified_launcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256_hex;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::fs::symlink;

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

        assert!(observe(root, false, None, false).unwrap().is_none());
        assert!(observe(root, false, invalid, false).is_err());
        assert!(observe(root, true, invalid, false).unwrap().is_none());

        let pin = root.join(release::PIN);
        fs::create_dir(pin.parent().unwrap()).unwrap();
        symlink("missing", &pin).unwrap();
        assert!(observe(root, false, invalid, false).unwrap().is_none());
        fs::remove_file(pin).unwrap();

        let live = root.join(SOURCE);
        fs::create_dir_all(live.parent().unwrap()).unwrap();
        fs::write(&live, b"existing source").unwrap();
        assert!(observe(root, false, invalid, false).unwrap().is_none());
        assert!(observe(root, false, invalid, true).is_err());
        assert!(observe(root, true, invalid, true).unwrap().is_none());
        assert_eq!(fs::read(&live).unwrap(), b"existing source");
        fs::remove_file(&live).unwrap();
        assert!(observe(root, false, invalid, false).is_err());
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
