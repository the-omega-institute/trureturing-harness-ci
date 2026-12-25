use super::*;
use serde_json::{Value, json};
const PATH: &str = "tools/lean-inspector/Example.lean";
const ONE: &[u8] = br#"{"tools/lean-inspector/Example.lean":"YQ=="}"#;

fn file(s: &mut Snapshot, path: &str, bytes: &[u8]) {
    s.files.insert(
        path.into(),
        Entry {
            body: Some(bytes.into()),
            identity: None,
            mode: "100644",
        },
    );
    s.inventory.insert(path.into(), Some("100644".into()));
}

fn registered() -> Snapshot {
    let mut s = Snapshot::default();
    for name in REGISTRATIONS {
        file(&mut s, name, b"ab");
    }
    file(&mut s, BINDING, br#"{"manifest_sha256":"digest"}"#);
    s
}

fn prepared() -> Prepared {
    Prepared {
        revision: "10".repeat(20),
        retired_archive: Some("ab".repeat(32)),
        git_changes_before_release_expansion: Some(IndexMap::from([(PIN.into(), 2)])),
        changes: IndexMap::from([(PIN.into(), 2), (PATH.into(), 2)]),
        retired: Some(vec![PATH.into()]),
    }
}

fn output(code: i32, data: &[u8], error: &[u8]) -> Reply {
    Ok(process::Output {
        code,
        data: data.to_vec(),
        error: error.to_vec(),
    })
}

fn no_call(_: &str, _: &[u8], _: usize) -> Reply {
    panic!("reader must not run")
}

#[test]
fn source_request_distinguishes_visible_tracked_missing_and_changed() {
    let mut s = registered();
    for path in ["regular.lean", "link.lean", "untracked.lean", "opaque.lean"] {
        file(&mut s, path, b"x");
    }
    s.files["link.lean"].mode = "120000";
    s.inventory["untracked.lean"] = None;
    s.files["opaque.lean"].body = None;
    s.inventory
        .insert("gone.lean".into(), Some("100755".into()));
    let mut reader = Reader {
        current: &s,
        content: true,
        run: |command: &str, input: &[u8], limit: usize| {
            assert_eq!(
                (command, limit),
                ("report-dependency-sources", 64 * 1024 * 1024)
            );
            let req: Value = serde_json::from_slice(input).unwrap();
            assert_eq!(req["manifest_sha256"], "digest");
            assert_eq!(req["files"]["lean-report-inputs.json"], "YWI=");
            assert_eq!(req["files"].as_object().unwrap().len(), 3);
            assert_eq!(req["readable"], json!(["regular.lean", "untracked.lean"]));
            assert_eq!(
                req["observed"],
                json!([
                    "regular.lean",
                    "link.lean",
                    "untracked.lean",
                    "opaque.lean",
                    "regular.lean",
                    "link.lean",
                    "opaque.lean",
                    "gone.lean"
                ])
            );
            assert_eq!(req["changed"], json!(["gone.lean"]));
            output(0, ONE, b"nonfatal")
        },
    };
    let extra = reader.read(&["gone.lean"]).unwrap();
    assert_eq!(&*extra[PATH], b"a");
    assert!(!s.files.contains_key(PATH));
}

#[test]
fn unchanged_uses_pre_expansion_git_but_requires_every_supplement_in_final_changes() {
    let s = registered();
    let p = prepared();
    let mut calls = Vec::new();
    let mut reader = Reader {
        current: &s,
        content: true,
        run: |command: &str, input: &[u8], limit: usize| {
            let req: Value = serde_json::from_slice(input).unwrap();
            calls.push(command.to_owned());
            if command == "report-dependency-sources" {
                assert_eq!(req["changed"], json!([PIN]));
                return output(0, ONE, b"");
            }
            assert_eq!((command, limit), ("retired-inspector", 1024));
            assert_eq!(req["archive"], "ab".repeat(32));
            assert_eq!(req["registration"].as_object().unwrap().len(), 4);
            assert_eq!(req["registration"][REGISTRATIONS[1]], json!([97, 98]));
            assert_eq!(req["hashes"][PATH], sha256_hex(b"a"));
            output(0, b"true", b"")
        },
    };
    assert!(reader.unchanged(true, Some(&p), &[]).unwrap().is_empty());
    let sources = reader.unchanged(true, Some(&p), &[PATH.into()]).unwrap();
    assert_eq!(&*sources[PATH], b"a");
    assert_eq!(
        calls,
        [
            "report-dependency-sources",
            "report-dependency-sources",
            "retired-inspector"
        ]
    );
}

#[test]
fn changed_registration_disabled_handoff_or_local_tools_keep_the_original_plan() {
    let mut p = prepared();
    let mut s = registered();
    let skipped = |s: &Snapshot, p: &Prepared, enabled: bool, paths: &[String]| {
        let mut reader = Reader {
            current: s,
            content: true,
            run: no_call,
        };
        assert!(
            reader
                .unchanged(enabled, Some(p), paths)
                .unwrap()
                .is_empty()
        );
    };
    skipped(&s, &p, false, &[]);
    for path in REGISTRATIONS {
        skipped(&s, &p, true, &[path.into()]);
    }
    s.files[BINDING].mode = "100755";
    skipped(&s, &p, true, &[]);
    assert!(registration(&s, BINDING, false, false).is_some());
    s.files[BINDING].mode = "100644";
    s.inventory.insert(PATH.into(), Some("100644".into()));
    skipped(&s, &p, true, &[]);
    s.inventory.shift_remove(PATH);
    p.git_changes_before_release_expansion
        .as_mut()
        .unwrap()
        .insert(PATH.into(), 2);
    skipped(&s, &p, true, &[]);
}

#[test]
fn missing_registration_precedes_manifest_decoding_and_selector_execution() {
    let mut s = registered();
    file(&mut s, BINDING, b"{");
    s.inventory[REGISTRATIONS[3]] = None;
    let mut reader = Reader {
        current: &s,
        content: false,
        run: no_call,
    };
    assert!(reader.read(&[]).unwrap().is_empty());
    reader.content = true;
    assert_eq!(
        reader.read(&[]).unwrap_err(),
        "missing tracked report source registration: lean-report-inputs.json"
    );
    s.inventory[REGISTRATIONS[3]] = Some("100644".into());
    assert_eq!(
        Reader {
            current: &s,
            content: true,
            run: no_call
        }
        .read(&[])
        .unwrap_err(),
        "Expected depth to be zero at the end of the JSON payload. There is an open JSON object or array that should be closed. LineNumber: 0 | BytePositionInLine: 1."
    );
    file(&mut s, PIN, b"lock");
    assert!(
        Reader {
            current: &s,
            content: true,
            run: no_call
        }
        .read(&[])
        .unwrap()
        .is_empty()
    );
}

#[test]
fn binding_literal_reports_the_remaining_input_at_the_first_mismatched_byte() {
    let mut s = registered();
    for (input, expected) in [
        (
            r#"{"manifest_sha256":tru}"#,
            "'tru}' is an invalid JSON literal. Expected the literal 'true'. LineNumber: 0 | BytePositionInLine: 22.",
        ),
        (
            r#"{"manifest_sha256":falSe}"#,
            "'falSe}' is an invalid JSON literal. Expected the literal 'false'. LineNumber: 0 | BytePositionInLine: 22.",
        ),
        (
            r#"{"é":nuX,"x":true}"#,
            "'nuX,\"x\":true}' is an invalid JSON literal. Expected the literal 'null'. LineNumber: 0 | BytePositionInLine: 8.",
        ),
        (
            "{\n\"k\":tr中}",
            "'tr中}' is an invalid JSON literal. Expected the literal 'true'. LineNumber: 1 | BytePositionInLine: 6.",
        ),
        (
            r#"{"manifest_sha256":falseX}"#,
            "'X' is invalid after a value. Expected either ',', '}', or ']'. LineNumber: 0 | BytePositionInLine: 24.",
        ),
    ] {
        file(&mut s, BINDING, input.as_bytes());
        let mut reader = Reader {
            current: &s,
            content: true,
            run: no_call,
        };
        assert_eq!(reader.read(&[]).unwrap_err(), expected, "{input}");
    }
}

#[test]
fn supplement_never_overwrites_a_tracked_local_or_changed_file() {
    let mut s = registered();
    let invalid = format!("invalid supplement to report snapshot: {PATH}");
    assert_eq!(supplement(&s, &[PATH], ONE).unwrap_err(), invalid);
    s.inventory.insert(PATH.into(), Some("120000".into()));
    assert_eq!(supplement(&s, &[], ONE).unwrap_err(), invalid);
    file(&mut s, PATH, b"local");
    s.inventory[PATH] = None;
    assert_eq!(supplement(&s, &[], ONE).unwrap_err(), invalid);
    assert_eq!(s.files[PATH].bytes(), b"local");
    for data in [
        r#"{"a":null}"#,
        r#"{"a":"YQ==","a":"Yg=="}"#,
        r#"{"a":"!"}"#,
        r#"{"a":"/w=="}"#,
        r#"{"X":"","x":""}"#,
        "null",
    ] {
        assert!(supplement(&s, &[], data.as_bytes()).is_err(), "{data}");
    }
    assert!(supplement(&s, &[], b"{}").unwrap().is_empty());
}

#[test]
fn selector_errors_and_refusal_are_distinct_and_can_recover() {
    let p = prepared();
    let s = registered();
    let mut results = [
        output(1, b"bad json", b"first\n"),
        output(0, ONE, b""),
        output(0, b"true", b"second\n"),
        output(0, ONE, b""),
        output(0, b"false", b""),
        output(0, ONE, b""),
        output(0, b"true", b""),
    ]
    .into_iter();
    let mut reader = Reader {
        current: &s,
        content: true,
        run: |_: &str, _: &[u8], _: usize| results.next().unwrap(),
    };
    let mut run = || reader.unchanged(true, Some(&p), &[PATH.into()]);
    assert_eq!(run().unwrap_err(), "report dependency source reader: first");
    assert_eq!(run().unwrap_err(), "retired Inspector: second");
    assert!(run().unwrap().is_empty());
    assert_eq!(&*run().unwrap()[PATH], b"a");
    assert!(results.next().is_none());
}

#[test]
fn strict_dictionary_keeps_decoded_key_identity_and_byte_offsets() {
    let s = Snapshot::default();
    assert_eq!(
        supplement(&s, &[], br#"{"tools/A.lean":"","tools/\u0041.lean":""}"#).unwrap_err(),
        "Duplicate properties not allowed during deserialization."
    );
    assert_eq!(
        supplement(&s, &[], r#"{"tools/例.lean":"!"}"#.as_bytes()).unwrap_err(),
        "The JSON value could not be converted to System.Byte[]. Path: $['tools/例.lean'] | LineNumber: 0 | BytePositionInLine: 21."
    );
    assert_eq!(
        supplement(&s, &[], br#"{"tools/A.lean":[]}"#).unwrap_err(),
        "The JSON value could not be converted to System.Byte[]. Path: $['tools/A.lean'] | LineNumber: 0 | BytePositionInLine: 17."
    );
    assert_eq!(
        &*supplement(&s, &[], br#"{"A":"Y Q== "}"#).unwrap()["A"],
        b"a"
    );
    assert!(supplement(&s, &[], br#"{"A":"YR=="}"#).is_err());
}
