//! Byte-only view of the existing repository policy. No Git or filesystem discovery.
use super::{DOMAINS, MAP, Policy, Result, Snapshot, VocabularySyntax, documents, load_with};
use crate::{
    gid,
    source_entry::{rules, snapshot::Entry},
};

pub struct RepositoryConfiguration {
    snapshot: Snapshot,
    policy: Policy,
}

fn entry(bytes: Vec<u8>) -> Entry {
    Entry {
        body: Some(bytes.into()),
        identity: None,
        mode: "100644",
    }
}

impl RepositoryConfiguration {
    /// Only sibling documents named by the validated include list are requested.
    pub fn parse(
        file_map: Vec<u8>,
        domains: Vec<u8>,
        mut include: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        let mut snapshot = Snapshot::default();
        snapshot.files.insert(MAP.into(), entry(file_map));
        for path in documents::required_fragments(&snapshot)? {
            let bytes = include(&path)?;
            snapshot.files.insert(path, entry(bytes));
        }
        snapshot.files.insert(DOMAINS.into(), entry(domains));
        snapshot.decode()?;
        let policy = load_with(&snapshot, VocabularySyntax::RepositoryConfiguration)?;
        Ok(Self { snapshot, policy })
    }

    pub fn canonical(&self) -> (&[u8], &[u8]) {
        (&self.policy.map.canonical, &self.policy.canonical_domains)
    }

    /// Always bind the policy to the original raw entries, including fragment bytes.
    pub fn snapshot_with(&self, policy: &Self) -> Result<Vec<u8>> {
        policy.policy.check_policy_bytes(&self.snapshot)?;
        policy.policy.snapshot_bytes(&self.snapshot)
    }

    pub fn path(gid: &str) -> Option<String> {
        gid::target_path(gid)
    }

    pub fn inverse(path: &str) -> Option<String> {
        gid::resolved_gid(path)
    }

    pub fn matches(&self, path: &str) -> usize {
        self.policy.map.index.matches(path).len()
    }

    pub fn path_rule(&self, path: &str) -> Result<Option<i32>> {
        Ok(rules::path_issues(path, &self.policy)?
            .first()
            .map(|issue| issue.rule))
    }

    /// Decode a complete in-memory inventory before evaluating cross-file rules.
    /// Return the rule number, repository path and message of each finding in order.
    pub fn path_findings(&self, files: &[(&str, &str)]) -> Result<Vec<(i32, String, String)>> {
        fn text(units: Option<Vec<u16>>) -> Result<String> {
            String::from_utf16(&units.ok_or("missing diagnostic field")?).map_err(|e| e.to_string())
        }

        let mut snapshot = Snapshot::default();
        for &(path, body) in files {
            let file = entry(body.as_bytes().to_vec());
            if snapshot.files.insert(path.to_owned(), file).is_some() {
                return Err(format!("duplicate snapshot path: {path}"));
            }
        }
        snapshot.decode()?;
        rules::path_findings(&snapshot, &self.policy)?
            .into_iter()
            .map(|d| Ok((d.rule, text(d.path.0)?, text(d.message.0)?)))
            .collect()
    }

    pub fn resolves(&self, path: &str) -> Result<bool> {
        rules::resolved(path, &self.policy)
    }
}
