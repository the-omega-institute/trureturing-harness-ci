use super::*;

#[test]
fn first_error_follows_trim_ascii_lex_and_parse() {
    let names = HashSet::from(["x".into(), "a.b".into()]);
    for s in ["1", "+-x", "sqrt(-sqrt(x))", "\u{3000}a.b/0 + 1.0\u{85}"] {
        assert_eq!(validate(s, &names), Ok(()));
    }
    for (s, message) in [
        ("x@λ", "formula must be ASCII"),
        ("z @", "illegal formula character '@'"),
        ("z+", "unbound formula ref z"),
        ("1e2", "trailing formula tokens"),
        ("sqrt", "sqrt requires parentheses"),
        ("sqrt()", "expected formula factor"),
        ("sqrt(1", "sqrt is missing a closing parenthesis"),
        ("(sqrt(1)", "missing closing parenthesis"),
        ("1.", "illegal formula character '.'"),
    ] {
        assert_eq!(validate(s, &names).unwrap_err(), message);
    }
}

#[test]
fn last_key_governs_but_all_children_are_visited() {
    let mut rows = Vec::new();
    let raw=br#"{"formula":{"formula":true},"formula":"z","refs":{"x":0,"x":1},"extra":[{"formula":null},{"formula":"y","refs":{}}]}"#;
    walk(raw, "a", &mut rows).unwrap();
    let messages: Vec<_> = rows
        .iter()
        .map(|r| String::from_utf16(r.message.as_ref().unwrap()).unwrap())
        .collect();
    assert_eq!(
        messages,
        [
            "unbound formula ref z",
            "formula and refs must be string/object",
            "unbound formula ref y"
        ]
    );
}

use super::super::Snapshot;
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

#[test]
fn escaped_properties_are_decoded_only_on_access() {
    let mut rows = Vec::new();
    for raw in [
        br#"{"\ud800":null}"#.as_slice(),
        br#"{"different\ud800":null}"#,
        br#"{"formula":"x","refs":{"x":"\ud800"}}"#,
        br#"{"formula":"\ud800","formula":null}"#,
        br#"{"\u0066ormula":"x","\u0072efs":{"\u0078":1}}"#,
    ] {
        walk(raw, "x", &mut rows).unwrap();
    }
    assert!(rows.is_empty());
    for raw in [
        br#"{"formula":"x","refs":{"\ud800":1}}"#.as_slice(),
        br#"{"formula":"\ud800","refs":{}}"#,
        br#"{"formula":"x","refs":{},"fo\ud800abc":null}"#,
    ] {
        assert_eq!(
            walk(raw, "x", &mut rows).unwrap_err(),
            "Cannot read incomplete UTF-16 JSON text as string with missing low surrogate."
        );
    }
}

#[test]
fn registration_selection_filtering_and_recovery() {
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

    let main = "Meta/ci-checks.json";
    let alias = "tools/ci/ci-checks.json";
    let registration=br#"{"schema":"ci-check-input-registration-v2","checks":[{"id":"SL-015","materials":["tools/*.json","tools/Z.JSON","Meta/Bad.json","docs/develop/theory/Bad.json"],"material_excludes":[]}]}"#;
    let run = |scope: &CheckedScope| {
        scope.formula_findings(managed).map(|rows| {
            rows.into_iter()
                .map(|r| {
                    assert_eq!(r.effect, None);
                    (
                        String::from_utf16(&r.path.unwrap()).unwrap(),
                        String::from_utf16(&r.message.unwrap()).unwrap(),
                    )
                })
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(run(&scope).unwrap()[0].0, main);
    put(&mut scope.inputs.current, alias, registration);
    assert_eq!(run(&scope).unwrap()[0].0, alias);
    put(&mut scope.inputs.current, main, br#"{"checks":[{"id":3}]}"#);
    let failed = run(&scope).unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, main);
    assert!(
        failed[0]
            .1
            .contains("Path: $.checks[0].id | LineNumber: 0 | BytePositionInLine: 18.")
    );
    put(&mut scope.inputs.current, main, registration);
    for path in [
        "tools/Z.JSON",
        "Meta/Bad.json",
        "docs/develop/theory/Bad.json",
    ] {
        put(&mut scope.inputs.current, path, b"\xff");
    }
    put(
        &mut scope.inputs.current,
        "tools/z.json",
        br#"{"formula":"z","refs":{}}"#,
    );
    put(
        &mut scope.inputs.current,
        "tools/a.json",
        b"\xef\xbb\xbf\xef\xbb\xbf1.2x",
    );
    let rows = run(&scope).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, "tools/a.json");
    assert_eq!(
        rows[0].1,
        "invalid JSON: 'x' is an invalid end of a number. Expected 'E' or 'e'. LineNumber: 0 | BytePositionInLine: 3."
    );
    assert_eq!(rows[1].1, "unbound formula ref z");
    put(
        &mut scope.inputs.current,
        "tools/z.json",
        br#"{"formula":"\ud800","refs":{}}"#,
    );
    assert!(run(&scope).unwrap_err().contains("missing low surrogate"));
    put(
        &mut scope.inputs.current,
        "tools/z.json",
        br#"{"formula":"z","refs":{"z":null}}"#,
    );
    put(&mut scope.inputs.current, "tools/a.json", b"{}");
    assert!(run(&scope).unwrap().is_empty());
}
