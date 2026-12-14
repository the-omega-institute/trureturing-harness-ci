use super::{Registry, Result, compiled_judge, facts, lean_report, release, scope::Scope};
use crate::policy;
use std::{os::fd::OwnedFd, path::Path};

const PROFILE: &str = "Meta/actions-shard-identity/mise.toml";
const TOOL: &str = "http:trureturing-compiler-cache";
const COMMAND: &str = "trureturing-compiler-cache";
const SHARD_VERSION: &str = "0.1.0-alpha.38.pr.294";
const PACK_VERSION: &str = "0.1.0-alpha.43.pr.320";
const ADOPTION_VERSION: &str = "0.1.0-alpha.45.pr.322";
const CODEC: &str = "tools/scripts/worktree/lean_actions_shards.py";
const MATERIAL: &str = "tools/scripts/worktree/cache_material.py";
const MODULES: &[(&str, &str)] = &[
    (CODEC, "TRURETURING_FILEMAP_ACTIONS_SHARDS_SHA256"),
    (
        "tools/scripts/worktree/lean_cache_shards.py",
        "TRURETURING_FILEMAP_ACTIONS_SHARD_LAYOUT_SHA256",
    ),
    (
        MATERIAL,
        "TRURETURING_FILEMAP_ACTIONS_CACHE_MATERIAL_SHA256",
    ),
];

// Checksums of the release tarball and bin/trureturing-compiler-cache for each platform.
const ISSUED: &[(&str, &str, &str, &str)] = &[
    (
        SHARD_VERSION,
        "linux-arm64",
        "69913019650c789cdfd0825d1794327eacf3393fe6a340c2ff4016f8b2ff68fa",
        "97e6dd760105955c5f39781612a3f1de11e787225e9f7e67abaef1c6adc31fa3",
    ),
    (
        SHARD_VERSION,
        "linux-x64",
        "e77481b0b7a8742801678785db5c6edd183c0e9c174139cdab047fae93c29398",
        "70b5cd83f3556bc8bbacef500cb9d68224702559da95f165e5d470c3db9c84af",
    ),
    (
        SHARD_VERSION,
        "macos-arm64",
        "f5059ff39ed1a2e0e1b4596ba9ec21d5a5cb77bebdb434474f58a30dac92b975",
        "a78c16babb113efd01003f54d8b17b1f4b9d964abca5aaf93be776e277bd97cf",
    ),
    (
        PACK_VERSION,
        "linux-arm64",
        "1ac0e7ec4f90f2d93c9acdcce35d6cbb8e1db77ca088da6d740deddafd9edd7a",
        "3f6fe63a9cc1b0ba53841719711e6730cd60c6c7d89374179151060c7adcba9c",
    ),
    (
        PACK_VERSION,
        "linux-x64",
        "efa526f557b676edd186444d90db0486220331bac00dc36998513f6baea6f2e0",
        "5da23181aa968b3d0596a3624d88b9a1e2ea4854f837ec40cdc2b56cef3325be",
    ),
    (
        PACK_VERSION,
        "macos-arm64",
        "17fca7ecd4bb671eb033bbac6371c3a2e99f140d93f916010ebf3cf2256d62b5",
        "cd14ad088e7fa1cd75f6454e5b15ffea9e0177efa9539cbeb859da814e21a9cb",
    ),
    (
        ADOPTION_VERSION,
        "linux-arm64",
        "e652e6cfbcffd0d9a147d541d54868fe893db4addee51183226e534c1ad2377f",
        "3f6fe63a9cc1b0ba53841719711e6730cd60c6c7d89374179151060c7adcba9c",
    ),
    (
        ADOPTION_VERSION,
        "linux-x64",
        "2b98d3261e20579ec5ff8c9681de5349081a26e1dd99676c8aad317e9c92d511",
        "5da23181aa968b3d0596a3624d88b9a1e2ea4854f837ec40cdc2b56cef3325be",
    ),
    (
        ADOPTION_VERSION,
        "macos-arm64",
        "cb9f943aceed1e2d56a66ff0b4fc37bc10f244200a67ba862fb8d5c3b9cd6ed8",
        "cd14ad088e7fa1cd75f6454e5b15ffea9e0177efa9539cbeb859da814e21a9cb",
    ),
];

fn pin(profile: &toml::Table, platform: &str, arch: &str) -> Result<&'static str> {
    let tool = profile
        .get("tools")
        .and_then(|tools| tools.get(TOOL))
        .ok_or_else(|| format!("{PROFILE}: missing {TOOL}"))?;
    let version = tool.get("version").and_then(toml::Value::as_str);
    let &(issued, _, archive, native) = ISSUED
        .iter()
        .find(|(issued, system, _, _)| Some(*issued) == version && *system == platform)
        .ok_or_else(|| format!("{PROFILE}: expected the issued {platform} compiler cache"))?;
    let selected = tool
        .get("platforms")
        .and_then(|platforms| platforms.get(platform));
    let url = format!(
        "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/compiler-cache-v{issued}/{COMMAND}-{arch}.tar.gz"
    );
    let digest = selected
        .and_then(|p| p.get("checksum"))
        .and_then(toml::Value::as_str)
        .and_then(|value| value.strip_prefix("sha256:"))
        .unwrap_or("");
    let canonical = selected
        .and_then(|p| p.get("url"))
        .and_then(toml::Value::as_str)
        == Some(&url);
    let layout = tool
        .get("strip_components")
        .and_then(toml::Value::as_integer)
        == Some(1)
        && tool.get("bin_path").and_then(toml::Value::as_str) == Some("bin");
    if !policy::filemap_issued_runtime_pin(
        version == Some(issued),
        layout,
        canonical,
        digest.as_bytes(),
        archive.as_bytes(),
    ) {
        return Err(format!(
            "{PROFILE}: expected the issued {platform} compiler cache"
        ));
    }
    Ok(native)
}

