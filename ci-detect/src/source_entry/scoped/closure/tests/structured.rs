use super::*;
use crate::source_entry::materials;

const JSON: &str = "Evidence/D5/S2/A/Result.run.json";
const YAML: &str = "Evidence/D5/S2/A/Result.run.yaml";

fn scope(entries: &[(&str, &[u8])]) -> Result<CheckedScope> {
    let mut inputs = Inputs::default();
    let mut map = FILEMAP.to_vec();
    for (tag, profile) in [
        ("json", "structured-json"),
        ("yaml", "structured-yaml"),
        ("data", "structured-yaml"),
    ] {
        map.extend_from_slice(format!("evidence.artifact_kinds.{tag}={{profile=\"{profile}\",selectors=[\"run\"],path_selectors=[\"formal\"]}}\n").as_bytes());
    }
    put(&mut inputs.current, "Meta/FILEMAP.toml", Some(&map));
    put(
        &mut inputs.current,
        "Meta/domains.yaml",
        Some(b"domains: {A: {stratum: S2, definition: text}}"),
    );
    for &(path, body) in entries {
        put(&mut inputs.current, path, Some(body));
    }
    Ok(CheckedScope {
        policy: manifest::load(&inputs.current)?,
        inputs,
        plan: LeanPlan {
            targets: vec![],
            programs: vec![],
            definitions: IndexMap::new(),
            projection_affected: false,
        },
        files: IndexMap::new(),
        profile: None,
    })
}

fn check(entries: &[(&str, &[u8])]) -> Result<Option<String>> {
    scope(entries)?.validate_structured()
}

