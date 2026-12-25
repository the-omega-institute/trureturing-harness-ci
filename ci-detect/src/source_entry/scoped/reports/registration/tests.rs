use super::*;

fn registered(text: &str, paths: &[&str]) -> Result<HashSet<String>> {
    let mut files = IndexMap::from([(MANIFEST, Some(text.as_bytes()))]);
    files.extend(paths.iter().map(|&p| (p, Some(b"".as_slice()))));
    select(&files)
}

fn reject(text: &str) -> String {
    registered(text, &[]).unwrap_err()
}

#[test]
fn absence_is_distinct_from_an_unread_or_invalid_manifest() {
    assert!(select(&IndexMap::new()).unwrap().is_empty());
    for text in [
        r#"{"unrelated":1e500}"#,
        r#"{"dependencySources":null}"#,
        r#"{"dependency_sources":{"include":[],"exclude":[]}}"#,
    ] {
        assert!(registered(text, &["Lib/X.lean"]).unwrap().is_empty());
    }
    assert_eq!(select(&[(MANIFEST, None)].into()).unwrap_err(), reject(""));
    assert_eq!(
        reject(""),
        "invalid lean-report-inputs.json dependency_sources: The input does not contain any JSON tokens. Expected the input to start with a valid JSON token, when isFinalBlock is true. Path: $ | LineNumber: 0 | BytePositionInLine: 0."
    );
    assert_eq!(
        select(&[(MANIFEST, Some(b"\xff".as_slice()))].into()).unwrap_err(),
        "Repository file must be strict UTF-8: lean-report-inputs.json."
    );
    assert_eq!(
        reject("[]"),
        "invalid lean-report-inputs.json dependency_sources: The requested operation requires an element of type 'Object', but the target element has type 'Array'."
    );
    assert_eq!(
        reject("\u{feff}{}"),
        "invalid lean-report-inputs.json dependency_sources: '0xEF' is an invalid start of a value. Path: $ | LineNumber: 0 | BytePositionInLine: 0."
    );
}

#[test]
fn selection_unions_overlaps_after_excluding_and_honors_exact_case() {
    let manifest = r#"{"other":0,"dependency\u005fsources":{
        "include":[{"pattern":"tools/**/*.lean","optional":false},
                   {"optional":false,"pattern":"tools/Core.lean"},
                   {"pattern":"Excluded/**","optional":true}],
        "exclude":["Excluded/**","**/Skip.lean"]}}"#;
    let paths = [
        "tools/Core.lean",
        "tools/api/Ω.lean",
        "tools/api/Skip.lean",
        "Tools/Core.lean",
        "Excluded/X.txt",
        "tools/api/Core.LEAN",
    ];
    assert_eq!(
        registered(manifest, &paths).unwrap(),
        ["tools/Core.lean".to_owned(), "tools/api/Ω.lean".to_owned()].into(),
    );
    assert_eq!(
        registered(&manifest.replace("true", "false"), &paths).unwrap_err(),
        "required dependency_sources registration has no files: Excluded/**"
    );
}

#[test]
fn inventory_only_dependencies_fail_only_when_visited() {
    let manifest = br#"{"dependency_sources":{"include":[{"pattern":"tools/**","optional":false}],"exclude":[]}}"#;
    let path = "tools/lean-inspector/Bridge.lean";
    let mut files = IndexMap::from([(MANIFEST, Some(manifest.as_slice())), (path, None)]);
    assert_eq!(select(&files).unwrap(), [path.to_owned()].into());
    let roots = ["D5.Main".to_owned()];
    files.insert("D5/Main.lean", Some(b""));
    assert!(super::super::ReportScope::create(files.clone(), &roots).is_ok());
    files.insert("D5/Main.lean", Some(b"import Bridge\n"));
    assert_eq!(
        super::super::ReportScope::create(files, &roots)
            .err()
            .unwrap(),
        "scoped Lean report source bytes are unavailable: tools/lean-inspector/Bridge.lean"
    );
}

