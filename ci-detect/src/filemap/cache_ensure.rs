//! Resolve the launcher and archive inputs staged by the issued cache-ensure runtime.
use super::{Registry, Result, compiled_judge, facts, lean_report, release, scope::Scope};
use std::{collections::BTreeSet, path::Path};

const PROFILE: &str = "Meta/lean-cache-ensure/mise.toml";
const PROGRAM: &str = "trureturing-compiled-judge-runtime";
const TOOL: &str = "http:trureturing-compiled-judge-runtime";
const NATIVE_ENSURE: &str = "0.1.0-beta.2.pr.448";
const REISSUED_ENSURE: &str = "0.1.0-alpha.66.pr.839.from.448";
const SHELL: &str = "tools/scripts/worktree/lean-cache-ensure.sh";
const BINDING: &str = "TRURETURING_FILEMAP_CACHE_ENSURE_INPUTS_SHA256";
const INPUTS: &[(&str, u32)] = &[
    ("tools/scripts/maintenance_log.py", 0o644),
    (SHELL, 0o644),
    ("tools/scripts/worktree/lean_actions.py", 0o644),
    ("tools/scripts/worktree/lean_cache_generation.py", 0o644),
    (
        "tools/scripts/worktree/lean_generation_checkpoints.py",
        0o644,
    ),
    ("tools/scripts/worktree/lean_generation_facets.py", 0o644),
    ("tools/scripts/worktree/lean_generation_index.py", 0o644),
    ("tools/scripts/worktree/lean_generation_objects.py", 0o644),
    ("tools/scripts/worktree/lean_generation_plan.py", 0o644),
    ("tools/scripts/worktree/lean_generation_remote.py", 0o644),
    ("tools/scripts/worktree/lean_module_cache.py", 0o644),
    ("tools/scripts/worktree/lean_module_dag.py", 0o644),
    ("tools/scripts/worktree/lean_release_sparse.py", 0o644),
    ("tools/scripts/worktree/lean_release_sparse_pack.py", 0o644),
    (
        "tools/scripts/worktree/lean_release_volume_remote.py",
        0o644,
    ),
    ("tools/scripts/worktree/lean_release_volumes.py", 0o644),
];

// Cache ensure starts the Release fetcher when a main checkout has a cold project cache.
const FETCH_BINDING: &str = "TRURETURING_FILEMAP_CACHE_ARCHIVE_READER_SHA256";
const FETCH_INPUTS: &[(&str, u32)] = &[
    ("tools/scripts/report/lean-report-selection.py", 0o644),
    ("tools/scripts/worktree/lean-cache-publish.sh", 0o755),
    ("tools/scripts/worktree/lean_cache.py", 0o644),
    ("tools/scripts/worktree/lean_cache_release.py", 0o644),
    ("tools/scripts/worktree/lean_cache_release_io.py", 0o644),
    ("tools/scripts/worktree/lean_cache_topology.py", 0o644),
];

// The cold project fetch imports this module from the selected package's private reader.
const INVENTORY_BINDING: &str = "TRURETURING_FILEMAP_CACHE_ARTIFACT_INVENTORY_SHA256";
const INVENTORY_INPUTS: &[(&str, u32)] =
    &[("tools/scripts/worktree/lean_artifact_inventory.py", 0o644)];

// The cache fetch resolves the project release, restores compiler shards and validates reports.
const SHARD_BINDING: &str = "TRURETURING_FILEMAP_CACHE_PROJECT_SHARD_SOURCES_SHA256";
const SHARD_INPUTS: &[(&str, u32)] = &[
    ("tools/lean-inspector/publication.py", 0o644),
    ("tools/scripts/worktree/lean_compile_layers.py", 0o644),
    ("tools/scripts/worktree/lean_module_remote.py", 0o644),
    ("tools/scripts/worktree/lean_module_shards.py", 0o644),
    ("tools/scripts/worktree/lean_release_index.py", 0o644),
];

struct Package {
    dir: std::os::fd::OwnedFd,
    native_ensure: bool,
}

