//! Resolve the fixtures actually copied by the two registered compilation proofs.
use super::{Registry, Result, admission_readers, facts, release};
use std::{os::fd::OwnedFd, path::Path};

const PROFILE: &str = "Meta/admission-compile-proof/mise.toml";
const DIGEST: &str = "TRURETURING_FILEMAP_COMPILE_PROOF_INPUTS_SHA256";
const INPUTS: &[&str] = &[
    "tools/tests/BannedApiCompileFailProof/BannedApiCompileFailProof.csproj",
    "tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs",
    "tools/tests/BannedApiCompileFailProof/packages.lock.json",
    "tools/tests/CompileFailProof/CompileFailProof.csproj",
    "tools/tests/CompileFailProof/MissingCapability.cs",
    "tools/tests/Directory.Build.props",
];

fn materials(directory: &OwnedFd, expected: &str) -> Result<Vec<(String, Vec<u8>)>> {
    if !crate::policy::tools_release_digest(expected.as_bytes()) {
        return Err(format!("{DIGEST}: expected a SHA-256 digest"));
    }
    let mut manifest = Vec::new();
    let mut files = Vec::new();
    for &path in INPUTS {
        let member = format!("compile-proof/{path}");
        let bytes = release::read_package_file(directory, &member, Some(0o644))?
            .ok_or_else(|| format!("missing compile-proof package member {member}"))?;
        manifest.extend_from_slice(path.as_bytes());
        manifest.extend_from_slice(b"\x00100644\x00");
        manifest.extend_from_slice(crate::sha256_hex(&bytes).as_bytes());
        manifest.push(0);
        files.push((path.to_owned(), bytes));
    }
    if crate::sha256_hex(&manifest) != expected {
        return Err("compilation proof inputs differ from their registered digest".into());
    }
    Ok(files)
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    let Some(digest) = std::env::var_os(DIGEST) else {
        return Ok(());
    };
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE)) {
        return Ok(());
    }
    let expected = digest
        .to_str()
        .ok_or_else(|| format!("{DIGEST}: expected a SHA-256 digest"))?;
    let host = release::open_root(root)?;
    let contents = release::read_plain_source(&host, PROFILE)?;
    let profile: toml::Table = std::str::from_utf8(&contents)
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|e| format!("{PROFILE}: {e}"))?;
    let directory = admission_readers::selected_package(root, PROFILE, &profile)?;
    facts::supply_published(root, rows, materials(&directory, expected)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn compile_proof_materials_require_all_six_published_files() {
        let install = tempfile::tempdir().unwrap();
        let mut manifest = Vec::new();
        let mut expected = Vec::new();
        for &name in INPUTS {
            let path = install.path().join("compile-proof").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
            write_manifest_row(&mut manifest, name);
            expected.push((name.to_owned(), name.as_bytes().to_vec()));
        }
        let hash = crate::sha256_hex(&manifest);
        let package = release::open_root(install.path()).unwrap();
        assert_eq!(materials(&package, &hash).unwrap(), expected);
        for &name in INPUTS {
            let file = install.path().join("compile-proof").join(name);
            fs::remove_file(&file).unwrap();
            assert!(materials(&package, &hash).is_err());
            fs::write(&file, "wrong").unwrap();
            assert!(materials(&package, &hash).is_err());
            fs::write(&file, name).unwrap();
        }
        let file = install.path().join("compile-proof").join(INPUTS[0]);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(materials(&package, &hash).is_err());
        fs::remove_file(&file).unwrap();
        symlink(install.path().join("compile-proof").join(INPUTS[1]), file).unwrap();
        assert!(materials(&package, &hash).is_err());
    }

    fn write_manifest_row(manifest: &mut Vec<u8>, name: &str) {
        manifest.extend_from_slice(
            format!(
                "{name}\x00100644\x00{}\x00",
                crate::sha256_hex(name.as_bytes())
            )
            .as_bytes(),
        );
    }
}
