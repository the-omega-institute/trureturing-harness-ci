//! Authenticate the Truth compiler inputs carried by the report workspace.
use super::{Registry, Result, facts, lean_report, release};
use rustix::fs::{Dir, FileType, Mode, OFlags, openat};
use serde::Deserialize;
use std::{collections::BTreeMap, os::fd::OwnedFd, path::Path};

const DIRECTORY: &str = "tools/Trureturing.Truth";
const BUILD: &str = "Meta/ReportProducers/truth-build-inputs.json";
const COMPILED: &str = "Meta/ReportProducers/truth-compiled-sources.json";
const ENABLED: &str = "TRURETURING_FILEMAP_TRUTH_RUNTIME_INPUTS";

#[derive(Deserialize)]
struct BuildInputs {
    schema: String,
    project_sha256: String,
    lock_sha256: String,
}

#[derive(Deserialize)]
struct CompiledSources {
    schema: String,
    sources_sha256: String,
}

fn documents(
    package: &OwnedFd,
    directory: &str,
    sources: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let folder = release::open_directory(package, directory, directory)?
        .ok_or_else(|| format!("missing Truth source directory {directory}"))?;
    let readable = openat(
        &folder,
        ".",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| format!("{directory}: {e}"))?;
    let entries = Dir::new(readable).map_err(|e| format!("{directory}: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{directory}: {e}"))?;
        let name = entry
            .file_name()
            .to_str()
            .map_err(|e| format!("{directory}: {e}"))?;
        if matches!(name, "." | ".." | "bin" | "obj") {
            continue;
        }
        let path = format!("{directory}/{name}");
        if !facts::repo_path(&path) {
            return Err(format!("invalid Truth input path: {path}"));
        }
        match entry.file_type() {
            FileType::Directory => documents(package, &path, sources)?,
            FileType::RegularFile if name.ends_with(".cs") => {
                let bytes = release::read_package_file(package, &path, Some(0o644))?
                    .ok_or_else(|| format!("missing Truth source {path}"))?;
                if sources.insert(path.clone(), bytes).is_some() {
                    return Err(format!("duplicate Truth source {path}"));
                }
            }
            FileType::RegularFile => (),
            _ => return Err(format!("unexpected file type for Truth input {path}")),
        }
    }
    Ok(())
}

fn members(
    package: &OwnedFd,
    compiled: &CompiledSources,
    build: &BuildInputs,
) -> Result<Vec<(String, Vec<u8>)>> {
    if compiled.schema != "truth-compiled-sources-v1" || build.schema != "truth-build-inputs-v1" {
        return Err("unsupported Truth input manifest".into());
    }
    let mut sources = BTreeMap::new();
    documents(package, DIRECTORY, &mut sources)?;
    let mut records = Vec::new();
    for (path, bytes) in &sources {
        records.extend_from_slice(path.as_bytes());
        records.push(0);
        records.extend_from_slice(crate::sha256_hex(bytes).as_bytes());
        records.push(b'\n');
    }
    if sources.is_empty() || crate::sha256_hex(&records) != compiled.sources_sha256 {
        return Err(format!(
            "report workspace Truth sources differ from {COMPILED}"
        ));
    }
    for (name, expected) in [
        ("Trureturing.Truth.csproj", &build.project_sha256),
        ("packages.lock.json", &build.lock_sha256),
    ] {
        let path = format!("{DIRECTORY}/{name}");
        let bytes = release::read_package_file(package, &path, Some(0o644))?
            .ok_or_else(|| format!("missing Truth build input {path}"))?;
        if crate::sha256_hex(&bytes) != *expected {
            return Err(format!("{path} differs from {BUILD}"));
        }
        sources.insert(path, bytes);
    }
    Ok(sources.into_iter().collect())
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    match std::env::var_os(ENABLED) {
        None => return Ok(()),
        Some(value) if value == "1" => (),
        Some(_) => return Err(format!("{ENABLED} must be 1 when set")),
    }
    let profile = lean_report::WORKSPACE_PROFILE;
    if !registry.tracked_judge_program(profile, rows.iter().find(|row| row.path == profile)) {
        return Ok(());
    }
    let physical = std::path::absolute(root).map_err(|e| e.to_string())?;
    let host = release::open_root(&physical)?;
    let compiled = serde_json::from_slice(&release::read_plain_source(&host, COMPILED)?)
        .map_err(|e| format!("{COMPILED}: {e}"))?;
    let build = serde_json::from_slice(&release::read_plain_source(&host, BUILD)?)
        .map_err(|e| format!("{BUILD}: {e}"))?;
    let pins = lean_report::workspace_profile(&physical)?;
    let executable = lean_report::workspace_validator(&physical, &pins)?
        .ok_or("Truth inputs require the registered report workspace executable")?;
    let package = release::open_root(executable.parent().unwrap())?;
    facts::supply_published(root, rows, members(&package, &compiled, &build)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn truth_workspace_inputs_match_the_compiler_and_build_declarations() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join(DIRECTORY);
        fs::create_dir_all(root.join("Release")).unwrap();
        let files = [
            ("Release/Input.cs", b"compiled".as_slice()),
            ("Trureturing.Truth.csproj", b"project"),
            ("packages.lock.json", b"lock"),
        ];
        for (name, bytes) in files {
            fs::write(root.join(name), bytes).unwrap();
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o644)).unwrap();
        }
        let package = release::open_root(workspace.path()).unwrap();
        let compiled = CompiledSources {
            schema: "truth-compiled-sources-v1".into(),
            sources_sha256: crate::sha256_hex(
                format!(
                    "{DIRECTORY}/Release/Input.cs\0{}\n",
                    crate::sha256_hex(b"compiled")
                )
                .as_bytes(),
            ),
        };
        let build = BuildInputs {
            schema: "truth-build-inputs-v1".into(),
            project_sha256: crate::sha256_hex(b"project"),
            lock_sha256: crate::sha256_hex(b"lock"),
        };
        let expected = members(&package, &compiled, &build).unwrap();
        assert_eq!(expected.len(), 3);
        for (name, bytes) in files {
            let path = root.join(name);
            fs::write(&path, b"changed").unwrap();
            assert!(members(&package, &compiled, &build).is_err());
            fs::remove_file(&path).unwrap();
            assert!(members(&package, &compiled, &build).is_err());
            fs::write(&path, bytes).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(members(&package, &compiled, &build).unwrap(), expected);
        }
        let extra = root.join("Extra.cs");
        fs::write(&extra, b"unregistered").unwrap();
        assert!(members(&package, &compiled, &build).is_err());
        fs::remove_file(&extra).unwrap();
        symlink(root.join("Release"), root.join("Alias")).unwrap();
        assert!(members(&package, &compiled, &build).is_err());
    }
}
