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

#[test]
#[ignore = "requires the installed admission package"]
fn installed_formula_materials_contract() {
    use super::super::tests::scope;
    use crate::report_sources::sha256_hex;
    use crate::source_entry::git::PIN;
    use serde_json::{Value, json};
    use std::{fs, path::PathBuf};

    const REGISTRY: &str = "Meta/ci-checks.json";
    const CLI: &str = "tools/StrataLint.Cli/packages.lock.json";
    const LEAN: &str = "tools/StrataLint.Lean/packages.lock.json";
    const TOWER: &str = "tools/TOWER.yaml";
    let paths = [
        CLI,
        "tools/StrataLint.Engine/packages.lock.json",
        LEAN,
        "tools/StrataLint.Scribe/packages.lock.json",
        "tools/Trureturing.Truth/packages.lock.json",
        TOWER,
    ];
    assert!(std::env::var_os("TRURETURING_CHECK_MATERIALS").is_none_or(|s| s.is_empty()));
    let root = PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap());
    let installed = root.join("installed");
    let package = tempfile::tempdir_in(root).unwrap();
    let managed = package.path().join("managed");
    let command = "trureturing-admission";
    fs::copy(installed.join(command), package.path().join(command)).unwrap();
    let original =
        |path: &str| fs::read(installed.join("managed/CheckMaterials").join(path)).unwrap();
    let publish = |path: &str, bytes: &[u8]| {
        let file = managed.join("CheckMaterials").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
        json!(sha256_hex(bytes))
    };
    let mut hashes = json!({});
    for path in paths {
        hashes[path] = publish(path, &original(path));
    }
    let check = |s: &mut CheckedScope, hashes: &Value, expected: &[(&str, &str)]| {
        let registration = json!({
            "schema": "ci-check-input-registration-v2",
            "checks": [{"id":"SL-015","materials":paths,"material_excludes":[]}],
            "published_materials": hashes
        });
        put(
            &mut s.inputs.current,
            REGISTRY,
            registration.to_string().as_bytes(),
        );
        let rows = s.formula_findings(&managed).unwrap();
        assert_eq!(rows.len(), expected.len(), "{rows:?}");
        for (row, &(path, message)) in rows.into_iter().zip(expected) {
            assert_eq!(String::from_utf16(&row.path.unwrap()).unwrap(), path);
            assert_eq!(String::from_utf16(&row.message.unwrap()).unwrap(), message);
            assert_eq!(row.effect, None);
        }
    };

    // The host registers all five locks but has no FILEMAP match for the Lean lock.
    let map = br#"schema_version=6
files=[{pattern="tools/**",exclude=["tools/StrataLint.Lean/packages.lock.json"],kind="program",admission_plane="judge",produced_by="none",consumed_by=["dotnet"],verified_by=["dotnet-test"],artifact_id="none",runtime_disposition="committed-source"}]
residence_policy={case_id="X",desired="x",known_violation_count=0,status="x"}
evidence.artifact_kinds.txt={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#;
    let mut host = scope(&[("Meta/FILEMAP.toml", Some(map))]);
    let mismatch = |path: &str| {
        format!(
            "invalid check material registration: {REGISTRY}: SL-015: \
                 invalid published material: {path}: published member SHA-256 mismatch"
        )
    };
    hashes[CLI] = publish(CLI, b"{");
    let mut stale = hashes.clone();
    stale[TOWER] = json!("0".repeat(64));
    check(&mut host, &stale, &[(REGISTRY, &mismatch(TOWER))]);
    let invalid = "invalid JSON: Expected depth to be zero at the end of the JSON payload. \
                   There is an open JSON object or array that should be closed. \
                   LineNumber: 0 | BytePositionInLine: 1.";
    check(&mut host, &hashes, &[(CLI, invalid)]);

    let unbound = br#"{"dependencies":[{"formula":"unbound","refs":{}}]}"#;
    let message = "unbound formula ref unbound";
    hashes[CLI] = publish(CLI, unbound);
    let lean_hash = publish(LEAN, unbound);
    check(&mut host, &hashes, &[(REGISTRY, &mismatch(LEAN))]);
    hashes[LEAN] = lean_hash;
    check(&mut host, &hashes, &[(CLI, message)]);
    let mut all = scope(&[]);
    check(&mut all, &hashes, &[(CLI, message), (LEAN, message)]);
    for path in [CLI, LEAN] {
        hashes[path] = publish(path, &original(path));
    }
    check(&mut host, &hashes, &[]);
    check(&mut all, &hashes, &[]);

    let prefix = format!("invalid check material registration: {REGISTRY}: SL-015: ");
    let absent = |path: &str| format!("{prefix}registered input is absent: SL-015: {path}");
    let mut five = hashes.clone();
    five.as_object_mut().unwrap().remove(TOWER).unwrap();
    check(&mut host, &five, &[(REGISTRY, &absent(TOWER))]);
    check(&mut host, &hashes, &[]);

    fs::remove_file(managed.join("CheckMaterials").join(TOWER)).unwrap();
    let missing = format!(
        "{prefix}invalid published material: {TOWER}: missing, empty or non-regular published member"
    );
    check(&mut host, &hashes, &[(REGISTRY, &missing)]);
    assert_eq!(publish(TOWER, &original(TOWER)), hashes[TOWER]);
    check(&mut host, &hashes, &[]);

    // An unknown pin blocks the first lock before TOWER unless the snapshot supplies all five.
    let pin = json!({"sha256": "f".repeat(64)});
    put(&mut all.inputs.current, PIN, pin.to_string().as_bytes());
    check(&mut all, &hashes, &[(REGISTRY, &absent(CLI))]);
    for path in paths.into_iter().filter(|&path| path != TOWER) {
        put(&mut all.inputs.current, path, &original(path));
    }
    check(&mut all, &hashes, &[(REGISTRY, &absent(TOWER))]);
    all.inputs.current.files.shift_remove(PIN).unwrap();
    check(&mut all, &hashes, &[]);
}
