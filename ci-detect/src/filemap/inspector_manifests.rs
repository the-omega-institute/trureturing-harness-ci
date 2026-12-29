//! Use the six-input digest checked by current admission to resolve the Reg inspector pair.
use super::{Registry, Result, compiled_judge, facts, lean_report, release};
use crate::{policy, sha256_hex};
use std::{ffi::OsStr, fmt::Write, os::fd::OwnedFd, path::Path};

const PROFILE: &str = "Meta/inspector-manifests/mise.toml";
const BINDING: &str = "TRURETURING_FILEMAP_REG_INSPECTOR_INPUTS_SHA256";
const TOOL: &str = "http:trureturing-compiled-judge-runtime";
const REG_INPUTS: [&str; 2] = [
    "tools/lean-inspector-reg/lake-manifest.json",
    "tools/lean-inspector-reg/lakefile.toml",
];

// ReleasedInspectorManifests hashes all six paths in ordinal order, including
// the two other inspector workspaces. Only the Reg pair is supplied here.
const INPUTS: [&str; 6] = [
    "tools/lean-inspector-interface/lake-manifest.json",
    "tools/lean-inspector-interface/lakefile.toml",
    REG_INPUTS[0],
    REG_INPUTS[1],
    "tools/lean-inspector/lake-manifest.json",
    "tools/lean-inspector/lakefile.lean",
];

fn reg_inputs(package: &OwnedFd, expected: &str) -> Result<Vec<(String, Vec<u8>)>> {
    let mut records = String::new();
    let mut pair = Vec::new();
    for path in INPUTS {
        let bytes = release::read_package_file(package, path, Some(0o644))?
            .ok_or_else(|| format!("missing released inspector input: {path}"))?;
        writeln!(records, "{path}\0{}", sha256_hex(&bytes)).unwrap();
        if REG_INPUTS.contains(&path) {
            pair.push((path.to_owned(), bytes));
        }
    }
    if sha256_hex(records.as_bytes()) != expected {
        return Err("released inspector inputs differ from the admission profile".into());
    }
    Ok(pair)
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    let Some(binding) = std::env::var_os(BINDING) else {
        return Ok(());
    };
    let expected = binding
        .to_str()
        .filter(|value| policy::tools_release_digest(value.as_bytes()))
        .ok_or_else(|| format!("{BINDING}: expected a SHA-256 digest"))?;
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE))
        || !REG_INPUTS
            .iter()
            .all(|path| registry.registered_judge_program(path))
    {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(root, rows)?;
    for name in REG_INPUTS {
        if facts::claimed_path(name, &claimed) {
            return Ok(());
        }
    }
    let host = std::path::absolute(root).map_err(|error| error.to_string())?;
    let directory = release::open_root(&host)?;
    let bytes = release::read_package_file(&directory, PROFILE, None)?
        .ok_or_else(|| format!("missing {PROFILE}"))?;
    let profile: toml::Table = std::str::from_utf8(&bytes)
        .map_err(|error| error.to_string())?
        .parse()
        .map_err(|error| format!("{PROFILE}: {error}"))?;
    let admission_digest = profile
        .get("vars")
        .and_then(|vars| vars.get("inspector_inputs_sha256"))
        .and_then(toml::Value::as_str)
        .and_then(|value| value.strip_prefix("sha256:"));
    if admission_digest != Some(expected) {
        return Err(format!("{BINDING} differs from {PROFILE}"));
    }
    let pin = profile
        .get("tools")
        .and_then(|tools| tools.get(TOOL))
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("{PROFILE}: missing {TOOL}"))?;
    let (platform, asset, _) = compiled_judge::runtime_platform()?;
    compiled_judge::verify_runtime_pin(pin, platform, asset)?;
    let version = pin["version"].as_str().unwrap();
    let command = lean_report::scoped_executable(
        &host,
        PROFILE,
        &format!("{TOOL}@{version}"),
        "trureturing-compiled-judge-runtime",
    )?;
    let installation = command.parent().unwrap();
    if installation.file_name() != Some(OsStr::new(version)) {
        return Err(format!(
            "{PROFILE}: expected installed runtime version {version}"
        ));
    }
    let package = release::open_root(installation)?;
    super::workspace_package::supply_plain_snapshot(root, rows, reg_inputs(&package, expected)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn reg_pair_depends_on_the_entire_registered_workspace_digest() {
        let dir = tempfile::tempdir().unwrap();
        let mut records = Vec::new();
        for name in INPUTS {
            let file = dir.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, name).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
            records.push(format!("{name}\0{}\n", sha256_hex(name.as_bytes())));
        }
        records.sort();
        let expected = sha256_hex(records.concat().as_bytes());
        let package = release::open_root(dir.path()).unwrap();
        let selected = reg_inputs(&package, &expected).unwrap();
        assert_eq!(
            selected,
            REG_INPUTS.map(|name| (name.to_owned(), name.as_bytes().to_vec()))
        );
        let manifest = dir.path().join(REG_INPUTS[0]);
        fs::set_permissions(&manifest, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(reg_inputs(&package, &expected).is_err());
        fs::set_permissions(&manifest, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(dir.path().join(INPUTS[0]), "different interface").unwrap();
        assert!(reg_inputs(&package, &expected).is_err());
        fs::remove_file(manifest).unwrap();
        assert!(reg_inputs(&package, &expected).is_err());
    }
}
