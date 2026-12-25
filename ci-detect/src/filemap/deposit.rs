//! Verify the frozen ledger consumer in the deposit package selected by this checkout.
use super::{Registry, Result, actors, compiled_judge, facts, release};
use crate::policy;
use std::path::Path;

const PROFILE: &str = "Meta/lean-deposit-standalone/mise.toml";
const PROGRAM: &str = "trureturing-lean-deposit";
const TOOL: &str = "http:trureturing-lean-deposit";
const BINDING: &str = "filemap_dag_ledger_align_writer_sha256";
const SOURCE: &str = "tools/StrataLint.Cli/Commands/Ledger/DagLedgerAlignWriter.cs";
const MEMBER: &str = "sources/tools/StrataLint.Cli/Commands/Ledger/DagLedgerAlignWriter.cs";
const WRITER: &str = "DagLedgerAlignWriter";

const NATIVE: &str = "filemap_lean_deposit_sha256";

#[derive(Debug, PartialEq)]
enum Binding<'a> {
    Source(&'a str),
    Executable(&'a str),
}

fn binding(profile: &toml::Table) -> Result<Option<(&str, Binding<'_>)>> {
    let Some(vars) = profile.get("vars") else {
        return Ok(None);
    };
    let legacy = vars.get(BINDING);
    let native = vars
        .as_table()
        .is_some_and(|table| table.keys().any(|key| key.starts_with(NATIVE)));
    if legacy.is_none() && !native {
        return Ok(None);
    }
    if !policy::filemap_deposit_binding(legacy.is_some(), native) {
        return Err(format!("{PROFILE}: ambiguous deposit writer identity"));
    }
    let (platform, asset, _) = compiled_judge::runtime_platform()?;
    let platform_key = format!("{NATIVE}_{}", platform.replace('-', "_"));
    let key = if native {
        platform_key.as_str()
    } else {
        BINDING
    };
    let value = vars.get(key);
    let digest = value
        .and_then(toml::Value::as_str)
        .filter(|s| policy::tools_release_digest(s.as_bytes()))
        .ok_or_else(|| format!("{PROFILE}: invalid {key} for {platform}"))?;
    let tool = profile.get("tools").and_then(|tools| tools.get(TOOL));
    let version = tool
        .and_then(|t| t.get("version"))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{PROFILE}: missing deposit version"))?;
    let fixed = version.starts_with(|c: char| c.is_ascii_digit())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b));
    let release_url = format!(
        "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/deposit-v{version}/trureturing-lean-deposit-{asset}.tar.gz"
    );
    let platform_pin = tool
        .and_then(|t| t.get("platforms"))
        .and_then(|t| t.get(platform));
    let checksum = platform_pin
        .and_then(|p| p.get("checksum"))
        .and_then(toml::Value::as_str)
        .and_then(|s| s.strip_prefix("sha256:"))
        .unwrap_or("");
    let canonical = platform_pin
        .and_then(|p| p.get("url"))
        .and_then(toml::Value::as_str)
        == Some(release_url.as_str());
    let layout = tool
        .and_then(|t| t.get("strip_components"))
        .and_then(toml::Value::as_integer)
        == Some(0)
        && tool
            .and_then(|t| t.get("bin_path"))
            .and_then(toml::Value::as_str)
            == Some(".");
    if !policy::filemap_scoped_lean_runtime_pin(fixed, layout, canonical, checksum.as_bytes()) {
        return Err(format!(
            "{PROFILE}: expected a checksum-pinned deposit release for {platform}"
        ));
    }
    let binding = if native {
        Binding::Executable(digest)
    } else {
        Binding::Source(digest)
    };
    Ok(Some((version, binding)))
}

fn verify_writer(package: &Path, binding: Binding<'_>) -> Result<()> {
    if !package.is_absolute() {
        return Err("expected an absolute deposit installation".into());
    }
    let root = release::open_root(package)?;
    let digest = match binding {
        Binding::Executable(digest) => {
            release::verified_package_member(&root, PROGRAM, Some(0o755), digest)?;
            return Ok(());
        }
        Binding::Source(digest) => digest,
    };
    let bytes = release::verified_package_member(&root, MEMBER, Some(0o644), digest)?;
    if !actors::declares_type(&bytes, WRITER)? {
        return Err(format!("{MEMBER} does not declare {WRITER}"));
    }
    Ok(())
}

fn source_selected(root: &Path, rows: &[facts::WorktreeRow]) -> Result<bool> {
    if facts::entry_exists(&root.join(release::PIN))? {
        return Ok(false);
    }
    let claimed = facts::indexed_tools_paths(root, rows)?;
    Ok(policy::filemap_package_source_selected(
        false,
        facts::host_owns(root, SOURCE, &claimed)?,
    ))
}

