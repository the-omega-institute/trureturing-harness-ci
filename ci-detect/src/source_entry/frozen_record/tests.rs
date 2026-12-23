use super::*;

const PATH: &str = "Golden/Frozen/state/D5/S0/Owner.lean.json";
const KEY: &str = "ns(n0,5:probe)";
const BAD_NAME: &str = "declarations must contain canonical declaration_name_key and report kind";
const ORDER: &str = "declarations must be Ordinal sorted and unique by name key and kind";
const FULL: &str = r#","libraries":[],"axioms":[]"#;

fn wire(rows: &str) -> Vec<u8> {
    format!(
        "{{\"statement_id\":\"sha256:{}\",\"declarations\":[{rows}]}}\n",
        "a".repeat(64)
    )
    .into_bytes()
}

fn row(name: &str, kind: &str, measurements: &str) -> String {
    format!(r#"{{"declaration_name_key":"{name}","kind":"{kind}"{measurements}}}"#)
}

fn measured(name: &str, primary: &str) -> String {
    let b = "b".repeat(64);
    let c = "c".repeat(64);
    format!(
        r#"{primary},"strict_omega":{{"declaration_name_key":"{name}","kind":"theorem","statement_type_address":"sha256:{b}","official_statement_type_address":"sha256:{c}","libraries":["OmegaInit","OmegaMath"],"axioms":[]}}"#
    )
}

fn error(rows: &str, expected: &str) {
    assert_eq!(
        annotation_only(PATH, &wire(""), &wire(rows)).unwrap_err(),
        format!("Frozen state {PATH}: {expected}")
    );
}

#[test]
fn compares_only_the_pin_and_ordered_identity_pairs() {
    let old = wire(&row(KEY, "theorem", ""));
    for data in [
        FULL.to_string(),
        r#","axioms":["propext"]"#.into(),
        measured(KEY, FULL),
    ] {
        let new = wire(&row(KEY, "theorem", &data));
        assert!(annotation_only(PATH, &old, &new).unwrap());
        assert!(annotation_only(PATH, &new, &old).unwrap());
    }
    for rows in [
        "".into(),
        row(KEY, "def", ""),
        row("nn(n0,0)", "theorem", ""),
    ] {
        assert!(!annotation_only(PATH, &old, &wire(&rows)).unwrap());
    }
    let mut changed = old.clone();
    changed[br#"{"statement_id":"sha256:"#.len()] = b'b';
    assert!(!annotation_only(PATH, &old, &changed).unwrap());
}

#[test]
fn old_record_finishes_before_new_and_changed_pin_does_not_skip_validation() {
    assert_eq!(
        annotation_only(PATH, b"{}\n", b"bad").unwrap_err(),
        format!("Frozen state {PATH}: record keys must be exactly {{statement_id, declarations}}")
    );
    let mut changed = wire(&row("n0", "theorem", ""));
    changed[br#"{"statement_id":"sha256:"#.len()] = b'b';
    assert_eq!(
        annotation_only(PATH, &wire(""), &changed).unwrap_err(),
        format!("Frozen state {PATH}: {BAD_NAME}")
    );
    assert!(
        annotation_only(
            PATH,
            &wire(&row(KEY, "theorem", "")),
            &wire(&row(KEY, "theorem", FULL))
        )
        .unwrap()
    );
}

#[test]
fn immediate_strict_errors_precede_outer_semantics_but_identity_pairing_is_late() {
    let bad = row("broken", "def", r#","libraries":["x","x"]"#);
    let later = row(KEY, "theorem", r#","strict_omega":null"#);
    error(
        &format!("{bad},{later}"),
        "strict_omega must contain exactly its six measurement fields",
    );
    error(&format!("{bad},null"), "declaration must be a JSON object");
    error(&row("broken", "theorem", &measured(KEY, FULL)), BAD_NAME);
    error(
        &row(KEY, "theorem", &measured("other", "")),
        "strict_omega requires measured official libraries and axioms",
    );
    error(&row(KEY, "theorem", &measured("other", FULL)), IDENTITY);
    let strict = measured(KEY, FULL).replace("sha256:", "bad:");
    error(
        &row(KEY, "theorem", &strict.replace(r#""OmegaInit""#, "null")),
        "strict_omega libraries must contain strings",
    );
    error(
        &row(KEY, "theorem", &strict),
        "Truth export strict_omega statement_type_address must be exactly 'sha256:' followed by 64 lowercase hex characters.",
    );
}

#[test]
fn sets_and_duplicate_keys_are_checked_before_canonical_bytes() {
    error(
        &row(
            KEY,
            "def",
            r#","axioms":["Classical.choice","Quot.sound","propext"]"#,
        ),
        "axioms must be standard Lean axioms and a full measured set requires libraries",
    );
    error(
        &row(KEY, "def", r#","libraries":["\uE000","\uD800\uDC00"]"#),
        "libraries must be an Ordinal sorted unique array of nonempty strings",
    );
    error(
        &row(KEY, "def", r#","libraries":["\u2000"]"#),
        "libraries must be an Ordinal sorted unique array of nonempty strings",
    );
    error(
        &row(KEY, "def", r#","k\u0069nd":"def""#),
        "declaration has missing, duplicate, or unexpected keys",
    );
    error(
        &row(KEY, "def", r#","libraries":["λ"]"#),
        "record is not in canonical JSON byte form",
    );
    let valid = row(
        KEY,
        "def",
        r#","libraries":["\u0022\u002B\u0060","\u03BB","\uD800\uDC00","\uE000"]"#,
    );
    assert!(!annotation_only(PATH, &wire(""), &wire(&valid)).unwrap());
}

#[test]
fn declaration_order_is_ordinal_and_distinct_by_both_fields() {
    let a = row(KEY, "def", "");
    let b = row(KEY, "theorem", "");
    error(&format!("{a},{a}"), ORDER);
    error(&format!("{b},{a}"), ORDER);
    let rows = KINDS.map(|kind| row(KEY, kind, "")).join(",");
    assert!(!annotation_only(PATH, &wire(""), &wire(&rows)).unwrap());
}

#[test]
fn name_components_use_utf8_sizes_and_unbounded_numeric_text() {
    for valid in [
        "ns(n0,0:)",
        "ns(nn(n0,1),2:λ)",
        "ns(n0,4:😀)",
        "nn(n0,99999999999999999999999999999)",
    ] {
        assert!(name_key(valid).is_some(), "{valid}");
    }
    for invalid in [
        "n0",
        "ns(n0,1:λ)",
        "ns(n0,01:a)",
        "nn(n0,01)",
        "ns(n0,2147483648:)",
        "nn(n0,0)x",
    ] {
        assert!(name_key(invalid).is_none(), "{invalid}");
    }
    for n in [256, 257] {
        assert_eq!(
            name_key(&format!("{}n0{}", "nn(".repeat(n), ",0)".repeat(n))).is_some(),
            n == 256
        );
    }
}

#[test]
fn pin_regex_accepts_one_escaped_lf_but_strict_address_does_not() {
    let pin = "a".repeat(64);
    let old = wire("");
    let new = String::from_utf8(old.clone())
        .unwrap()
        .replace(&pin, &format!("{pin}\\n"));
    assert!(!annotation_only(PATH, &old, new.as_bytes()).unwrap());
    let hash = "b".repeat(64);
    let strict = measured(KEY, FULL).replace(&hash, &format!("{hash}\\n"));
    error(
        &row(KEY, "theorem", &strict),
        "Truth export strict_omega statement_type_address must be exactly 'sha256:' followed by 64 lowercase hex characters.",
    );
}

#[test]
fn syntax_precedes_selected_property_names_and_text() {
    let check = |text: &str| {
        let bytes = format!("{text}\n");
        annotation_only(PATH, &wire(""), bytes.as_bytes()).unwrap_err()
    };
    assert_eq!(
        check(r#"{"\ud800":0,"x":}"#),
        format!(
            "Frozen state {PATH}: '}}' is an invalid start of a value. LineNumber: 0 | BytePositionInLine: 16."
        )
    );
    assert_eq!(
        check(r#"{"bad":{"\ud800":1}}"#),
        format!("Frozen state {PATH}: record keys must be exactly {{statement_id, declarations}}")
    );
    assert_eq!(
        check(r#"{"statement_id":"x","declarations":[{"\udfff":1}]}"#),
        format!(
            "Frozen state {PATH}: statement_id must be sha256 followed by 64 lowercase hexadecimal digits"
        )
    );
    assert_eq!(
        check(r#"{"\udfff":1}"#),
        "Cannot read invalid UTF-16 JSON text as string. Invalid surrogate value: '0xDFFF'."
    );
    assert_eq!(
        check(r#"{"statement_id":"\ud800\u1111","declarations":[]}"#),
        "Cannot read invalid UTF-16 JSON text as string. Invalid surrogate value: '0x1111'."
    );
    assert_eq!(
        check(r#"{"\ud800":1}"#),
        "Cannot read incomplete UTF-16 JSON text as string with missing low surrogate."
    );
}

#[test]
fn path_bom_encoding_and_single_line_are_checked_in_order() {
    let good = wire("");
    let bad = b"\xef\xbb\xbf\xff";
    let lower = "Golden/Frozen/state/D5/S0/lower.lean.json";
    assert_eq!(
        annotation_only(lower, bad, &good).unwrap_err(),
        format!(
            "Frozen state {lower}: path must encode exactly one canonical repository Lean module"
        )
    );
    assert_eq!(
        annotation_only(PATH, bad, &good).unwrap_err(),
        format!("Frozen state {PATH}: UTF-8 BOM is forbidden")
    );
    assert_eq!(
        annotation_only(PATH, b"\xff", &good).unwrap_err(),
        format!(
            "Frozen state {PATH}: Unable to translate bytes [FF] at index 0 from specified code page to Unicode."
        )
    );
    for bad in [b"\n".as_slice(), b"{}", b"{}\r\n", b"{}\n\n"] {
        assert_eq!(
            annotation_only(PATH, bad, &good).unwrap_err(),
            format!(
                "Frozen state {PATH}: record must be one JSON line terminated by exactly one LF"
            )
        );
    }
}
