//! Resolve the registered build project from the Scribe that runs the host's Lean planner.
use super::{Registry, Result, facts, release};
use serde::Deserialize;
use std::{os::fd::OwnedFd, path::Path};

const MANIFEST: &str = "Meta/ReportProducers/scribe-published-inputs.json";
const PROJECT: &str = "tools/StrataLint.Scribe/StrataLint.Scribe.csproj";
const PROFILE: &str = "Meta/local-gate/mise.toml";
const TOOL: &str = "http:trureturing-scribe-lean-inputs";
const ENABLED: &str = "TRURETURING_FILEMAP_SCRIBE_PLANNER_PROJECT";

#[derive(Deserialize)]
struct Manifest {
    schema: String,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
struct Source {
    path: String,
    sha256: String,
}

fn project_digest(bytes: &[u8]) -> Result<String> {
    let binding: Manifest =
        serde_json::from_slice(bytes).map_err(|e| format!("{MANIFEST}: {e}"))?;
    if binding.schema != "scribe-published-inputs-v1" {
        return Err(format!("{MANIFEST}: unsupported Scribe input schema"));
    }
    let mut entries = binding
        .sources
        .into_iter()
        .filter(|source| source.path == PROJECT);
    let entry = entries
        .next()
        .ok_or_else(|| format!("{MANIFEST}: missing {PROJECT}"))?;
    if entries.next().is_some() || !crate::policy::tools_release_digest(entry.sha256.as_bytes()) {
        return Err(format!("{MANIFEST}: expected one SHA-256 for {PROJECT}"));
    }
    Ok(entry.sha256)
}

fn project_bytes(package: &OwnedFd, digest: &str) -> Result<Vec<u8>> {
    let bytes = release::read_plain_source(package, PROJECT)?;
    if !crate::policy::same_bytes(crate::sha256_hex(&bytes).as_bytes(), digest.as_bytes()) {
        return Err(format!(
            "{PROJECT}: installed planner differs from {MANIFEST}"
        ));
    }
    Ok(bytes)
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
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE)) {
        return Ok(());
    }
    let host = release::open_root(root)?;
    let digest = project_digest(&release::read_plain_source(&host, MANIFEST)?)?;
    let bytes = facts::with_scribe_installation(
        &[
            "-C",
            "Meta/local-gate",
            "exec",
            TOOL,
            "--",
            "mise",
            "where",
            TOOL,
        ],
        |package| project_bytes(&release::open_root(package)?, &digest),
    )?;
    facts::supply_published(root, rows, vec![(PROJECT.to_owned(), bytes)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn planner_project_matches_the_host_declaration() {
        let root = tempfile::tempdir().unwrap();
        let package = release::open_root(root.path()).unwrap();
        let path = root.path().join(PROJECT);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = b"<Project Sdk=\"Microsoft.NET.Sdk\" />";
        let digest = crate::sha256_hex(bytes);
        let source = json!({"path":PROJECT,"sha256":digest});
        let mut manifest = json!({"schema":"scribe-published-inputs-v1", "sources":[source],
                                  "compiled_project_sources_sha256": "separate compiled input binding"});
        assert_eq!(
            project_digest(&serde_json::to_vec(&manifest).unwrap()).unwrap(),
            digest
        );
        assert!(project_bytes(&package, &digest).is_err());
        fs::write(&path, bytes).unwrap();
        assert_eq!(project_bytes(&package, &digest).unwrap(), bytes);
        fs::write(&path, b"earlier FILEMAP renderer project").unwrap();
        assert!(project_bytes(&package, &digest).is_err());
        fs::write(&path, bytes).unwrap();
        assert_eq!(project_bytes(&package, &digest).unwrap(), bytes);
        for sources in [
            json!([]),
            json!([source, source]),
            json!([{"path": PROJECT, "sha256":"bad"}]),
        ] {
            manifest["sources"] = sources;
            assert!(project_digest(&serde_json::to_vec(&manifest).unwrap()).is_err());
        }
    }
}
