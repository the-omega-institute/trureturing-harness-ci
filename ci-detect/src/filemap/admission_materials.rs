//! Resolve registered source-check materials from the host-selected Admission package.
use super::{Registry, Result, admission, admission_readers, facts, release};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    os::fd::OwnedFd,
    path::Path,
};

const REGISTRATION: &str = "Meta/ci-checks.json";
const CLI_LOCK: &str = "tools/StrataLint.Cli/packages.lock.json";
const TOWER: &str = "tools/TOWER.yaml";
const MATERIALS: &[(&str, &str)] = &[
    (CLI_LOCK, "TRURETURING_FILEMAP_ADMISSION_CLI_LOCK_SHA256"),
    (TOWER, "TRURETURING_FILEMAP_ADMISSION_TOWER_SHA256"),
];

#[derive(Deserialize)]
struct Check {
    materials: Vec<String>,
}

#[derive(Deserialize)]
struct Registration {
    published_materials: BTreeMap<String, String>,
    checks: Vec<Check>,
}

fn material_bytes(
    directory: &OwnedFd,
    registration: &Registration,
    path: &str,
    expected: &str,
) -> Result<Vec<u8>> {
    if !crate::policy::tools_release_digest(expected.as_bytes())
        || registration
            .published_materials
            .get(path)
            .map(String::as_str)
            != Some(expected)
        || !registration
            .checks
            .iter()
            .any(|check| check.materials.iter().any(|material| material == path))
    {
        return Err(format!(
            "{REGISTRATION}: {path} must be a registered check material with its selected SHA-256"
        ));
    }
    release::verified_package_member(
        directory,
        &format!("managed/CheckMaterials/{path}"),
        Some(0o644),
        expected,
    )
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    release_paths: &HashSet<&str>,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    let mut enabled = Vec::new();
    for &(path, variable) in MATERIALS {
        if release_paths.contains(path) {
            continue;
        }
        if let Some(value) = std::env::var_os(variable) {
            let digest = value
                .into_string()
                .map_err(|_| format!("{variable}: expected a SHA-256 digest"))?;
            if registry.registered_judge_program(path) {
                enabled.push((path, digest));
            }
        }
    }
    if enabled.is_empty()
        || !registry.tracked_judge_program(
            admission::PROFILE,
            rows.iter().find(|row| row.path == admission::PROFILE),
        )
    {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(root, rows)?;
    let mut needed = Vec::new();
    for (path, digest) in enabled {
        if !facts::host_owns(root, path, &claimed)? {
            needed.push((path, digest));
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let host = release::open_root(root)?;
    let declaration = release::read_plain_source(&host, REGISTRATION)?;
    let registration: Registration =
        serde_json::from_slice(&declaration).map_err(|error| format!("{REGISTRATION}: {error}"))?;
    let profile = release::read_plain_source(&host, admission::PROFILE)?;
    let profile: toml::Table = std::str::from_utf8(&profile)
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|e| format!("{}: {e}", admission::PROFILE))?;
    let directory = admission_readers::selected_package(root, admission::PROFILE, &profile)?;
    let mut published = Vec::new();
    for (path, digest) in needed {
        published.push((
            path.to_owned(),
            material_bytes(&directory, &registration, path, &digest)?,
        ));
    }
    facts::supply_published(root, rows, published)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn both_materials_require_their_own_registration_and_published_bytes() {
        for &(path, _) in MATERIALS {
            verify_material(path);
        }
    }

    fn verify_material(path: &str) {
        let private = tempfile::tempdir().unwrap();
        let file = private.path().join("managed/CheckMaterials").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"lock").unwrap();
        let hash = crate::sha256_hex(b"lock");
        let declaration = serde_json::json!({"published_materials":{(path):hash},"checks":[{"materials":[path]}]});
        let package = release::open_root(private.path()).unwrap();
        let verify = |decl: &serde_json::Value| {
            material_bytes(
                &package,
                &serde_json::from_value(decl.clone()).unwrap(),
                path,
                &hash,
            )
        };
        assert_eq!(verify(&declaration).unwrap(), b"lock");
        let mut changed = declaration.clone();
        changed["checks"][0]["materials"] = serde_json::json!([]);
        assert!(verify(&changed).is_err());
        changed = declaration.clone();
        changed["published_materials"][path] = serde_json::json!(crate::sha256_hex(b"other"));
        assert!(verify(&changed).is_err());
        fs::write(&file, b"other").unwrap();
        assert!(verify(&declaration).is_err());
        fs::remove_file(&file).unwrap();
        assert!(verify(&declaration).is_err());
        fs::write(private.path().join("actual"), b"lock").unwrap();
        symlink(private.path().join("actual"), &file).unwrap();
        assert!(verify(&declaration).is_err());
    }
}
