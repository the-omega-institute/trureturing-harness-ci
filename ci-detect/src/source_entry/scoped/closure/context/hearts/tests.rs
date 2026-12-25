use super::*;
use crate::source_entry::{scoped::Declaration, snapshot::Entry};
const D: &str = "D5/A.lean";
const PIN: &str = "Golden/Frozen/state/D5/A.lean.json";
const TYPE: &str = "sha256:5f53330fdefb1897242ca642a5528fb5eefbf7ae094afd313bb56570e981095a";
const ID: &str = "sha256:bdddc327dcdacd82ed7cd43e1eef8aa99a61ee5dd3312f8167efed4be9d6b27c";
const MODULE: &str = "sha256:f99de385af8187e3ab48a5495c5b3adc467c9c270c9d6a7b77cae68c9f57a8cf";

fn put(s: &mut Snapshot, path: &str, b: &[u8]) {
    s.files.insert(
        path.into(),
        Entry {
            identity: None,
            mode: "100644",
            body: Some(b.into()),
        },
    );
}
fn wire(pin: &str, rows: &str) -> String {
    format!("{{\"statement_id\":\"{pin}\",\"declarations\":[{rows}]}}\n")
}
fn messages(rows: Vec<Finding>) -> Vec<String> {
    rows.into_iter()
        .map(|f| {
            assert_eq!(f.effect, None);
            String::from_utf16(&f.message.unwrap()).unwrap()
        })
        .collect()
}
fn declaration() -> Declaration {
    Declaration {
        name: "m".into(),
        name_key: "ns(n0,1:m)".into(),
        kind: "theorem".into(),
        axioms: vec![],
        include_in_statement: true,
        type_sha256: TYPE.into(),
        statement_id: ID.into(),
    }
}

#[test]
fn ledger_is_first_and_no_pins_means_no_resolution() {
    let mut now = Snapshot::default();
    let files = IndexMap::from([(D.into(), AuthenticatedModule::duplicate_fixture(D, vec![]))]);
    assert!(findings(&now, &files).unwrap().is_empty());
    put(&mut now, PIN, b"bad");
    put(&mut now, authorization::PATH, b"bad");
    let bad = findings(&now, &files).unwrap();
    assert_eq!(
        bad[0].path,
        Some(authorization::PATH.encode_utf16().collect())
    );
    assert_eq!(
        messages(bad),
        ["Hearts authorization ledger has a noncanonical header or ending."]
    );
    put(
        &mut now,
        authorization::PATH,
        authorization::HEADER.as_bytes(),
    );
    assert_eq!(
        findings(&now, &files).unwrap_err(),
        "The given key 'D5/A.lean' was not present in the dictionary."
    );
    put(&mut now, D, b"");
    assert_eq!(
        messages(findings(&now, &files).unwrap()),
        ["record must be one JSON line terminated by exactly one LF"]
    );
}

#[test]
fn exact_ledger_grammar_and_error_order() {
    use authorization::{HEADER, check};
    let row = format!("| 2000-02-29 | 允许 | D5._x2 | {} |\n", "b".repeat(64));
    assert!(check(HEADER).is_ok());
    assert!(check(&format!("{HEADER}{row}{row}")).is_ok());
    for (bad, reason) in [
        (row.replace("2000", "1900"), "date must be YYYY-MM-DD."),
        (row.replace("允许", ""), "authorization must not be empty."),
        (
            row.replace("D5._x2", "D5"),
            "statement must be fully qualified.",
        ),
        (row.replace('b', "F"), "statement-sha256 is malformed."),
        (row.replace("允许", "\u{a0}X"), "row is not canonical."),
        (
            row.replace("允许", "a|b"),
            "row must have exactly four columns.",
        ),
    ] {
        assert_eq!(
            check(&format!("{HEADER}{bad}bad\n")).unwrap_err(),
            format!("Hearts authorization ledger {reason}")
        );
    }
}