fn read_modules(
    package: &OwnedFd,
    native: &str,
    modules: &[(&str, String)],
) -> Result<Vec<(String, facts::Mode, Vec<u8>)>> {
    release::verified_package_member(
        package,
        "bin/trureturing-compiler-cache",
        Some(0o755),
        native,
    )?;
    let mut files = Vec::with_capacity(modules.len());
    for (path, digest) in modules {
        let member = format!("lib/checkpoint/{path}");
        let bytes = release::verified_package_member(package, &member, Some(0o644), digest)?;
        files.push((path.to_string(), facts::Mode::Plain, bytes));
    }
    Ok(files)
}

pub(super) fn supply(
    host: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE)) {
        return Ok(());
    }
    let selected: Vec<_> = MODULES
        .iter()
        .filter_map(|&(path, variable)| {
            let digest = std::env::var_os(variable)?;
            (scope.includes(path) && registry.registered_judge_program(path))
                .then_some((path, variable, digest))
        })
        .collect();
    if selected.is_empty() {
        return Ok(());
    }
    let indexed = facts::indexed_tools_paths(host, rows)?;
    let mut needed = Vec::new();
    for (path, variable, digest) in selected {
        if !facts::claimed_path(path, &indexed) {
            let value = digest
                .into_string()
                .ok()
                .filter(|v| policy::tools_release_digest(v.as_bytes()))
                .ok_or_else(|| format!("{variable}: expected a SHA-256 digest"))?;
            needed.push((path, value));
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let host = std::path::absolute(host).map_err(|error| error.to_string())?;
    let source = release::read_plain_source(&release::open_root(&host)?, PROFILE)?;
    let profile = std::str::from_utf8(&source)
        .map_err(|error| error.to_string())?
        .parse()
        .map_err(|error| format!("{PROFILE}: {error}"))?;
    let (platform, arch, _) = compiled_judge::runtime_platform()?;
    let native = pin(&profile, platform, arch)?;
    let exe = lean_report::scoped_executable(&host, PROFILE, TOOL, COMMAND)?;
    let package = exe
        .parent()
        .and_then(|bin| bin.parent().filter(|_| bin.ends_with("bin")))
        .ok_or_else(|| format!("{PROFILE}: expected bin/{COMMAND}"))?;
    let modules = read_modules(&release::open_root(package)?, native, &needed)?;
    super::workspace_package::supply_snapshot(&host, rows, modules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn shard_identity_pin_requires_its_registered_layout_and_release() {
        for &(version, platform, archive, native) in ISSUED {
            let arch = match platform {
                "linux-arm64" => "linux-aarch64",
                "linux-x64" => "linux-x86_64",
                "macos-arm64" => "macos-aarch64",
                _ => unreachable!(),
            };
            let profile = format!(
                r#"[tools."{TOOL}"]
version = "{version}"
bin_path = "bin"
strip_components = 1
[tools."{TOOL}".platforms.{platform}]
url = "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/compiler-cache-v{version}/{COMMAND}-{arch}.tar.gz"
checksum = "sha256:{archive}"
"#
            );
            assert_eq!(
                pin(&profile.parse().unwrap(), platform, arch).unwrap(),
                native
            );
            let other = ISSUED
                .iter()
                .find(|row| row.0 != version && row.1 == platform)
                .unwrap();
            for invalid in [
                profile.replace("strip_components = 1", "strip_components = 0"),
                profile.replace("bin_path = \"bin\"", "bin_path = \".\""),
                profile.replace(archive, native),
                profile.replace(archive, other.2),
                profile.replace("releases/download", "other/download"),
                profile.replace(version, "0.1.0"),
            ] {
                assert!(pin(&invalid.parse().unwrap(), platform, arch).is_err());
            }
        }
    }

    #[test]
    fn actions_shard_identity_requires_its_native_binary_and_packaged_module() {
        for &(path, _) in MODULES {
            exercise_module(path);
        }
    }

    fn exercise_module(path: &str) {
        let root = tempfile::tempdir().unwrap();
        let package = release::open_root(root.path()).unwrap();
        let binary = root.path().join("bin").join(COMMAND);
        let module = root.path().join("lib/checkpoint").join(path);
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::create_dir_all(module.parent().unwrap()).unwrap();
        let native = crate::sha256_hex(b"compiler cache");
        let expected = crate::sha256_hex(b"identity module");
        let selected = [(path, expected.clone())];
        fs::write(&binary, b"compiler cache").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(read_modules(&package, &native, &selected).is_err());
        fs::write(&module, b"identity module").unwrap();
        fs::set_permissions(&module, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            read_modules(&package, &native, &selected).unwrap()[0].2,
            b"identity module"
        );
        assert!(read_modules(&package, &expected, &selected).is_err());
        assert!(read_modules(&package, &native, &[(path, native.clone())]).is_err());
        fs::set_permissions(&module, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(read_modules(&package, &native, &selected).is_err());
        fs::remove_file(&module).unwrap();
        symlink(&binary, &module).unwrap();
        assert!(read_modules(&package, &native, &[(path, native.clone())]).is_err());
    }
}
