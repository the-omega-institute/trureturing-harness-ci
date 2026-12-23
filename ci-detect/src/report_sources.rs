use crate::policy::rule_build_input_available;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    files: BTreeMap<String, String>,
    manifest_sha256: String,
    readable: HashSet<String>,
    observed: HashSet<String>,
    changed: HashSet<String>,
}

impl Request {
    pub fn read(&self, executable: &OsStr) -> crate::Result<BTreeMap<String, String>> {
        let mut child = Command::new(executable)
            .args([
                "content-check",
                "--dependency-sources",
                "--snapshot-from",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let request = serde_json::to_vec(&serde_json::json!({ "files": self.files }))?;
        let sent = child.stdin.take().unwrap().write_all(&request);
        let result = child.wait_with_output()?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr)
                .trim_end()
                .to_owned()
                .into());
        }
        sent?;
        self.supplement(serde_json::from_slice(&result.stdout)?)
    }

    fn supplement(
        &self,
        mut sources: BTreeMap<String, String>,
    ) -> crate::Result<BTreeMap<String, String>> {
        let mut names: Vec<_> = sources.keys().collect();
        names.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
        let mut digest = Sha256::new();
        for path in names {
            if !path.ends_with(".lean")
                || !path.starts_with("tools/lean-inspector/")
                    && !path.starts_with("tools/lean-inspector-interface/")
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
                || path.contains(['\\', ':'])
                || path.chars().any(char::is_control)
            {
                return Err(format!("invalid installed Inspector source: {path}").into());
            }
            digest.update(path.as_bytes());
            digest.update(b"\n");
            let reserved = self.observed.contains(path) || self.changed.contains(path);
            if !rule_build_input_available(self.readable.contains(path), reserved, true) {
                return Err(format!(
                    "missing or unreadable tracked or changed Inspector source: {path}"
                )
                .into());
            }
        }
        let actual = digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if sources.is_empty() || actual != self.manifest_sha256 {
            return Err(
                "installed report source paths differ from the registered inventory".into(),
            );
        }
        sources.retain(|path, _| !self.readable.contains(path));
        Ok(sources)
    }
}

