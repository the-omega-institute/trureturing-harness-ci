use crate::policy::use_published_project;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectInventoryRequest {
    binding: String,
    observed: HashSet<String>,
    other_tracked: HashSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    schema: String,
    manifest_sha256: String,
}

fn sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch))
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl ProjectInventoryRequest {
    pub fn resolve(
        &self,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> Result<BTreeMap<String, String>, String> {
        let binding: Binding = serde_json::from_str(&self.binding)
            .map_err(|err| format!("invalid engineering project inventory binding: {err}"))?;
        if binding.schema != "engineering-project-inventory-v1"
            || !sha256_hex(&binding.manifest_sha256)
        {
            return Err("invalid engineering project inventory identity".into());
        }
        self.resolve_digest(&binding.manifest_sha256, paths)
    }

    pub(crate) fn resolve_historical(
        digest: &str,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> Result<BTreeMap<String, String>, String> {
        Self {
            binding: String::new(),
            observed: HashSet::new(),
            other_tracked: HashSet::new(),
        }
        .resolve_digest(digest, paths)
    }

    fn resolve_digest(
        &self,
        digest: &str,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> Result<BTreeMap<String, String>, String> {
        for path in paths {
            let data =
                fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            if hash(&data) == digest {
                return self.read_projects(std::str::from_utf8(&data).map_err(|e| e.to_string())?);
            }
        }
        Err(format!(
            "missing engineering project inventory for {digest}"
        ))
    }

    fn read_projects(&self, text: &str) -> Result<BTreeMap<String, String>, String> {
        let rows = text
            .strip_suffix('\n')
            .ok_or("unterminated engineering project inventory")?;
        let mut result = BTreeMap::new();
        let mut previous = "";
        for row in rows.split('\n') {
            let fields: Vec<_> = row.split('\t').collect();
            let [mode, hash, path] = fields.as_slice() else {
                return Err("invalid engineering project inventory row".into());
            };
            if !matches!(*mode, "100644" | "100755")
                || !sha256_hex(hash)
                || !path.starts_with("tools/")
                || !path.ends_with(".csproj")
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
                || path.contains(['\\', ':'])
                || path.chars().any(char::is_control)
                || *path <= previous
            {
                return Err(format!(
                    "invalid or unordered engineering project identity: {path}"
                ));
            }
            previous = path;
            if use_published_project(
                self.observed.contains(*path),
                self.other_tracked.contains(*path),
            ) {
                result.insert((*path).to_owned(), (*hash).to_owned());
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn each_snapshot_requires_its_registered_digest_and_preserves_tracked_endpoints() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("projects");
        let digest = "a".repeat(64);
        let text = ["A", "B", "C"]
            .map(|name| format!("100644\t{digest}\ttools/{name}.csproj\n"))
            .concat();
        fs::write(&path, &text).unwrap();
        let request = ProjectInventoryRequest {
            binding: serde_json::json!({"schema":"engineering-project-inventory-v1",
                "manifest_sha256":hash(text.as_bytes())})
            .to_string(),
            observed: HashSet::from(["tools/A.csproj".to_owned()]),
            other_tracked: HashSet::from(["tools/B.csproj".to_owned()]),
        };
        assert_eq!(
            request.resolve([path.clone()]).unwrap(),
            BTreeMap::from([("tools/C.csproj".into(), digest)])
        );
        assert!(request.read_projects(&text.repeat(2)).is_err());
        assert!(
            request
                .read_projects(&text.replace("tools/A", "tools/../A"))
                .is_err()
        );
        fs::write(&path, text.replace("tools/C", "tools/D")).unwrap();
        assert!(request.resolve([path]).is_err());
    }
}
