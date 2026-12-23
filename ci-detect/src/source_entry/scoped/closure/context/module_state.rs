//! SL-008 and SL-034 resolve the entire managed report before checking pins.
//! Only the original current snapshot can supply a source or a state pin.
use super::{DeltaRuleContext, Result, Snapshot, affected};
use crate::{
    finding_order::run_module_state,
    gid::semantic_path::frozen_owner,
    policy::module_state::{self, Step},
    source_entry::{
        frozen_record::AXIOMS,
        process,
        scoped::{AuthenticatedModule, Finding},
    },
};
use indexmap::IndexMap;
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};

// LeanTruthStates accepts any ASCII domain number and requires both word
// boundaries. The anomaly ledger's unanchored D5-only scanner is different.
static TASK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^A-Za-z0-9_])TASK\s+D[0-9]+-T[0-9]{4}(?:[^A-Za-z0-9_]|$)").unwrap()
});

pub(super) use crate::policy::module_state::State;

pub(super) fn resolve<'a>(
    current: &Snapshot,
    files: &'a IndexMap<String, AuthenticatedModule>,
    mut visit: impl FnMut(&'a str, State),
) -> Result<()> {
    for (path, file) in files {
        if !affected::managed(path) {
            continue;
        }
        let source = current
            .files
            .get(path)
            .ok_or_else(|| format!("The given key '{path}' was not present in the dictionary."))?;
        let frontier = path.contains("/X_Frontier/");
        let task = !frontier && TASK.is_match(process::strict(source.bytes())?);
        let declarations = &file.row().declarations;
        let axioms = || declarations.iter().flat_map(|d| &d.axioms);
        let sorry = axioms().any(|a| a == "sorryAx");
        let state = module_state::resolve(
            frontier,
            task,
            sorry,
            path.contains("/X_Assumptions/"),
            declarations.iter().any(|d| d.kind == "axiom"),
            axioms().any(|a| a != "sorryAx" && !AXIOMS.contains(&a.as_str())),
        );
        visit(path, state);
    }
    Ok(())
}

fn closed_modules<'a>(
    current: &Snapshot,
    files: &'a IndexMap<String, AuthenticatedModule>,
) -> Result<HashSet<&'a str>> {
    let mut closed = HashSet::new();
    resolve(current, files, |path, state| {
        if state == State::Closed {
            closed.insert(path);
        }
    })?;
    Ok(closed)
}

impl DeltaRuleContext<'_> {
    pub fn module_state_findings(
        &self,
        files: &IndexMap<String, AuthenticatedModule>,
    ) -> Result<Vec<Finding>> {
        const INVALID: &str = "invalid native module state result";
        let closed = closed_modules(self.current, files)?;
        let changes = self.changes().raw();
        i32::try_from(changes.len()).map_err(|_| INVALID)?;
        let names: Vec<Vec<u16>> = changes.keys().map(|p| p.encode_utf16().collect()).collect();
        let paths: Vec<_> = names.iter().map(Vec::as_slice).collect();
        let mut findings = Vec::new();
        let mut pin = String::new();
        run_module_state(&paths, false, |step, index| {
            let Some((path, &kind)) = changes.get_index(index as usize) else {return -1};
            match step {
                Step::Added => i32::from(kind == 0),
                Step::Current => i32::from(self.current.files.contains_key(path)),
                Step::Baseline => i32::from(self.baseline.files.contains_key(path)),
                Step::State => i32::from(!closed.contains(path.as_str())),
                Step::Canonical => {
                    pin = format!("Golden/Frozen/state/{path}.json");
                    i32::from(frozen_owner(&pin) == Some(path.as_str()))
                }
                Step::Present => i32::from(self.current.files.contains_key(&pin)),
                Step::Invalid => {
                    findings.push(Finding::new(path, &format!(
                        "MODULE_STATE_INPUT_INVALID module={path}: path does not encode a canonical repository Lean module"
                    ), Some(0)));
                    0
                }
                Step::Missing => {
                    findings.push(Finding::new(path, &format!(
                        "MODULE_STATE_MISSING module={path}: Closed module has no {pin}"
                    ), None));
                    0
                }
                _ => -1,
            }
        }).map_err(|()| INVALID)?;
        Ok(findings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_entry::{scoped::Declaration, snapshot::Entry};

    fn put(current: &mut Snapshot, path: &str, text: &[u8]) {
        current.files.insert(
            path.into(),
            Entry {
                body: Some(text.into()),
                identity: None,
                mode: "100644",
            },
        );
    }

    #[test]
    fn task_is_case_sensitive_with_ascii_boundaries_and_clr_whitespace() {
        for s in [
            "TASK D0-T0000",
            "αTASK\t\u{85}D00051-T1234中",
            "TASK\nD5-T00000 TASK\u{3000}D9-T0000!",
        ] {
            assert!(TASK.is_match(s), "{s:?}");
        }
        for s in [
            "task D5-T1234",
            "_TASK D5-T1234",
            "TASK D5-T1234_",
            "TASK D5-T12345",
            "TASK D５-T1234",
            "TASK\u{200b}D5-T1234",
            "TASK D-T1234",
            "TASKD5-T1234",
        ] {
            assert!(!TASK.is_match(s), "{s:?}");
        }
    }

    #[test]
    fn state_uses_the_entire_scoped_managed_report_before_the_delta() {
        let mut current = Snapshot::default();
        let mut files = IndexMap::new();
        for (p, kind, axioms, body) in [
            ("D5/A.lean", "def", AXIOMS.to_vec(), ""),
            ("D5/B.lean", "axiom", vec![], ""),
            ("D5/C.lean", "def", vec!["propext", "sorryAx"], ""),
            ("D5/D.lean", "def", vec!["Classical.Choice"], ""),
            ("D5/E.lean", "theorem", vec![], "TASK D21-T8888"),
        ] {
            put(&mut current, p, body.as_bytes());
            let row = Declaration {
                name: "x".into(),
                name_key: "x".into(),
                kind: kind.into(),
                type_sha256: format!("sha256:{}", "a".repeat(64)),
                statement_id: format!("sha256:{}", "b".repeat(64)),
                include_in_statement: false,
                axioms: axioms.into_iter().map(String::from).collect(),
            };
            files.insert(
                p.into(),
                AuthenticatedModule::duplicate_fixture(p, vec![row]),
            );
        }
        for p in ["D5/F/X_Frontier/A.lean", "Reg/A.lean"] {
            put(&mut current, p, &[0xff]);
            files.insert(p.into(), AuthenticatedModule::duplicate_fixture(p, vec![]));
        }
        put(&mut current, "Trureturing.lean", b"TASK D21-T88888");
        files.insert(
            "Trureturing.lean".into(),
            AuthenticatedModule::duplicate_fixture("Trureturing.lean", vec![]),
        );
        let expected = HashSet::from(["D5/A.lean", "Trureturing.lean"]);
        assert_eq!(closed_modules(&current, &files).unwrap(), expected);
        put(&mut current, "Trureturing.lean", &[0xff]);
        assert!(
            closed_modules(&current, &files)
                .unwrap_err()
                .contains("bytes [FF] at index 0")
        );
        put(&mut current, "Trureturing.lean", b"");
        assert_eq!(closed_modules(&current, &files).unwrap(), expected);
        assert!(files.values().all(|file| file.duplicate_materials_unread()));
    }
}
