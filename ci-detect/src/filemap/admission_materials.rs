//! Supply the CLI package lock used by the registered source prerequisite.
use super::{Registry, Result, admission, admission_readers, facts, release};
use serde::Deserialize;
use std::{collections::BTreeMap, os::fd::OwnedFd, path::Path};

const ENABLED_DIGEST: &str = "TRURETURING_FILEMAP_ADMISSION_CLI_LOCK_SHA256";
const PATH: &str = "tools/StrataLint.Cli/packages.lock.json";
const REGISTRATION: &str = "Meta/ci-checks.json";
const MEMBER: &str = "managed/CheckMaterials/tools/StrataLint.Cli/packages.lock.json";

#[derive(Deserialize)]
struct Check {
    materials: Vec<String>,
}

#[derive(Deserialize)]
struct Registration {
    published_materials: BTreeMap<String, String>,
    checks: Vec<Check>,
}

fn lock_bytes(directory: &OwnedFd, registration: &[u8], expected: &str) -> Result<Vec<u8>> {
    let registration: Registration =
        serde_json::from_slice(registration).map_err(|error| format!("{REGISTRATION}: {error}"))?;
    if !crate::policy::tools_release_digest(expected.as_bytes())
        || registration
            .published_materials
            .get(PATH)
            .map(String::as_str)
            != Some(expected)
        || !registration
            .checks
            .iter()
            .any(|check| check.materials.iter().any(|path| path == PATH))
    {
        return Err(format!(
            "{REGISTRATION}: {PATH} must be a registered check material with its selected SHA-256"
        ));
    }
    release::verified_package_member(directory, MEMBER, Some(0o644), expected)
}

pub(super) fn supply_cli_lock(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    let Some(expected) = std::env::var_os(ENABLED_DIGEST) else {
        return Ok(());
    };
    let expected = expected
        .to_str()
        .ok_or_else(|| format!("{ENABLED_DIGEST}: expected a SHA-256 digest"))?;
    if !registry.registered_judge_program(PATH)
        || !registry.tracked_judge_program(
            admission::PROFILE,
            rows.iter().find(|row| row.path == admission::PROFILE),
        )
        || facts::host_owns(root, PATH, &facts::indexed_tools_paths(root, rows)?)?
    {
        return Ok(());
    }
    let host = release::open_root(root)?;
    let declaration = release::read_plain_source(&host, REGISTRATION)?;
    let profile = release::read_plain_source(&host, admission::PROFILE)?;
    let profile: toml::Table = std::str::from_utf8(&profile)
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|e| format!("{}: {e}", admission::PROFILE))?;
    let directory = admission_readers::selected_package(root, &profile)?;
    let contents = lock_bytes(&directory, &declaration, expected)?;
    facts::supply_published(root, rows, vec![(PATH.to_owned(), contents)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn cli_lock_requires_the_published_check_material() {
        let private = tempfile::tempdir().unwrap();
        let file = private.path().join(MEMBER);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"lock").unwrap();
        let hash = crate::sha256_hex(b"lock");
        let declaration = serde_json::json!({"published_materials":{(PATH):hash},"checks":[{"materials":[PATH]}]});
        let package = release::open_root(private.path()).unwrap();
        let verify =
            |decl: &serde_json::Value| lock_bytes(&package, decl.to_string().as_bytes(), &hash);
        assert_eq!(verify(&declaration).unwrap(), b"lock");
        let mut changed = declaration.clone();
        changed["checks"][0]["materials"] = serde_json::json!([]);
        assert!(verify(&changed).is_err());
        changed = declaration.clone();
        changed["published_materials"][PATH] = serde_json::json!(crate::sha256_hex(b"other"));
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
