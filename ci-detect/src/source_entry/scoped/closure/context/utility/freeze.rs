//! The service is shipped next to StrataLint.Engine. Never resolve it by
//! PATH, a candidate repository path, or a configuration supplied by a report.
use super::{Snapshot, admission::Files, process, raw_header, validation};
use crate::{
    policy::utility_admission,
    source_entry::{Result, managed_json, materials, scoped::utility},
};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path};

const INCOMPLETE: &str = "incomplete first-freeze utility decisions";
const MISMATCH: &str = "mismatched first-freeze utility decision";
const MISSING: &str = "missing issued first-freeze utility command";
const REPLY: &str = "StrataLint.Engine.FirstFreezeAdmission+Reply";
type Decisions = HashMap<String, Option<String>>;

fn report(path: &str, files: &Files) -> Option<Value> {
    let row = files.get(path)?.row();
    let declarations: Vec<_> = row
        .declarations
        .iter()
        .map(|d| {
            json!({
                "name":d.name, "kind":d.kind, "included":d.include_in_statement, "axioms":d.axioms,
            })
        })
        .collect();
    let refutation = row.refutation.as_ref().map(|r| {
        json!({
            "claim":r.claim,"result":r.result,"closed":r.is_closed_negation,
        })
    });
    Some(json!({"path":path,"error":false,"declarations":declarations,"refutation":refutation}))
}

pub(super) fn evaluate(
    current: &Snapshot,
    phases: &IndexMap<&str, bool>,
    files: &Files,
    managed: &Path,
) -> Result<Decisions> {
    let mut modules = Vec::new();
    let mut paths = Vec::new();
    let mut graph = Vec::new();
    let mut need_graph = false;
    for (&path, &first) in phases {
        if !first {
            continue;
        }
        let Some(file) = current.files.get(path) else {
            continue;
        };
        let text = process::strict(file.bytes())?;
        let Some(header) = raw_header(text, false) else {
            continue;
        };
        let mut selected = IndexSet::from([path.to_owned()]);
        let mut tasks = Vec::new();
        if let Some(decl) = header.and_then(utility::admission) {
            selected.extend(decl.paths);
            need_graph |= decl.basis == "consumer";
            if decl.target.starts_with("task:") {
                validation::tasks(current, |owner, code| {
                    tasks.push(json!({"path":owner,"code":code}));
                    true
                })?;
            }
        }
        let rows: Vec<_> = selected.iter().filter_map(|s| report(s, files)).collect();
        paths.push(path);
        modules.push(json!({"target":path,"inputs":{
            "frozen":false,"previous":null,"current":text,"tasks":tasks,"report":rows,
        }}));
    }
    if modules.is_empty() {
        return Ok(Decisions::new());
    }
    if need_graph {
        for path in current
            .files
            .keys()
            .filter(|p| super::super::affected::managed(p))
        {
            let imports = files.get(path).map(|f| &f.row().imports);
            let name = path.strip_suffix(".lean").unwrap_or(path).replace('/', ".");
            graph.push(json!({"path":path,"module":name,"imports":imports}));
        }
    }

    let exe = managed.join("trureturing-lean-deposit");
    if !exe.is_absolute() || !exe.is_file() {
        return Err(MISSING.into());
    }
    let request = managed_json::encode(&json!({"modules":modules,"graph":graph}))?;
    let response = process::helper(
        &managed.join(""),
        exe.to_str().ok_or(MISSING)?,
        &["first-freeze-utility"],
        &request,
        4 * 1024 * 1024,
    )?;
    if response.code != 0 {
        return Err(format!(
            "first-freeze utility: {}",
            String::from_utf8_lossy(&response.error).trim_end()
        ));
    }
    replies(&response.data, &paths)
}

fn replies(bytes: &[u8], paths: &[&str]) -> Result<Decisions> {
    let rows = materials::string_records(bytes, REPLY, ["target", "finding"])?.ok_or(INCOMPLETE)?;
    if rows.len() != paths.len() {
        return Err(INCOMPLETE.into());
    }
    let mut decisions = Decisions::new();
    for (&path, [target, finding]) in paths.iter().zip(rows) {
        let msg = finding.as_deref().unwrap_or_default();
        if !utility_admission::valid_reply(
            target.as_deref() == Some(path),
            finding.is_some(),
            msg.starts_with("UTILITY-"),
            msg.split(' ')
                .nth(1)
                .and_then(|s| s.strip_prefix("module="))
                == Some(path),
            !msg.contains(['\r', '\n']),
        ) {
            return Err(MISMATCH.into());
        }
        decisions.insert(path.to_owned(), finding);
    }
    Ok(decisions)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn required_fields_and_types_precede_count_and_later_syntax() {
        for (bytes, message) in [
            (
                br#"[{},"#.as_slice(),
                "missing required properties including: 'target', 'finding'.",
            ),
            (
                br#"[{"target":false,"#,
                "Path: $[0].target | LineNumber: 0 | BytePositionInLine: 16.",
            ),
            (
                br#"[null,{"#,
                "Path: $[1] | LineNumber: 0 | BytePositionInLine: 7.",
            ),
            (b"[]", INCOMPLETE),
            (b"[null]", MISMATCH),
        ] {
            let error = replies(bytes, &["x"]).unwrap_err();
            assert!(error.ends_with(message), "{error}");
        }
    }

    #[test]
    fn decisions_are_positional_and_recovery_replaces_duplicate_fields() {
        let wrong = br#"[{"target":"b","finding":null},{"target":"a","finding":null}]"#;
        assert_eq!(replies(wrong, &["a", "b"]).unwrap_err(), MISMATCH);
        assert_eq!(replies(wrong, &["b", "a"]).unwrap().len(), 2);
        for msg in [
            "UTILITY-X module=a\n",
            "UTILITY-X  module=a",
            "UTILITY-X module=ab",
            "x module=a",
        ] {
            let json = serde_json::to_vec(&json!([{"target":"a","finding":msg}])).unwrap();
            assert_eq!(replies(&json, &["a"]).unwrap_err(), MISMATCH);
        }
        let good = br#"[{"extra":{},"target":"b","target":"a","finding":"UTILITY-X module=a ok"}]"#;
        assert_eq!(
            replies(good, &["a"]).unwrap()["a"].as_deref(),
            Some("UTILITY-X module=a ok")
        );
    }
}