fn package(root: &Path) -> Result<Package> {
    let host = release::open_root(root)?;
    let manifest = release::read_plain_source(&host, PROFILE)?;
    let profile: toml::Table = std::str::from_utf8(&manifest)
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|e| format!("{PROFILE}: {e}"))?;
    let tool = profile
        .get("tools")
        .and_then(|t| t.get(TOOL))
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("{PROFILE}: missing {TOOL}"))?;
    let (platform, asset, _) = compiled_judge::runtime_platform()?;
    let (executable, native_ensure) = issued_runtime(tool, platform, asset)?;
    let selected = lean_report::scoped_executable(root, PROFILE, TOOL, PROGRAM)?;
    let dir = release::open_root(selected.parent().unwrap())?;
    release::verified_package_member(&dir, PROGRAM, Some(0o755), executable)?;
    Ok(Package { dir, native_ensure })
}

fn issued_runtime(tool: &toml::Table, platform: &str, asset: &str) -> Result<(&'static str, bool)> {
    compiled_judge::verify_runtime_pin(tool, platform, asset)?;
    let version = tool
        .get("version")
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let (archive, executable) = match (version, platform) {
        ("0.1.0-beta.1.pr.205", "linux-arm64") => (
            "sha256:897eebbd08fd7aa822b539e7b954f8ef756e098b670fad88106f892b5af3938d",
            "15f438a2ef46baaab666d13950f53b0736d9e09861b2fc945f4f538221dc50c2",
        ),
        ("0.1.0-beta.1.pr.205", "linux-x64") => (
            "sha256:09ee7faa929f1ee574ae06f891a693490fea2484506546f26bf00be7c8e9e846",
            "fa94c99cd7d0d8df1fe035d8e0a19bce11a450d1606102737d3370d5710d2f7b",
        ),
        ("0.1.0-beta.1.pr.205", "macos-arm64") => (
            "sha256:bc2a3db3666c6f70941d395f0a387d71ba608208e9d6909da91714136652bb91",
            "8912641e988c512bb1943adb54c8a1a7fb9de1f30d3ef2ada8dfe8dbf2b56c9f",
        ),
        ("0.1.0-beta.1.pr.289", "linux-arm64") => (
            "sha256:9dc46ca26dfa8b24604ef106dd79fc4626597600d568762285f982085b3dd8ab",
            "6dad5c0b5f9aa69978bda86c8495e443abb6a23edc81f2062517aba15a4f92b7",
        ),
        ("0.1.0-beta.1.pr.289", "linux-x64") => (
            "sha256:24bb5f0e2d4241fe71c6780d31ef29be8ae1ac184824d8962b9195b0bf264263",
            "072e1a79eb7c48f60ef584ed8c6bb6b4625ad03a18fd66f16fdf2a7f2bb66d9a",
        ),
        ("0.1.0-beta.1.pr.289", "macos-arm64") => (
            "sha256:03759c8bc20353d6c0ace97255884ab43780b618a6f296857cbcaa110710dbc4",
            "1c01d9ec5888940467596b8de1a214ef145675d2db325ab7e5d8a2576b4f8c45",
        ),
        (NATIVE_ENSURE, "linux-arm64") => (
            "sha256:8b22d6b80fb0682f008462e1273137f94b9c5c25e89d242d8193bb63156b1783",
            "ab7a990e36d774cd1b03204c3836fc63227b5ec6ebb70ef4e01e58e8d42e2359",
        ),
        (NATIVE_ENSURE, "linux-x64") => (
            "sha256:b9084b27a7537c5c81a74c849a5afe2f3e0b24f5a7d7c14571db2ecc7eb01fbf",
            "21b7fdcff171aeea91601fdc4f944b293f11c4eedaeded6bdbc078d36105218d",
        ),
        (NATIVE_ENSURE, "macos-arm64") => (
            "sha256:c6f555da6fe14c379b1fa9c7427ea81145f1ea8dd440c398c8a977333348eb5f",
            "ad704ee8a3b374c43bb204e5b1eb11125fa22fc7db46f06374f0a8ddffdf4486",
        ),
        (REISSUED_ENSURE, "linux-arm64") => (
            "sha256:c17d2abb981370b6865ee835ca7ce3c30c1455daa41353c6c45bbb294f637c6a",
            "ab7a990e36d774cd1b03204c3836fc63227b5ec6ebb70ef4e01e58e8d42e2359",
        ),
        (REISSUED_ENSURE, "linux-x64") => (
            "sha256:d3e4687a767e93d8602de4c5d4be6f0d93fdb99a485f6237230a123360493acc",
            "21b7fdcff171aeea91601fdc4f944b293f11c4eedaeded6bdbc078d36105218d",
        ),
        (REISSUED_ENSURE, "macos-arm64") => (
            "sha256:aa0ec8ffb8c0a2ac87de4b1abc4210cce6939fefb975b7fbee7af26dbd00521a",
            "ad704ee8a3b374c43bb204e5b1eb11125fa22fc7db46f06374f0a8ddffdf4486",
        ),
        _ => {
            return Err(format!(
                "{PROFILE}: expected an issued cache-ensure runtime for {platform}"
            ));
        }
    };
    if tool["platforms"][platform]
        .get("checksum")
        .and_then(toml::Value::as_str)
        != Some(archive)
    {
        return Err(format!(
            "{PROFILE}: expected the issued cache-ensure runtime for {platform}"
        ));
    }
    let native = crate::policy::filemap_profile_identity(version, NATIVE_ENSURE, REISSUED_ENSURE);
    Ok((executable, native))
}

