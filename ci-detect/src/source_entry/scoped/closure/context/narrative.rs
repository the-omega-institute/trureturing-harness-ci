//! SL-032 uses the raw change order even when an implementation change
//! caused other rules to revisit the entire snapshot.
use super::{DeltaRuleContext, Result};
use crate::{
    finding_order::blueprint_stems,
    policy::blueprint::Narrative,
    source_entry::{
        process,
        scoped::{Finding, seeds::stem_kind},
    },
};

impl DeltaRuleContext<'_> {
    pub(crate) fn narrative_findings(
        &self,
        mut scan: impl FnMut(&str) -> Result<Vec<Vec<u16>>>,
    ) -> Result<Vec<Finding>> {
        let changes = self.changes().raw();
        let rows = changes
            .iter()
            .map(|(path, &kind)| {
                let source = stem_kind(path) == 2;
                Narrative {
                    source,
                    current: source && self.current.files.contains_key(path),
                    kind: i32::from(kind),
                    group: None,
                }
            })
            .collect();
        let path_at = |i| {
            changes
                .get_index(i)
                .map(|(p, _)| p)
                .ok_or("invalid native Scribe narrative query")
        };
        let indices = blueprint_stems::narrative_plan(rows, |index, deleted| -> Result<_> {
            let snapshot = if deleted { self.baseline } else { self.current };
            Ok(snapshot
                .files
                .get(path_at(index)?)
                .map(|file| file.bytes().to_vec()))
        })?;

        let mut findings = Vec::new();
        for index in indices {
            let path = path_at(index)?;
            // The plan selects only sources present in this same snapshot.
            let source = process::strict(self.current.files[path].bytes())?;
            for message in scan(source)? {
                findings.push(Finding {
                    path: Some(path.encode_utf16().collect()),
                    message: Some(message),
                    effect: None,
                });
            }
        }
        Ok(findings)
    }
}
