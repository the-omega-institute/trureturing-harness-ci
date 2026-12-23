use super::*;
use crate::source_entry::snapshot::Entry;

fn put(s: &mut Snapshot, p: &str, b: &[u8]) {
    s.files.insert(
        p.to_owned(),
        Entry {
            body: Some(b.into()),
            identity: None,
            mode: "100644",
        },
    );
}

fn messages(path: &str, text: &str, governed: bool) -> Result<Vec<String>> {
    let mut rows = Vec::new();
    let tasks = Tasks::from([wide("D5-T0001")]);
    let mut scan = Scan {
        path,
        tasks: &tasks,
        rows: &mut rows,
    };
    if path.ends_with(".yaml") {
        scan.yaml(text, governed)?;
    } else if path.starts_with("Chronicle/") {
        scan.blocks(text)?;
    } else {
        scan.walk(text.as_bytes(), "$", Slot::Entry, governed, governed)?;
    }
    Ok(rows
        .into_iter()
        .map(|r| {
            assert_eq!(r.effect, None);
            assert_eq!(r.path, Some(wide(path)));
            String::from_utf16(&r.message.unwrap()).unwrap()
        })
        .collect())
}

#[test]
fn ordering_precedes_classification_but_decodes_every_key() {
    let a = r#"{"state":1,"kind":"failure"}"#;
    assert_eq!(
        messages("x", a, true).unwrap(),
        ["object keys are not sorted at $"]
    );
    assert!(
        messages("x", a, false)
            .unwrap_err()
            .contains("type 'Number'")
    );
    let b = r#"{"z":1,"a":1,"\ud800":0}"#;
    assert!(
        messages("x", b, true)
            .unwrap_err()
            .contains("missing low surrogate")
    );
    assert!(
        messages("x", r#"{"anomaly":true,"anomaly":false}"#, true)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn first_non_null_case_is_not_a_fallback_for_present_null_case_id() {
    let value = r#"[
        {"anomaly":1,"case":"D5-T0001"},
        {"anomaly":1,"case":"D5-T0001","case_id":null},
        {"case_id":"D5-T0001\n","failure":0},
        {"kind":"failure","state":"resolved","x":"failure"}
    ]"#;
    let rows = messages("x", value, true).unwrap();
    assert_eq!(
        rows,
        [
            "unledgered anomaly at $[1]",
            "unledgered anomaly at $[2]",
            "unknown anomaly-bearing schema at $[3].x"
        ]
    );
}

#[test]
fn yaml_order_is_retained_for_governed_and_ordinary_documents() {
    let yaml = "z: failure\na: exception\n";
    assert_eq!(
        messages("file.yaml", yaml, true).unwrap(),
        ["object keys are not sorted at $"]
    );
    assert_eq!(
        messages("file.yaml", yaml, false).unwrap(),
        [
            "unknown anomaly-bearing schema at $.z",
            "unknown anomaly-bearing schema at $.a"
        ]
    );
}

#[test]
fn workflow_only_exempts_bearing_in_direct_step_labels() {
    let body = "jobs:\n  test:\n    steps:\n      - if: failure()\n        name: |\n          {\"case\":\n        run: failure\n";
    let direct = messages(".github/workflows/ci.yaml", body, false).unwrap();
    assert_eq!(
        direct,
        [
            "unknown anomaly-bearing schema at $.jobs.test.steps[0].name",
            "unknown anomaly-bearing schema at $.jobs.test.steps[0].run"
        ]
    );
    assert_eq!(
        messages(".github/workflows/nested/ci.yaml", body, false).unwrap(),
        [
            "unknown anomaly-bearing schema at $.jobs.test.steps[0].if",
            "unknown anomaly-bearing schema at $.jobs.test.steps[0].run"
        ]
    );
    assert!(!record::bearing("ExTENSION"));
    assert!(record::bearing("extension-tension"));
}

#[test]
fn chronicle_recovers_after_syntax_errors_and_keeps_embedded_duplicates() {
    let body = "<!-- STRATALINT-LEDGER\n{\n-->\n<!-- STRATALINT-LEDGER\n\"中[{\\\"anomaly\\\":1}][{\\\"failure\\\":1}]\"\n-->";
    let msg = "unledgered anomaly at ledger block 2:$[0]";
    assert_eq!(
        messages("Chronicle/A", body, false).unwrap(),
        ["invalid structured ledger block 1", msg, msg]
    );
}

#[test]
fn task_reads_use_ordinal_formal_paths_and_stop_on_first_failure() {
    let mut s = Snapshot::default();
    put(&mut s, "Reg/A.lean", b"\xff");
    put(&mut s, "D5/\u{e000}.lean", b"\xff");
    put(&mut s, "D5/😀.lean", b"a\x80");
    assert!(tasks(&s).unwrap_err().contains("[80] at index 1"));
    put(&mut s, "D5/😀.lean", "-- XTASK　D5-T00349".as_bytes());
    put(&mut s, "D5/\u{e000}.lean", b"TASK D5-T0034");
    assert_eq!(tasks(&s).unwrap(), Tasks::from([wide("D5-T0034")]));
}

#[test]
fn governed_bom_hides_invalid_body_and_bare_cr_reports_zero() {
    assert_eq!(
        format_issue(b"\xef\xbb\xbf\xff").unwrap().unwrap(),
        "structured artifact must not start with a BOM"
    );
    assert_eq!(
        format_issue(b"a\rb\n").unwrap().unwrap(),
        "structured artifact has trailing whitespace on line 0"
    );
    assert!(format_issue(b"\xff").is_err());
    assert_eq!(format_issue(b"{}\n").unwrap(), None);
}

#[test]
fn yaml_ledger_checks_the_converted_scalar_type_and_recovers() {
    let bad = "kind: anomaly\nstate: 1 \0\n";
    assert!(
        messages("a.yaml", bad, false)
            .unwrap_err()
            .contains("type 'Number'")
    );
    let tower::yaml::Value::Map(fields) = tower::yaml::parse(bad).unwrap() else {
        panic!()
    };
    assert!(matches!(fields["state"], tower::yaml::Value::Text(_)));
    assert!(
        messages("a.yaml", "kind: anomaly\nstate: resolved\n", false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn malformed_workflow_key_is_observed_only_after_its_colon() {
    for (text, expected) in [
        (r#"{"case""#, false),
        (r#"{"\u0063ase":"#, true),
        (r#"{"child":[{"case_id":"#, true),
        (r#"{"ignore" 1, "case":"#, false),
    ] {
        assert_eq!(
            materials::has_document_key(text, record::schema).unwrap(),
            expected
        );
    }
}

#[test]
fn yaml_conversion_limits_include_the_next_null() {
    let nested = |n: usize| {
        (0..n)
            .map(|i| format!("{}x:\n", " ".repeat(i)))
            .collect::<String>()
    };
    assert!(
        messages("a.yaml", &nested(64), false)
            .unwrap_err()
            .contains("maximum allowed depth of 64")
    );
    assert!(messages("a.yaml", &nested(63), false).unwrap().is_empty());
}

#[test]
fn scoped_ledger_keeps_file_order_and_uses_tasks_outside_the_report() {
    use super::super::super::{Inputs, LeanPlan, manifest};
    let mut inputs = Inputs::default();
    put(&mut inputs.current,"Meta/FILEMAP.toml",br#"schema_version=6
files=[{pattern="**",kind="truth",admission_plane="content",produced_by="none",consumed_by=["Lean"],verified_by=["lean-build"],artifact_id="none",runtime_disposition="committed-source"}]
residence_policy={case_id="X",desired="x",known_violation_count=0,status="x"}
evidence.artifact_kinds.txt={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#);
    put(
        &mut inputs.current,
        "Meta/domains.yaml",
        b"domains: {A: {stratum: S2, definition: text}}",
    );
    let mut scope = CheckedScope {
        policy: manifest::load(&inputs.current).unwrap(),
        inputs,
        profile: None,
        files: Default::default(),
        plan: LeanPlan {
            targets: vec![],
            programs: vec![],
            definitions: Default::default(),
            projection_affected: false,
        },
    };
    let managed = Path::new("install/managed");
    for path in ["z.json", "a.json"] {
        put(
            &mut scope.inputs.current,
            path,
            br#"{"anomaly":1,"case_id":"D5-T0001"}"#,
        );
    }
    let rows = scope.current_ledger(managed).unwrap();
    assert_eq!(rows.len(), 2);
    for (row, path) in rows.iter().zip(["z.json", "a.json"]) {
        assert_eq!(row.path, Some(wide(path)));
        assert_eq!(row.message, Some(wide("unledgered anomaly at $")));
        assert_eq!(row.effect, None);
    }
    put(&mut scope.inputs.current, "D5/X.lean", b"TASK D5-T0001");
    assert!(scope.current_ledger(managed).unwrap().is_empty());
    put(
        &mut scope.inputs.current,
        "z.json",
        br#"{"kind":"anomaly","state":0}"#,
    );
    put(
        &mut scope.inputs.current,
        "a.json",
        br#"{"kind":"anomaly","state":[]}"#,
    );
    assert!(
        scope
            .current_ledger(managed)
            .unwrap_err()
            .contains("type 'Number'")
    );
    put(&mut scope.inputs.current, "z.json", b"{}");
    assert!(
        scope
            .current_ledger(managed)
            .unwrap_err()
            .contains("type 'Array'")
    );
    put(&mut scope.inputs.current, "a.json", b"{}");
    assert!(scope.current_ledger(managed).unwrap().is_empty());
}

#[test]
#[ignore = "requires the installed admission package"]
fn installed_ledger_tower_contract() {
    use super::super::tests::scope;
    use crate::report_sources::sha256_hex;
    use std::{fs, path::PathBuf};

    const TOWER: &str = "tools/TOWER.yaml";
    const COMMAND: &str = "trureturing-admission";
    const ENDING: &str = "structured artifact must end with exactly one LF";
    const ROOT: &str = "invalid TOWER schema: tower root keys are not canonical";
    let root = PathBuf::from(std::env::var_os("RUNNER_TEMP").expect("RUNNER_TEMP"));
    let installed = root.join("installed");
    let temp = tempfile::tempdir_in(root).unwrap();
    let managed = temp.path().join("managed");
    let member = managed.join("CheckMaterials").join(TOWER);
    fs::create_dir_all(member.parent().unwrap()).unwrap();
    let valid = fs::read(installed.join("managed/CheckMaterials").join(TOWER)).unwrap();
    let registered = |bytes: &[u8]| {
        let registration = serde_json::json!({
            "schema": "ci-check-input-registration-v2",
            "checks": [{"id":"SL-015","materials":[TOWER],"material_excludes":[]}],
            "published_materials": {(TOWER): sha256_hex(bytes)}
        });
        scope(&[(
            "Meta/ci-checks.json",
            Some(registration.to_string().as_bytes()),
        )])
    };
    let check = |candidate: &CheckedScope, expected: Option<&str>| {
        let rows = candidate.current_ledger(&managed).unwrap();
        assert_eq!(
            rows.len(),
            usize::from(expected.is_some()),
            "{expected:?}: {rows:?}"
        );
        if let Some(message) = expected {
            assert_eq!(rows[0].path, Some(wide(TOWER)));
            assert_eq!(rows[0].effect, None);
            assert_eq!(
                String::from_utf16(rows[0].message.as_ref().unwrap()).unwrap(),
                message
            );
        }
    };

    // A format failure must not even start the schema reader.
    check(
        &scope(&[(TOWER, Some(b"missing_required: []"))]),
        Some(ENDING),
    );
    fs::copy(installed.join(COMMAND), temp.path().join(COMMAND)).unwrap();
    for (text, message) in [
        ("missing_required: []\n", ROOT),
        ("schema_version: 1\ncomponents: []\nother: []\n", ROOT),
        (
            "schema_version: 1\nschema_version: 2\n",
            "invalid TOWER schema: duplicate key 'schema_version' on line 2",
        ),
        (
            "schema_version: 1\ncomponents:\n  - id: x\nbootstrap: []\n",
            "invalid TOWER schema: tower components[0] keys are not canonical",
        ),
        (
            "schema_version: 1\ncomponents: []\nbootstrap: []\n",
            "invalid TOWER schema: tower bootstrap must be a mapping",
        ),
        ("missing_required: []", ENDING),
    ] {
        let bytes = text.as_bytes();
        fs::write(&member, bytes).unwrap();
        let mut candidate = registered(bytes);
        check(&candidate, Some(message));
        put(&mut candidate.inputs.current, TOWER, bytes);
        check(&candidate, Some(message));
        fs::remove_file(&member).unwrap();
        check(&candidate, Some(message));
        candidate.inputs.current.files.shift_remove(TOWER);
        check(&candidate, None);
    }

    let original = registered(&valid);
    let bad = b"missing_required: []\n";
    fs::write(&member, bad).unwrap();
    check(&original, None);
    let mut candidate = registered(bad);
    check(&candidate, Some(ROOT));
    put(&mut candidate.inputs.current, TOWER, &valid);
    check(&candidate, None);
    candidate.inputs.current.files.shift_remove(TOWER);
    candidate
        .inputs
        .current
        .inventory
        .insert(TOWER.into(), Some("100644".into()));
    check(&candidate, None);

    let minimal = b"schema_version: 1\ncomponents: []\nbootstrap:\n  id: root\n  judge: x\n  reason: external\n  commit: abc\n  pull_request: 1\n  verification: pending\n";
    for (bytes, candidate) in [
        (minimal.as_slice(), registered(minimal)),
        (valid.as_slice(), original),
    ] {
        fs::write(&member, bytes).unwrap();
        assert_eq!(
            materials::published_tower(&candidate.inputs.current, &managed)
                .unwrap()
                .as_deref(),
            Some(bytes)
        );
        check(&candidate, None);
    }
}