#[test]
fn current_distinguishes_returned_failure_from_thrown_error_and_recovers() {
    let mut scope = scope(&[(JSON, b"{}")]).unwrap();
    let run = |scope: &CheckedScope| {
        scope.current_rules(Path::new("install/managed"), Some(&[]), no_scribe_source)
    };
    let first = run(&scope);
    assert_eq!(first.exit, 2);
    assert!(
        first
            .stderr
            .contains("Repository domain bytes do not match")
    );
    put(
        &mut scope.inputs.current,
        "Meta/domains.yaml",
        Some(DOMAINS),
    );
    put(&mut scope.inputs.current, "unread", None);
    let structured = run(&scope);
    assert_eq!(structured.exit, 2);
    assert!(structured.stderr.contains("bytes are not canonical"));
    assert!(!structured.stdout.is_empty());
    put(&mut scope.inputs.current, JSON, Some(br#""\uD800""#));
    let thrown = run(&scope);
    assert_eq!(thrown.exit, 2);
    assert!(thrown.stderr.contains("UTF-16"));
    assert!(thrown.stdout.is_empty());
    put(&mut scope.inputs.current, JSON, Some(b"{}\n"));
    let missing = run(&scope);
    assert_eq!(missing.exit, 2);
    assert!(
        missing
            .stderr
            .contains("Required admission input was not read: unread.")
    );
    put(&mut scope.inputs.current, "unread", Some(b""));
    assert!(matches!(
        scope.canonicalize_current(),
        Ok(Canonical::Accepted)
    ));
}

#[test]
fn snapshot_skips_only_unread_auxiliary_inputs_and_hashes_raw_bytes() {
    use crate::report_sources::sha256_hex;
    let mut s = Snapshot::default();
    put(&mut s, "Meta/domains.yaml", Some(DOMAINS));
    put(&mut s, "Meta/FILEMAP.toml", Some(FILEMAP));
    let policy = manifest::load(&s).unwrap();
    let digest = |s: &Snapshot| sha256_hex(&policy.snapshot_bytes(s).unwrap());
    let expected = "d709f44dbe7bc59b8a0701a322bfbd8f538e92d4b9e563336667c7fa3747bb53";
    assert_eq!(digest(&s), expected);
    for name in [
        "Meta/BACKFILL.yaml",
        "Meta/Digestion/backfill/file",
        "Meta/Digestion/atoms/k",
        "docs/develop/theory/x",
    ] {
        put(&mut s, name, None);
    }
    assert_eq!(digest(&s), expected);
    put(&mut s, "docs/develop/theory/x", Some(b"\xff"));
    assert_eq!(
        digest(&s),
        "8ed7467481374cdf8a9f3176347514730bb7bb08025756ee456bee2a7db2243d"
    );
    put(&mut s, "\u{e000}", Some(b""));
    put(&mut s, "\u{10000}", Some(b"a"));
    let text = String::from_utf8(policy.snapshot_bytes(&s).unwrap()).unwrap();
    assert!(
        text.find("path_utf8_hex: f0908080\n    length: 1").unwrap()
            < text.find("path_utf8_hex: ee8080\n    length: 0").unwrap()
    );
    put(&mut s, "z", None);
    put(&mut s, "a", None);
    assert_eq!(
        policy.snapshot_bytes(&s).unwrap_err(),
        "Required admission input was not read: z."
    );
}

fn failure(reason: &str) -> Result<Option<String>> {
    Ok(Some(format!(
        "Repository canonicalization failed closed: {reason}"
    )))
}

#[test]
fn full_snapshot_checks_the_whitelist_before_materializing_text() {
    let ignored = [
        ("Evidence/D5/S2/A/Result.x.txt", b"\xff".as_slice()),
        ("evidence/D5/Bad", b"\xff"),
        ("Evidence/D50/Bad", b"\xff"),
        ("Evidence/D5/S2/A/Result.run.data", b"a: 1\n"),
    ];
    assert_eq!(check(&ignored), Ok(None));
    for p in [
        "Evidence/D5/S2/A/Result.no.json",
        "Evidence/D5/S2/B/Result.run.yaml",
        "Evidence/D5/not-a-target",
    ] {
        assert_eq!(
            check(&[(p, b"\xff")]),
            failure(&format!(
                "Evidence artifact {p} is outside the FILEMAP kind/selector whitelist."
            ))
        );
    }
    assert_eq!(
        check(&[(JSON, b"\xff")]),
        failure("Unable to translate bytes [FF] at index 0 from specified code page to Unicode.")
    );
}

#[test]
fn first_error_is_in_utf16_ordinal_order_and_recovery_starts_fresh() {
    let mut entries = [
        ("Evidence/D5/\u{e000}.xxx", b"".as_slice()),
        ("Evidence/D5/\u{10000}.xxx", b""),
    ];
    for _ in 0..2 {
        assert_eq!(
            check(&entries),
            failure(
                "Evidence artifact Evidence/D5/\u{10000}.xxx is outside the FILEMAP kind/selector whitelist."
            )
        );
        entries.reverse();
    }
    assert_eq!(
        check(&[(YAML, b"bad"), (JSON, b"{}")]),
        failure(&format!(
            "Structured artifact {JSON} bytes are not canonical."
        ))
    );
    assert_eq!(
        check(&[(JSON, b"{}\n"), (YAML, b"a: x\na: y\n")]),
        failure("duplicate key 'a' on line 2")
    );
    assert_eq!(check(&[(JSON, b"{}\n"), (YAML, b"a: []\n")]), Ok(None));
}

#[test]
fn evidence_finishes_writing_where_a_raw_report_already_mismatched() {
    let raw = br#"{"z":0,"a":1e99}"#;
    assert_eq!(
        check(&[(JSON, raw)]),
        failure("JSON number is outside the exact canonical decimal domain.")
    );
    assert_eq!(
        reports::ReportBody::parse(raw).unwrap_err(),
        "Raw Lean report bytes are not canonical JSON at byte 2: expected 0x61, actual 0x7a."
    );
    assert_eq!(
        check(&[(JSON, br#"{"z":"\uD800","a":0,"\u0061":1}"#)]),
        failure("JSON object contains duplicate keys.")
    );
    assert_eq!(
        check(&[(JSON, br#"{"z":"\uD800","a":1e99}"#)]),
        failure("JSON number is outside the exact canonical decimal domain.")
    );
    assert_eq!(
        check(&[(JSON, b"{\"a\": 1e-5, \"z\": [0, true, null]}\n")]),
        Ok(None)
    );
}

#[test]
fn invalid_string_access_escapes_the_canonicalization_catch() {
    let bad = br#""\uD800\u0000""#;
    let thrown = "Cannot read invalid UTF-16 JSON text as string. Invalid surrogate value: '0x00'.";
    assert_eq!(check(&[(JSON, bad), (YAML, b"bad")]), Err(thrown.into()));
    assert_eq!(
        check(&[(JSON, br#"{"a":0,"a":1,"\uD800\u0000":0}"#)]),
        Err(thrown.into())
    );
    assert_eq!(
        materials::document_string(bad).unwrap_err(),
        "Cannot read invalid UTF-16 JSON text as string. Invalid surrogate value: '0x0'."
    );
    assert_eq!(check(&[(JSON, b"\"\\uD800\\uDC00\"\n")]), Ok(None));
}

#[test]
fn first_mismatched_closer_retains_json_document_diagnostics() {
    assert_eq!(
        check(&[(JSON, b"[}")]),
        failure("'}' is an invalid start of a value. LineNumber: 0 | BytePositionInLine: 1.")
    );
    assert_eq!(
        check(&[(JSON, b"{]")]),
        failure(
            "']' is an invalid start of a property name. Expected a '\"'. LineNumber: 0 | BytePositionInLine: 1."
        )
    );
    assert_eq!(
        check(&[(JSON, b"[1}")]),
        failure("'}' is invalid without a matching open. LineNumber: 0 | BytePositionInLine: 2.")
    );
    assert_eq!(
        materials::document("[}").unwrap_err(),
        "'}' is invalid without a matching open. LineNumber: 0 | BytePositionInLine: 1."
    );
}

#[test]
fn fraction_has_a_distinct_delimiter_error_only_before_its_exponent() {
    assert_eq!(
        check(&[(JSON, b"0.1x")]),
        failure(
            "'x' is an invalid end of a number. Expected 'E' or 'e'. LineNumber: 0 | BytePositionInLine: 3."
        )
    );
    assert_eq!(
        check(&[(JSON, b"0.1e1x")]),
        failure(
            "'x' is an invalid end of a number. Expected a delimiter. LineNumber: 0 | BytePositionInLine: 5."
        )
    );
    assert_eq!(
        check(&[(JSON, b"[0.1")]),
        failure(
            "'1' is an invalid end of a number. Expected a delimiter. LineNumber: 0 | BytePositionInLine: 4."
        )
    );
    assert_eq!(
        materials::document("0.1x").unwrap_err(),
        "'x' is an invalid end of a number. Expected a delimiter. LineNumber: 0 | BytePositionInLine: 3."
    );
}

#[test]
fn yaml_map_sequence_and_scalar_errors_precede_byte_comparison() {
    assert_eq!(
        check(&[(YAML, b"a:\n  - b:\n      - a\n    c: null\nk: \"01\"\n")]),
        Ok(None)
    );
    assert_eq!(
        check(&[(YAML, b"b: \"\\\"\"\na:\n  - []\n")]),
        failure("Nested YAML sequences are outside the canonical subset.")
    );
    assert_eq!(
        check(&[(YAML, b"a: \"\\\"\"\nb:\n  - []\n")]),
        failure("YAML string needs unsupported escaping.")
    );
    assert_eq!(
        check(&[(YAML, b"a: 01\n")]),
        failure(&format!(
            "Structured artifact {YAML} bytes are not canonical."
        ))
    );
}

#[test]
fn yaml_semantics_follow_the_first_byte_check() {
    let mut deep = String::new();
    for i in 0..63 {
        deep.push_str(&format!("{}a:\n", "  ".repeat(i)));
    }
    deep.push_str(&format!("{}a: x\n", "  ".repeat(63)));
    assert_eq!(
        check(&[(YAML, deep.as_bytes())]),
        failure(
            "A possible object cycle was detected. This can either be due to a cycle or if the object depth is larger than the maximum allowed depth of 64. Consider using ReferenceHandler.Preserve on JsonSerializerOptions to support cycles. Path: $."
        )
    );
    deep.push('\n');
    assert_eq!(
        check(&[(YAML, deep.as_bytes())]),
        failure(&format!(
            "Structured artifact {YAML} bytes are not canonical."
        ))
    );
    for (same, second) in [(false, b"a"), (true, b"b")] {
        assert!(!crate::policy::source_manifest::structured_fixed_point(
            b"a", same, second
        ));
    }
}
