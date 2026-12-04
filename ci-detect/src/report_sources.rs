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

#[cfg(test)]
mod tests {
    use super::*;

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
