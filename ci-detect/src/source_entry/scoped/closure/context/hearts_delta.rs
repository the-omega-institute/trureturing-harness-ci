//! SL-008 delta checks changed entries, without resolving the current report.
//! Record format errors belong to current. A reader exception still stops delta.
use super::{DeltaRuleContext, Result, Snapshot};
use crate::{
    finding_order::run_hearts_delta,
    gid::semantic_path::frozen_owner,
    policy::hearts_delta::Step,
    source_entry::{frozen_record::Record, scoped::Finding},
};

const INVALID: &str = "invalid native Hearts delta result";
const BLOCK: &str = "Hearts.lean is immutable; change SL-008 in the same changeset and pass the SL-022 protected-surface gate";

fn pin(snapshot: &Snapshot, path: &str) -> Result<Option<String>> {
    let Some(file) = snapshot.files.get(path) else {
        return Ok(None);
    };
    Ok(Record::current(path, file.bytes())?
        .ok()
        .map(|r| r.pin().to_owned()))
}

impl DeltaRuleContext<'_> {
    pub(in super::super) fn hearts_delta(&self) -> Result<Vec<Finding>> {
        let entries = self.changes().raw();
        i32::try_from(entries.len()).map_err(|_| INVALID)?;
        let names: Vec<Vec<_>> = entries.keys().map(|s| s.encode_utf16().collect()).collect();
        let paths: Vec<_> = names.iter().map(Vec::as_slice).collect();
        let kinds: Vec<_> = entries.values().copied().map(i32::from).collect();
        let mut rows = Vec::new();
        let (mut current, mut baseline) = (None::<String>, None::<String>);
        let mut failure = None;
        run_hearts_delta(&paths, &kinds, |step, i| {
            let (path, _) = entries.get_index(i as usize).ok_or(())?;
            match step {
                Step::Block => rows.push(Finding::new(path, BLOCK, None)),
                Step::Current | Step::Baseline => {
                    let (snapshot, slot) = if step == Step::Current {
                        (self.current, &mut current)
                    } else {
                        (self.baseline, &mut baseline)
                    };
                    *slot = pin(snapshot, path).map_err(|message| failure = Some(message))?;
                    return Ok(slot.as_ref().map(|s| s.encode_utf16().collect()));
                }
                Step::Observe => {
                    let module = frozen_owner(path).ok_or(())?;
                    let old = baseline.as_deref().ok_or(())?;
                    let new = current.as_deref().ok_or(())?;
                    rows.push(Finding::new(
                        &format!("frozen state {path}"),
                        &format!("FROZEN_PIN_CHANGE selector={module} old={old} new={new}"),
                        Some(0),
                    ));
                }
                _ => return Err(()),
            }
            Ok(None)
        })
        .map_err(|()| failure.unwrap_or_else(|| INVALID.to_owned()))?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_entry::{
        git::PIN, materials::ENGINEERING, scoped::bootstrap::Profile, snapshot::Entry,
    };
    use indexmap::IndexMap;
    use std::path::Path;

    const HEARTS: &str = "D5/X_Frontier/Hearts.lean";
    const FIRST: &str = "Golden/Frozen/state/D5/S2/A/M.lean.json";
    const LAST: &str = "Golden/Frozen/state/D5/S2/A/N.lean.json";

    fn record(digit: &str) -> String {
        format!(
            r#"{{"statement_id":"sha256:{}","declarations":[]}}"#,
            digit.repeat(64)
        ) + "\n"
    }
    fn check(items: &[(&str, u8, Option<&str>, Option<&str>)]) -> Result<Vec<Finding>> {
        let mut current = Snapshot::default();
        let mut baseline = Snapshot::default();
        let mut changes = IndexMap::new();
        for &(path, kind, now, old) in items {
            changes.insert(path.to_owned(), kind);
            for (snapshot, value) in [(&mut current, now), (&mut baseline, old)] {
                if let Some(data) = value {
                    snapshot.files.insert(
                        path.to_owned(),
                        Entry {
                            body: Some(data.as_bytes().into()),
                            identity: None,
                            mode: "100644",
                        },
                    );
                }
            }
        }
        for (path, data) in [
            (
                ENGINEERING,
                r#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":["Meta/tools-release.json"]}"#,
            ),
            (PIN, "physical"),
        ] {
            current.files.insert(
                path.into(),
                Entry {
                    body: Some(data.as_bytes().into()),
                    identity: None,
                    mode: "100644",
                },
            );
        }
        let profile = Profile::evaluate(&changes)?;
        let context = DeltaRuleContext::create(
            profile.view(&changes),
            &current,
            &baseline,
            |_| true,
            Path::new("install/managed"),
        )?;
        context.hearts_delta()
    }
    #[test]
    fn block_precedes_sorted_pin_changes_with_observe_effect() {
        let (a, b) = (record("a"), record("b"));
        for kind in 0..=3 {
            let rows = check(&[
                (LAST, 1, Some(&a), Some(&b)),
                (HEARTS, kind, Some("changed"), Some("old")),
                (FIRST, 1, Some(&b), Some(&a)),
            ])
            .unwrap();
            let offset = usize::from(matches!(kind, 1 | 2));
            assert_eq!(rows.len(), 2 + offset);
            if offset != 0 {
                assert_eq!(rows[0].effect, None);
                assert_eq!(rows[0].message, Some(BLOCK.encode_utf16().collect()));
            }
            for (row, path) in rows[offset..].iter().zip([FIRST, LAST]) {
                assert_eq!(row.effect, Some(0));
                assert_eq!(
                    row.path,
                    Some(format!("frozen state {path}").encode_utf16().collect())
                );
            }
            assert_eq!(
                String::from_utf16(rows[offset].message.as_ref().unwrap()).unwrap(),
                format!(
                    "FROZEN_PIN_CHANGE selector=D5/S2/A/M.lean old=sha256:{} new=sha256:{}",
                    "a".repeat(64),
                    "b".repeat(64)
                )
            );
        }
    }

    #[test]
    fn only_valid_current_records_touch_the_baseline_and_decode_failure_recovers() {
        let ok = record("a");
        let bad = ok.replace("sha256:", r"\uD800");
        for (now, old) in [
            (None, Some(bad.as_str())),
            (Some("{}"), Some(&bad)),
            (Some(ok.as_str()), Some("{}")),
            (Some(&ok), None),
            (Some(&ok), Some(&ok)),
        ] {
            assert!(check(&[(FIRST, 1, now, old)]).unwrap().is_empty());
        }
        for (now, old) in [(&ok, &bad), (&bad, &ok)] {
            assert!(
                check(&[(FIRST, 1, Some(now), Some(old))])
                    .unwrap_err()
                    .contains("UTF-16")
            );
            assert!(
                check(&[(FIRST, 1, Some(&ok), Some(&ok))])
                    .unwrap()
                    .is_empty()
            );
        }
    }
}
