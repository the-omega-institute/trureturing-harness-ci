use super::*;
use std::fs;

fn parse(bytes: &[u8]) -> Result<ReportBody<'_>> {
    ReportBody::parse_with(bytes, || None)
}

fn rejected(bytes: &[u8]) -> String {
    parse(bytes).unwrap_err()
}

fn body(modules: &str, schema: &str) -> String {
    format!("{{\"modules\": {modules}, \"schema\": \"{schema}\"}}\n")
}

#[test]
fn utf8_and_syntax_precede_canonical_and_fields() {
    assert_eq!(
        rejected(b"]\xff"),
        "Unable to translate bytes [FF] at index 1 from specified code page to Unicode."
    );
    assert_eq!(
        rejected(br#""\uD800\u0041""#),
        "Cannot read invalid UTF-16 JSON text as string. Invalid surrogate value: '0x41'."
    );
    for bad in [
        b"\xef\xbb\xbf{}".as_slice(),
        b"[]{",
        b"[",
        b"01",
        b"",
        b"1.",
        b".1",
        b"1e",
        b"1x",
        b"+1",
    ] {
        assert_eq!(rejected(bad), "Raw Lean report is not valid JSON.");
    }
    for (input, message) in [
        ("{\"modules\":[]}\n", "11: expected 0x20, actual 0x5b"),
        ("{}", "2: expected 0x0a, actual end-of-file"),
        ("{}\n ", "3: expected end-of-file, actual 0x20"),
        (" [1e200]\n", "0: expected 0x5b, actual 0x20"),
        (
            "{\"z\": 1e200, \"a\": [0]}\n",
            "2: expected 0x61, actual 0x7a",
        ),
    ] {
        assert_eq!(
            rejected(input.as_bytes()),
            format!("Raw Lean report bytes are not canonical JSON at byte {message}.")
        );
    }
    assert_eq!(
        rejected(b" {\"a\":1,\"\\u0061\":2}"),
        "JSON object contains duplicate keys."
    );
    assert_eq!(
        rejected(b"[1e200]"),
        "JSON number is outside the exact canonical decimal domain."
    );
}

#[test]
fn canonical_strings_order_and_original_row_spans() {
    let module = r#"{"a": [true, false, null, -1.5, 1e-5], "中": "<&\\\"\t\n", "\uD83D\uDE00": "\u000B", "\uE001": "\u2028"}"#;
    let ordinary = body(&format!("[{module}]"), SCOPED);
    let doc = ReportBody::parse_with(ordinary.as_bytes(), || {
        panic!("ordinary report requested selection")
    })
    .unwrap();
    assert_eq!(doc.modules, [module.as_bytes()]);
    assert!(doc.protected.is_none());
    let too_deep = format!("{}{}\n", "[".repeat(65), "]".repeat(65));
    assert_eq!(
        rejected(too_deep.as_bytes()),
        "Raw Lean report is not valid JSON."
    );
}

#[test]
fn reject_extra_fields_and_unsupported_schemas_without_opening_selection() {
    assert_eq!(rejected(b"[]\n"), "scoped Lean report must be an object.");
    assert_eq!(
        rejected(b"{}\n"),
        "scoped Lean report has unexpected fields."
    );
    assert_eq!(
        rejected(b"{\"modules\": null, \"schema\": null}\n"),
        "Raw Lean report field schema must be a string."
    );
    for schema in ["stratalint-raw-lean-report-v4", FACTS] {
        assert_eq!(
            rejected(body("null", schema).as_bytes()),
            format!("Lean report schema must be {SCOPED}.")
        );
    }
    assert_eq!(
        rejected(body("null", SCOPED).as_bytes()),
        "Raw Lean report field modules must be an array."
    );
}

#[test]
fn selection_errors_precede_modules_and_a_repaired_file_is_reread() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("rows");
    let bad = body("null", FACTS);
    let good = body("[]", FACTS);
    let selected = || Some(path.clone());
    let fail = || ReportBody::parse_with(bad.as_bytes(), selected).unwrap_err();
    assert_eq!(fail(), format!("Could not find file '{}'.", path.display()));
    fs::write(&path, r#"{"schema":"wrong"}"#).unwrap();
    assert_eq!(fail(), "Invalid protected report selection.");
    for (rows, message) in [
        (r#"{"k":"a","k":null}"#, "Missing protected report digest."),
        (
            r#"{"k":"a","\u006b":"b"}"#,
            "An item with the same key has already been added. Key: k",
        ),
        (
            r#"{"k":"a","K":"b"}"#,
            "Raw Lean report field modules must be an array.",
        ),
    ] {
        fs::write(
            &path,
            format!(r#"{{"schema":null,"rows":[],"schema":"{SELECTION}","rows":{rows}}}"#),
        )
        .unwrap();
        assert_eq!(fail(), message);
    }
    let rows = ReportBody::parse_with(good.as_bytes(), selected)
        .unwrap()
        .protected
        .unwrap();
    assert_eq!(rows["k"], "a");
    assert_eq!(rows["K"], "b");
}
