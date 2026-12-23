//! SL-015 finding edges. The catalog runs the path pre-pass before this body.
use super::{CheckedScope, Result};
use crate::{
    gid::{evidence_key, semantic_path},
    policy::canonical_headers::{collision, machine_field},
    source_entry::{
        process::strict,
        rules::valid_path,
        scoped::{Finding, utility},
    },
};
use indexmap::IndexMap;

fn collisions<K>(groups: IndexMap<K, Vec<&str>>, label: impl Fn(K) -> String) -> Vec<Finding> {
    let mut rows = Vec::new();
    // IndexMap retains the first occurrence of each key. Paths within each
    // group already have ordinal order from the traversal.
    for (key, paths) in groups {
        if collision(paths.len()) {
            let message = label(key) + &paths.join(", ");
            rows.extend(
                paths
                    .into_iter()
                    .map(|path| Finding::new(path, &message, None)),
            );
        }
    }
    rows
}

impl CheckedScope {
    // Keep the issued delegate order. An error discards all earlier rows.
    pub(in super::super) fn machine_fields(
        &self,
        managed: &std::path::Path,
    ) -> Result<Vec<Finding>> {
        let mut rows = self.declaration_manifests(managed)?;
        rows.extend(self.duplicate_gids()?);
        rows.extend(self.evidence_selectors()?);
        rows.extend(self.formula_findings(managed)?);
        rows.extend(self.gid_character_set()?);
        rows.extend(self.header_anchors()?);
        Ok(rows)
    }

    fn content_paths(&self) -> Vec<&str> {
        let mut paths: Vec<_> = self
            .inputs
            .current
            .files
            .keys()
            .map(String::as_str)
            .collect();
        paths.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        paths
    }

    fn visit_headers<'a>(&'a self, mut visit: impl FnMut(&'a str, &'a str, &'a str)) -> Result<()> {
        for path in self.content_paths() {
            if semantic_path::historical(path) != 0 || !valid_path(path, &self.policy)? {
                continue;
            }
            // TryHeader(string) forces Text, including bytes after the digest.
            let text = strict(self.inputs.current.files[path].bytes())?;
            if let Some((gid, anchors)) = utility::content_fields(text) {
                visit(path, gid, anchors);
            }
        }
        Ok(())
    }

    pub fn duplicate_gids(&self) -> Result<Vec<Finding>> {
        let mut groups = IndexMap::<_, Vec<_>>::new();
        self.visit_headers(|path, gid, _| {
            if machine_field(gid.as_bytes()) {
                groups.entry(gid).or_default().push(path);
            }
        })?;
        Ok(collisions(groups, |gid| format!("duplicate GID {gid} at ")))
    }

    pub fn evidence_selectors(&self) -> Result<Vec<Finding>> {
        let mut groups = IndexMap::<_, Vec<_>>::new();
        for path in self.content_paths() {
            if valid_path(path, &self.policy)?
                && let Some(key) = evidence_key(path)
            {
                groups.entry(key).or_default().push(path);
            }
        }
        Ok(collisions(groups, |_| {
            "evidence selector has multiple artifact kinds: ".into()
        }))
    }

    pub fn gid_character_set(&self) -> Result<Vec<Finding>> {
        let mut rows = Vec::new();
        self.visit_headers(|path, gid, _| {
            if !machine_field(gid.as_bytes()) {
                rows.push(Finding::new(
                    path,
                    "GID violates the machine-field character set",
                    None,
                ));
            }
        })?;
        Ok(rows)
    }

    pub fn header_anchors(&self) -> Result<Vec<Finding>> {
        let mut rows = Vec::new();
        self.visit_headers(|path, _, anchors| {
            for anchor in anchors.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if !utility::canonical_anchor(anchor) {
                    rows.push(Finding::new(
                        path,
                        &format!("anchor '{anchor}' is not a canonical external anchor"),
                        None,
                    ));
                }
            }
        })?;
        Ok(rows)
    }
}