pub(super) fn selected(
    root: &Path,
    registry: &Registry,
    rows: &[facts::WorktreeRow],
) -> Result<bool> {
    let sources = registry.matches(SOURCE);
    if !policy::filemap_deposit_registration(
        registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE)),
        sources.len(),
        sources
            .first()
            .is_some_and(|entry| entry.kind == super::entry::Kind::Program),
    ) || !source_selected(root, rows)?
    {
        return Ok(false);
    }
    let directory = release::open_root(root)?;
    let bytes = release::read_package_file(&directory, PROFILE, None)?
        .ok_or_else(|| format!("missing {PROFILE}"))?;
    let profile = std::str::from_utf8(&bytes)
        .map_err(|error| format!("{PROFILE}: {error}"))?
        .parse::<toml::Table>()
        .map_err(|error| format!("{PROFILE}: {error}"))?;
    let Some((version, identity)) = binding(&profile)? else {
        return Ok(false);
    };
    let executable = super::lean_report::scoped_executable(
        root,
        PROFILE,
        &format!("{TOOL}@{version}"),
        PROGRAM,
    )?;
    let package = executable.parent().unwrap();
    if package.file_name() != Some(std::ffi::OsStr::new(version)) {
        return Err(format!(
            "{PROFILE}: expected the selected deposit version {version}"
        ));
    }
    verify_writer(package, identity)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        process::Command,
    };

    #[test]
    fn retired_source_pattern_still_requires_the_registered_deposit_profile() {
        use policy::filemap_deposit_registration as eligible;
        assert!(eligible(true, 0, false));
        assert!(eligible(true, 1, true));
        assert!(!eligible(true, 1, false));
        assert!(!eligible(true, 2, true));
        assert!(!eligible(false, 0, false));
        assert!(!eligible(false, 1, true));
    }

    #[test]
    fn writer_requires_a_pinned_profile_for_this_platform() {
        let (platform, asset, _) = compiled_judge::runtime_platform().unwrap();
        let version = "0.1.0-alpha.4.pr.195";
        let digest = "a".repeat(64);
        let text = format!(
            r#"[vars]
{BINDING} = "{digest}"
[tools."{TOOL}"]
version = "{version}"
strip_components = 0
bin_path = "."
[tools."{TOOL}".platforms.{platform}]
url = "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/deposit-v{version}/trureturing-lean-deposit-{asset}.tar.gz"
checksum = "sha256:{digest}"
"#
        );
        assert_eq!(binding(&toml::Table::new()).unwrap(), None);
        assert_eq!(
            binding(&text.parse().unwrap()).unwrap(),
            Some((version, Binding::Source(digest.as_str())))
        );
        let key = format!("{NATIVE}_{}", platform.replace('-', "_"));
        let native = text.replace(BINDING, &key);
        assert_eq!(
            binding(&native.parse().unwrap()).unwrap(),
            Some((version, Binding::Executable(digest.as_str())))
        );
        for invalid in [
            native.replace(&key, &format!("{NATIVE}_other")),
            native.replace("[vars]", &format!("[vars]\n{BINDING} = \"{digest}\"")),
            native.replace(&key, NATIVE),
            native.replacen(&digest, "invalid", 1),
            text.replace(version, "latest"),
            text.replace("strip_components = 0", "strip_components = 1"),
            text.replace("releases/download/", "releases/other/"),
            text.replace("sha256:", "sha512:"),
            text.replacen(&digest, "invalid", 1),
        ] {
            assert!(binding(&invalid.parse().unwrap()).is_err());
        }
    }

    #[test]
    fn writer_requires_native_bytes_with_executable_mode_and_no_links() {
        let install = tempfile::tempdir().unwrap();
        let root = install.path();
        let path = root.join(PROGRAM);
        let digest = crate::sha256_hex(b"native");
        let check = || verify_writer(root, Binding::Executable(&digest));
        assert!(check().is_err());
        fs::write(&path, b"native").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(check().is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        check().unwrap();
        fs::write(&path, b"other").unwrap();
        assert!(check().is_err());
        fs::write(&path, b"native").unwrap();
        let target = root.join("target");
        fs::rename(&path, &target).unwrap();
        symlink(target, path).unwrap();
        assert!(check().is_err());
    }

    #[test]
    fn writer_requires_the_published_regular_source_bytes_mode_and_declaration() {
        let install = tempfile::tempdir().unwrap();
        let path = install.path().join(MEMBER);
        let source = b"namespace StrataLint.Cli; public class DagLedgerAlignWriter {}";
        let digest = crate::sha256_hex(source);
        assert_eq!(
            verify_writer(install.path(), Binding::Source(&digest)).unwrap_err(),
            format!("missing package member {MEMBER}")
        );
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        verify_writer(install.path(), Binding::Source(&digest)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            verify_writer(install.path(), Binding::Source(&digest))
                .unwrap_err()
                .contains("published mode")
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let wrong = b"class OtherWriter {}";
        fs::write(&path, wrong).unwrap();
        assert!(
            verify_writer(install.path(), Binding::Source(&digest))
                .unwrap_err()
                .contains("SHA-256 differs")
        );
        assert!(
            verify_writer(install.path(), Binding::Source(&crate::sha256_hex(wrong)))
                .unwrap_err()
                .contains("does not declare DagLedgerAlignWriter")
        );
        let outside = install.path().join("outside.cs");
        fs::write(&outside, source).unwrap();
        fs::remove_file(&path).unwrap();
        symlink(outside, path).unwrap();
        assert!(verify_writer(install.path(), Binding::Source(&digest)).is_err());
    }

    #[test]
    fn aggregate_worktree_and_both_git_deletions_take_precedence() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "--quiet"]);
        assert!(source_selected(root, &[]).unwrap());
        let aggregate = root.join(release::PIN);
        fs::create_dir_all(aggregate.parent().unwrap()).unwrap();
        fs::write(&aggregate, b"pin").unwrap();
        assert!(!source_selected(root, &[]).unwrap());
        fs::remove_file(aggregate).unwrap();
        let path = root.join(SOURCE);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"class Local {}").unwrap();
        assert!(!source_selected(root, &[]).unwrap());
        git(&["add", SOURCE]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "source",
        ]);
        fs::remove_file(&path).unwrap();
        let row: facts::WorktreeRow = serde_json::from_value(serde_json::json!({
            "path": SOURCE, "index_mode": "100644", "kind":"absent", "effective_mode":null, "link_target":null
        })).unwrap();
        assert!(!source_selected(root, &[row]).unwrap());
        git(&["add", "-u"]);
        assert!(!source_selected(root, &[]).unwrap());
    }
}