fn native_inputs() -> Vec<(&'static str, u32)> {
    INPUTS
        .iter()
        .copied()
        .filter(|&(path, _)| path != SHELL)
        .collect()
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let groups = [
        (BINDING, INPUTS),
        (FETCH_BINDING, FETCH_INPUTS),
        (INVENTORY_BINDING, INVENTORY_INPUTS),
        (SHARD_BINDING, SHARD_INPUTS),
    ];
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE))
        || groups
            .iter()
            .all(|(variable, _)| std::env::var_os(variable).is_none())
    {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(root, rows)?;
    let root = std::path::absolute(root).map_err(|e| e.to_string())?;
    let mut selected_package = None;
    let mut files = Vec::new();
    for (variable, sources) in groups {
        let Some(binding) = std::env::var_os(variable) else {
            continue;
        };
        let mut needed = BTreeSet::new();
        for &(path, _) in sources {
            if scope.includes(path)
                && registry.registered_judge_program(path)
                && !facts::claimed_path(path, &claimed)
            {
                needed.insert(path);
            }
        }
        if needed.is_empty() {
            continue;
        }
        let expected = binding
            .to_str()
            .filter(|s| crate::policy::tools_release_digest(s.as_bytes()))
            .ok_or_else(|| format!("{variable}: expected a SHA-256 digest"))?;
        let selected = match &selected_package {
            Some(dir) => dir,
            None => selected_package.insert(package(&root)?),
        };
        let native;
        let sources = if variable == BINDING && selected.native_ensure {
            native = native_inputs();
            native.as_slice()
        } else {
            sources
        };
        let sources = release::registered_source_files(
            &selected.dir,
            sources,
            expected,
            "cache-ensure workspace",
        )?;
        for (path, mode, mut bytes) in sources {
            if !needed.contains(path.as_str()) {
                continue;
            }
            if variable == INVENTORY_BINDING && facts::entry_exists(&root.join(&path))? {
                bytes = super::lean_build::workspace_reader(&root, registry, rows, &path)?;
            }
            files.push((path, mode, bytes));
        }
    }
    if files.is_empty() {
        return Ok(());
    }
    super::workspace_package::supply_snapshot(&root, rows, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn pin(version: &str, platform: &str, asset: &str, digest: &str) -> toml::Table {
        format!(
            r#"version = "{version}"
            strip_components = 0
            bin_path = "."
            [platforms.{platform}]
            url = "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/compiled-judge-runtime-v{version}/{PROGRAM}-{asset}.tar.gz"
            checksum = "sha256:{digest}""#
        )
        .parse()
        .unwrap()
    }

    #[test]
    fn cache_ensure_binds_each_archive_to_its_version_and_platform_before_mise() {
        let platforms = [
            (
                "linux-arm64",
                "linux-aarch64",
                "8b22d6b80fb0682f008462e1273137f94b9c5c25e89d242d8193bb63156b1783",
                "c17d2abb981370b6865ee835ca7ce3c30c1455daa41353c6c45bbb294f637c6a",
            ),
            (
                "linux-x64",
                "linux-x86_64",
                "b9084b27a7537c5c81a74c849a5afe2f3e0b24f5a7d7c14571db2ecc7eb01fbf",
                "d3e4687a767e93d8602de4c5d4be6f0d93fdb99a485f6237230a123360493acc",
            ),
            (
                "macos-arm64",
                "macos-aarch64",
                "c6f555da6fe14c379b1fa9c7427ea81145f1ea8dd440c398c8a977333348eb5f",
                "aa0ec8ffb8c0a2ac87de4b1abc4210cce6939fefb975b7fbee7af26dbd00521a",
            ),
        ];
        for (platform, asset, old, new) in platforms {
            let select = |version, digest| {
                issued_runtime(&pin(version, platform, asset, digest), platform, asset)
            };
            let (launcher, native) = select(NATIVE_ENSURE, old).unwrap();
            assert!(native);
            assert_eq!(select(REISSUED_ENSURE, new).unwrap(), (launcher, true));
            let mismatch =
                format!("{PROFILE}: expected the issued cache-ensure runtime for {platform}");
            assert_eq!(select(REISSUED_ENSURE, old).unwrap_err(), mismatch);
            assert_eq!(select(NATIVE_ENSURE, new).unwrap_err(), mismatch);
            for (other, _, _, swapped) in platforms {
                if platform != other {
                    assert_eq!(select(REISSUED_ENSURE, swapped).unwrap_err(), mismatch);
                }
            }
            assert_eq!(
                select("0.1.0-alpha.66.pr.839.from.451", new).unwrap_err(),
                format!("{PROFILE}: expected an issued cache-ensure runtime for {platform}")
            );
            let mut stale = pin(NATIVE_ENSURE, platform, asset, new);
            stale["version"] = REISSUED_ENSURE.into();
            assert_eq!(
                issued_runtime(&stale, platform, asset).unwrap_err(),
                "expected a checksum-pinned compiled-judge runtime from its published platform release"
            );
        }
    }

    #[test]
    fn older_cache_ensure_commands_still_require_the_shell() {
        for (version, digest) in [
            (
                "0.1.0-beta.1.pr.205",
                "897eebbd08fd7aa822b539e7b954f8ef756e098b670fad88106f892b5af3938d",
            ),
            (
                "0.1.0-beta.1.pr.289",
                "9dc46ca26dfa8b24604ef106dd79fc4626597600d568762285f982085b3dd8ab",
            ),
        ] {
            let tool = pin(version, "linux-arm64", "linux-aarch64", digest);
            let (_, native) = issued_runtime(&tool, "linux-arm64", "linux-aarch64").unwrap();
            assert!(!native);
        }
    }

    #[test]
    fn cache_ensure_requires_all_sixteen_staged_inputs() {
        check_group(INPUTS, 16);
    }
    #[test]
    fn native_cache_ensure_requires_every_input_except_the_retired_launcher() {
        let sources = native_inputs();
        assert!(sources.iter().all(|&(path, _)| path != SHELL));
        check_group(&sources, 15);
    }
    #[test]
    fn cache_archive_reader_requires_its_launcher_and_five_python_sources() {
        check_group(FETCH_INPUTS, 6);
    }
    #[test]
    fn archive_inventory_requires_the_private_project_module_reader() {
        check_group(INVENTORY_INPUTS, 1);
    }
    #[test]
    fn project_shard_restore_requires_its_five_executed_sources() {
        check_group(SHARD_INPUTS, 5);
    }
    fn check_group(group: &[(&str, u32)], count: usize) {
        let install = tempfile::tempdir().unwrap();
        let mut records = Vec::new();
        for &(path, mode) in group {
            let f = install.path().join(path);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(&f, path).unwrap();
            fs::set_permissions(&f, fs::Permissions::from_mode(mode)).unwrap();
            records.extend_from_slice(
                format!(
                    "{path}\x00100{mode:o}\x00{}\x00",
                    crate::sha256_hex(path.as_bytes())
                )
                .as_bytes(),
            );
        }
        let dir = release::open_root(install.path()).unwrap();
        let digest = crate::sha256_hex(&records);
        let verify =
            || release::registered_source_files(&dir, group, &digest, "cache-ensure workspace");
        assert_eq!(verify().unwrap().len(), count);
        for &(path, mode) in group {
            let f = install.path().join(path);
            fs::remove_file(&f).unwrap();
            assert!(verify().is_err());
            fs::write(&f, "changed").unwrap();
            fs::set_permissions(&f, fs::Permissions::from_mode(mode)).unwrap();
            assert!(verify().is_err());
            fs::write(&f, path).unwrap();
            assert!(verify().is_ok());
        }
        let f = install.path().join(group[0].0);
        fs::set_permissions(&f, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(verify().is_err());
        fs::remove_file(&f).unwrap();
        let other = install.path().join("other-source");
        fs::write(&other, group[0].0).unwrap();
        symlink(other, f).unwrap();
        assert!(verify().is_err());
    }
}