#[test]
fn current_inventory_strict_pair_and_pin_are_independent_in_that_order() {
    let mut now = Snapshot::default();
    put(&mut now, D, b"prelude\n");
    let mut excluded = declaration();
    excluded.name = "a".into();
    excluded.name_key = "ns(n0,1:a)".into();
    excluded.include_in_statement = false;
    let files = IndexMap::from([(
        D.into(),
        AuthenticatedModule::duplicate_fixture(D, vec![excluded, declaration()]),
    )]);
    let row = r#"{"declaration_name_key":"ns(n0,1:m)","kind":"theorem"}"#;
    put(&mut now, PIN, wire(MODULE, row).as_bytes());
    assert!(findings(&now, &files).unwrap().is_empty());
    let strict = format!(
        r#"{{"declaration_name_key":"ns(n0,1:m)","kind":"theorem","libraries":[],"axioms":[],"strict_omega":{{"declaration_name_key":"ns(n0,1:m)","kind":"theorem","statement_type_address":"{ID}","official_statement_type_address":"{TYPE}","libraries":[],"axioms":[]}}}}"#
    );
    put(&mut now, PIN, wire(MODULE, &strict).as_bytes());
    assert!(findings(&now, &files).unwrap().is_empty());
    let wrong = strict.replace(TYPE, MODULE);
    put(&mut now, PIN, wire(MODULE, &wrong).as_bytes());
    assert_eq!(
        messages(findings(&now, &files).unwrap()),
        ["strict_omega official statement address does not match current report: ns(n0,1:m)"]
    );
    put(
        &mut now,
        PIN,
        wire(ID, &strict.replace("1:m", "1:n")).as_bytes(),
    );
    assert_eq!(
        messages(findings(&now, &files).unwrap()),
        [
            "selector D5/A.lean declaration list mismatch with current report".to_string(),
            "strict_omega official statement address does not match current report: ns(n0,1:n)"
                .into(),
            format!("selector D5/A.lean pin mismatch: stored={ID} actual={MODULE}")
        ]
    );
    assert!(files[D].duplicate_materials_unread());
}

#[test]
fn pins_use_utf16_order_and_validate_the_record_and_module_before_ownership() {
    let mut now = Snapshot::default();
    let files = IndexMap::from([(
        "Reg/A.lean".into(),
        AuthenticatedModule::duplicate_fixture("Reg/A.lean", vec![]),
    )]);
    put(&mut now, "Reg/A.lean", b"");
    put(&mut now, D, b"");
    let good = wire(ID, "");
    let paths = [
        "D5/B.lean.json",
        "D5/C.lean.json",
        "Reg/A.lean.json",
        "𐀀",
        "\u{e000}",
    ];
    for path in paths.into_iter().rev() {
        let body = if path == "D5/B.lean.json" {
            "bad"
        } else {
            &good
        };
        put(
            &mut now,
            &format!("Golden/Frozen/state/{path}"),
            body.as_bytes(),
        );
    }
    put(&mut now, PIN, good.as_bytes());
    put(&mut now, "Golden/Frozen/state2/no", b"bad");
    let rows = findings(&now, &files).unwrap();
    assert_eq!(rows.len(), paths.len());
    for (row, path) in rows.iter().zip(paths) {
        assert_eq!(
            row.path,
            Some(
                format!("frozen state Golden/Frozen/state/{path}")
                    .encode_utf16()
                    .collect()
            )
        );
    }
    assert_eq!(
        messages(rows),
        [
            "record must be one JSON line terminated by exactly one LF",
            "module D5/C.lean does not exist",
            "module Reg/A.lean has TruthState=Closed, expected Closed",
            "path must encode exactly one canonical repository Lean module",
            "path must encode exactly one canonical repository Lean module",
        ]
    );
}

#[test]
fn frontier_skips_text_and_open_precedes_tail_even_for_excluded_declarations() {
    for (path, text, sorry, expected) in [
        ("D5/X_Frontier/A.lean", &[0xff][..], false, "Open"),
        (D, b"-- TASK D0-T1234", false, "Open"),
        (D, b"", true, "Open"),
        (D, b"-- TASK D0-T12345", false, "Tail"),
    ] {
        let mut now = Snapshot::default();
        let mut row = declaration();
        row.kind = "axiom".into();
        row.include_in_statement = false;
        if sorry {
            row.axioms.push("sorryAx".into());
        }
        let files = IndexMap::from([(
            path.into(),
            AuthenticatedModule::duplicate_fixture(path, vec![row]),
        )]);
        put(&mut now, path, text);
        put(
            &mut now,
            &format!("Golden/Frozen/state/{path}.json"),
            wire(ID, "").as_bytes(),
        );
        assert_eq!(
            messages(findings(&now, &files).unwrap()),
            [format!(
                "module {path} has TruthState={expected}, expected Closed"
            )]
        );
    }
}

#[test]
fn invalid_surrogate_aborts_after_earlier_finding_then_recovers() {
    let mut now = Snapshot::default();
    let files = IndexMap::new();
    put(&mut now, "Golden/Frozen/state/!", b"");
    put(
        &mut now,
        PIN,
        b"{\"statement_id\":\"\\ud800\",\"declarations\":[]}\n",
    );
    assert_eq!(
        findings(&now, &files).unwrap_err(),
        "Cannot read incomplete UTF-16 JSON text as string with missing low surrogate."
    );
    put(&mut now, PIN, wire(ID, "").as_bytes());
    put(&mut now, D, b"");
    assert_eq!(
        messages(findings(&now, &files).unwrap()),
        ["path must encode exactly one canonical repository Lean module"]
    );
}