#[test]
fn document_validation_rejects_nested_and_escaped_duplicate_keys() {
    for (text, key) in [
        (r#"{"other":[{"a":1,"\u0061":2}]}"#, "a"),
        (
            r#"{"dependency_sources":null,"dependency_sources":0}"#,
            "dependency_sour...",
        ),
        (
            r#"{"dependency_sources":{"include":false,"include":[]}}"#,
            "include",
        ),
        (
            r#"{"dependency_sources":{"include":[{"opti\u006fnal":true,"optional":false}]}}"#,
            "optional",
        ),
    ] {
        assert_eq!(
            reject(text),
            format!(
                "invalid lean-report-inputs.json dependency_sources: Duplicate property '{key}' encountered during deserialization."
            )
        );
    }
    assert_eq!(
        reject(r#"{"dependency_sources":{"include":1,"exclude":[]},}"#),
        "invalid lean-report-inputs.json dependency_sources: The JSON object contains a trailing comma at the end which is not supported in this mode. Change the reader options. Path: $ | LineNumber: 0 | BytePositionInLine: 49."
    );
}

#[test]
fn typed_errors_count_from_the_path_set_and_follow_input_order() {
    for (text, detail) in [
        (
            r#"{"前":"😀","dependency_sources":{"include":9}}"#,
            "The JSON value could not be converted to StrataLint.Engine.LeanReportDependencySources+Include[]. Path: $.include | LineNumber: 0 | BytePositionInLine: 12.",
        ),
        (
            r#"{"dependency_sources":{"include":[{"pattern":3,"optional":false}],"exclude":[]}}"#,
            "The JSON value could not be converted to StrataLint.Engine.LeanReportDependencySources+Include. Path: $.include[0].pattern | LineNumber: 0 | BytePositionInLine: 24.",
        ),
        (
            r#"{"dependency_sources":{"include":[],"exclude":["\ud800"]}}"#,
            "The JSON value could not be converted to System.String. Path: $.exclude[0] | LineNumber: 0 | BytePositionInLine: 33.",
        ),
        (
            r#"{"dependency_sources":{"\udc00":[]}}"#,
            "The JSON value could not be converted to System.Text.Json.JsonElement. Path: $ | LineNumber: 0 | BytePositionInLine: 36.",
        ),
        (
            r#"{"dependency_sources":{"include":[{"pattern":"Missing.lean","optional":false},false],"exclude":[]}}"#,
            "The JSON value could not be converted to StrataLint.Engine.LeanReportDependencySources+Include. Path: $.include[1] | LineNumber: 0 | BytePositionInLine: 61.",
        ),
        (
            r#"{"dependency_sources":{"include":[],"exclude":[true],"extra":1}}"#,
            "The JSON value could not be converted to System.String. Path: $.exclude[0] | LineNumber: 0 | BytePositionInLine: 29.",
        ),
    ] {
        assert_eq!(
            reject(text),
            format!("invalid lean-report-inputs.json dependency_sources: {detail}")
        );
    }
}

#[test]
fn required_constructor_arguments_are_case_sensitive_and_unknown_keys_fail() {
    assert_eq!(
        reject(r#"{"dependency_sources":{}}"#),
        "invalid lean-report-inputs.json dependency_sources: JSON deserialization for type 'StrataLint.Engine.LeanReportDependencySources+PathSet' was missing required properties including: 'include', 'exclude'."
    );
    assert_eq!(
        reject(r#"{"dependency_sources":{"include":[{"pattern":"?"}],"exclude":[]}}"#),
        "invalid lean-report-inputs.json dependency_sources: JSON deserialization for type 'StrataLint.Engine.LeanReportDependencySources+Include' was missing required properties including: 'optional'."
    );
    assert_eq!(
        reject(r#"{"dependency_sources":{"Include":[],"exclude":[]}}"#),
        "invalid lean-report-inputs.json dependency_sources: The JSON property 'Include' could not be mapped to any .NET member contained in type 'StrataLint.Engine.LeanReportDependencySources+PathSet'."
    );
    assert_eq!(
        reject(
            r#"{"dependency_sources":{"include":[{"optional":false,"pattern":"?","extra":1}],"exclude":[]}}"#
        ),
        "invalid lean-report-inputs.json dependency_sources: The JSON property 'extra' could not be mapped to any .NET member contained in type 'StrataLint.Engine.LeanReportDependencySources+Include'."
    );
}

#[test]
fn nulls_are_rejected_at_their_original_stage() {
    for text in [
        r#"{"dependency_sources":null}"#,
        r#"{"dependency_sources":{"include":null,"exclude":["?"]}}"#,
        r#"{"dependency_sources":{"include":[null],"exclude":null}}"#,
    ] {
        assert_eq!(reject(text), "invalid dependency_sources path set");
    }
    assert_eq!(
        reject(r#"{"dependency_sources":{"include":[null],"exclude":[]}}"#),
        "invalid dependency_sources include"
    );
    for text in [
        r#"{"dependency_sources":{"include":[null],"exclude":[null]}}"#,
        r#"{"dependency_sources":{"include":[{"pattern":null,"optional":true}],"exclude":[]}}"#,
    ] {
        assert_eq!(
            reject(text),
            "invalid lean-report-inputs.json dependency_sources: unsafe FILEMAP pattern: "
        );
    }
}

#[test]
fn exclusions_precede_includes_and_each_include_finishes_before_the_next() {
    let text = r#"{"dependency_sources":{"include":[{"pattern":"tools/*","optional":false},{"pattern":"?","optional":true}],"exclude":[]}}"#;
    assert_eq!(
        reject(&text.replace("[]", r#"["../bad","?"]"#)),
        "invalid lean-report-inputs.json dependency_sources: unsafe FILEMAP pattern: ../bad"
    );
    assert_eq!(
        registered(text, &["tools/nested/A.lean"]).unwrap_err(),
        "required dependency_sources registration has no files: tools/*"
    );
    assert_eq!(
        registered(text, &["tools/A.LEAN"]).unwrap_err(),
        "dependency_sources must contain readable Lean source: tools/A.LEAN"
    );
    assert_eq!(
        registered(text, &["tools/A.lean"]).unwrap_err(),
        "invalid lean-report-inputs.json dependency_sources: unsafe FILEMAP pattern: ?"
    );
}

#[test]
fn optional_registration_reports_the_first_invalid_match_in_snapshot_order() {
    let text = r#"{"dependency_sources":{"include":[{"pattern":"lib/**","optional":true}],"exclude":["lib/skip.txt"]}}"#;
    let paths = ["lib/skip.txt", "lib/B.lean", "lib/Z.txt", "lib/A.txt"];
    assert_eq!(
        registered(text, &paths).unwrap_err(),
        "dependency_sources must contain readable Lean source: lib/Z.txt"
    );
    assert_eq!(
        registered(text, &paths[..2]).unwrap(),
        ["lib/B.lean".to_owned()].into()
    );
    assert!(registered(text, &paths[..1]).unwrap().is_empty());
}