pub(crate) const REGISTRATIONS: [&str; 4] = [
    ".config/mise/conf.d/compiled-judge-runtime.toml",
    "Meta/ReportProducers/lean-managed-project.json",
    "Meta/ReportProducers/inspector-planning-sources.json",
    "lean-report-inputs.json",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetiredInspector {
    archive: String,
    registration: BTreeMap<String, Vec<u8>>,
    hashes: BTreeMap<String, String>,
}

impl RetiredInspector {
    fn overlay_matches(&self, root: &std::path::Path) -> crate::Result<bool> {
        use std::os::unix::fs::PermissionsExt;
        if root
            .join("Meta/tools-release.json")
            .symlink_metadata()
            .is_ok()
            || root
                .join("tools/.release-sha256")
                .symlink_metadata()
                .is_ok()
        {
            return Ok(false);
        }
        let tools = root.join("tools");
        match tools.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Ok(meta) if meta.is_dir() => (),
            Ok(_) => return Ok(false),
            Err(error) => return Err(error.into()),
        }
        let mut pending = vec![tools];
        while let Some(dir) = pending.pop() {
            for entry in dir.read_dir()? {
                let entry = entry?;
                let path = entry.path();
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !kind.is_file() {
                    return Ok(false);
                }
                let name = path
                    .strip_prefix(root)?
                    .to_str()
                    .ok_or("invalid Inspector path")?;
                if !(name.starts_with("tools/lean-inspector/")
                    || name.starts_with("tools/lean-inspector-interface/"))
                    || !name.ends_with(".lean")
                    || name.ends_with("/lakefile.lean")
                {
                    continue;
                }
                let Some(expected) = self.hashes.get(name) else {
                    return Ok(false);
                };
                if entry.metadata()?.permissions().mode() & 0o111 != 0
                    || &sha256_hex(&std::fs::read(&path)?) != expected
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    pub fn unchanged(
        &self,
        root: &std::path::Path,
        selector: &std::path::Path,
    ) -> crate::Result<bool> {
        let projected = tempfile::tempdir()?;
        let mut registration = Sha256::new();
        // Reconstruct the Git registration subset from the snapshot. The live
        // report workspace may already have activated the same ignored modules.
        for name in REGISTRATIONS {
            let Some(bytes) = self.registration.get(name) else {
                return Ok(false);
            };
            let file = projected.path().join(name);
            std::fs::create_dir_all(file.parent().unwrap())?;
            std::fs::write(file, bytes)?;
            registration.update(name.as_bytes());
            registration.update(b"\0");
            registration.update(Sha256::digest(bytes));
        }
        let binding: serde_json::Value =
            serde_json::from_slice(&self.registration[REGISTRATIONS[2]])?;
        let mut inventory = Vec::new();
        let mut sources = Vec::new();
        for (path, sha) in &self.hashes {
            writeln!(inventory, "{path}")?;
            writeln!(sources, "{path}\x00100644\x00{sha}")?;
        }
        let complete = binding["manifest_sha256"] == sha256_hex(&inventory)
            && binding["files_sha256"] == sha256_hex(&sources);
        let receipt = registration
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let output = Command::new(selector)
            .current_dir(projected.path())
            .args([
                "unchanged",
                &self.archive,
                &receipt,
                if complete { "complete" } else { "partial" },
                &self.hashes.len().to_string(),
            ])
            .output()?;
        let matched =
            output.status.success() && output.stdout.is_empty() && output.stderr.is_empty();
        Ok(crate::policy::retired_inspector(
            self.registration.len() == REGISTRATIONS.len(),
            complete,
            self.overlay_matches(root)?,
            matched,
        ))
    }
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_sources_require_an_exact_workspace() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let path = "tools/lean-inspector/Example.lean";
        let req = RetiredInspector {
            archive: String::new(),
            registration: BTreeMap::new(),
            hashes: BTreeMap::from([(path.to_string(), sha256_hex(b"module"))]),
        };
        let clean = || req.overlay_matches(dir).unwrap();
        assert!(clean());
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"module").unwrap();
        assert!(clean());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!clean());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(&file, b"other").unwrap();
        assert!(!clean());
        std::fs::write(&file, b"module").unwrap();
        let extra = file.with_file_name("Extra.lean");
        std::fs::write(&extra, b"module").unwrap();
        assert!(!clean());
        std::fs::remove_file(&extra).unwrap();
        symlink(&file, &extra).unwrap();
        assert!(!clean());
    }

    #[test]
    fn supplies_missing_modules_but_preserves_real_changes_and_tracked_absences() {
        let a = "tools/lean-inspector/A.lean".to_owned();
        let b = "tools/lean-inspector/B.lean".to_owned();
        let sources = BTreeMap::from([
            (a.clone(), "YQ==".to_owned()),
            (b.clone(), "Yg==".to_owned()),
        ]);
        let identity = Sha256::digest(format!("{a}\n{b}\n").as_bytes());
        let mut req = Request {
            files: BTreeMap::new(),
            manifest_sha256: identity.iter().map(|byte| format!("{byte:02x}")).collect(),
            readable: HashSet::from([a.clone()]),
            observed: HashSet::from([a]),
            changed: HashSet::new(),
        };
        assert_eq!(
            req.supplement(sources.clone()).unwrap(),
            BTreeMap::from([(b.clone(), "Yg==".into())])
        );
        req.changed.insert(b.clone());
        assert!(req.supplement(sources.clone()).is_err());
        req.changed.clear();
        req.observed.insert(b);
        assert!(req.supplement(sources.clone()).is_err());
        req.observed.clear();
        req.manifest_sha256.clear();
        assert!(req.supplement(sources).is_err());
    }
}
