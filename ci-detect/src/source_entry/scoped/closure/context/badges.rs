//! SL-006 evaluates the original current snapshot, including files outside
//! the reported Lean closure. Multiple matches produce one blocking finding.
use super::{CheckedScope, Result, Snapshot};
use crate::{gid::semantic_path, source_entry::scoped::Finding, status};

impl CheckedScope {
    pub(in super::super) fn status_badges(&self) -> Result<Vec<Finding>> {
        findings(&self.inputs.current)
    }
}

fn findings(current: &Snapshot) -> Result<Vec<Finding>> {
    let mut rows = Vec::new();
    for (path, file) in &current.files {
        if status::has_badge(path, || {
            if semantic_path::historical(path) >= 2 {
                Ok("")
            } else {
                crate::source_entry::process::strict(file.bytes())
            }
        })? {
            rows.push(Finding::new(
                path,
                "hand-written status badge is forbidden",
                None,
            ));
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_entry::snapshot::Entry;

    fn put(current: &mut Snapshot, path: &str, bytes: &[u8]) {
        current.files.insert(
            path.into(),
            Entry {
                body: Some(bytes.into()),
                identity: None,
                mode: "100644",
            },
        );
    }

    #[test]
    fn one_finding_per_file_in_snapshot_order_without_a_report_filter() {
        let mut current = Snapshot::default();
        let matches = [
            ("Papers/Z", "〔条件〕〔开放〕"),
            ("D5/F.lean", "𝒟STATUS\t: Provenance"),
            ("Blueprint/X.scribe.cs", "状态　：已证"),
            ("Evidence/α", "状态:\n承典"),
            ("Library/queries.yaml", "Status:admitted"),
            ("Chronicle/.hidden", "xSTATUS:Conditional STATUS:OPEN"),
        ];
        for (path, text) in matches {
            put(&mut current, path, text.as_bytes());
        }
        for (path, value) in [
            ("D5", "status:open"),
            ("D5/", ""),
            ("papers/z", "status:open"),
            ("Reg/F.lean", "〔条件〕"),
            ("Papers/clean", "status：open"),
            ("D5/other", "status:\u{200b}open"),
        ] {
            put(&mut current, path, value.as_bytes());
        }
        let rows = findings(&current).unwrap();
        assert_eq!(rows.len(), matches.len());
        for (row, (path, _)) in rows.iter().zip(matches) {
            assert_eq!(row.path, Some(path.encode_utf16().collect()));
            assert_eq!(
                row.message,
                Some(
                    "hand-written status badge is forbidden"
                        .encode_utf16()
                        .collect()
                )
            );
            assert_eq!(row.effect, None);
        }
    }

    #[test]
    fn skip_unselected_bytes_discard_partial_findings_then_recover() {
        let mut current = Snapshot::default();
        put(&mut current, "docs/develop/theory/a.md", &[0xff]);
        put(&mut current, "D50/F.lean", &[0xff]);
        put(&mut current, "D5/z", b"status:open");
        put(&mut current, "Evidence/z", &[0xff]);
        put(&mut current, "Chronicle/a", &[0x61, 0xfe]);
        for (path, bytes, index) in [("Evidence/z", "FF", 0), ("Chronicle/a", "FE", 1)] {
            assert_eq!(
                findings(&current).err(),
                Some(format!(
                    "Unable to translate bytes [{bytes}] at index {index} from specified code page to Unicode."
                ))
            );
            put(&mut current, path, b"");
        }
        assert_eq!(findings(&current).unwrap().len(), 1);
    }
}
