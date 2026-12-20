use super::*;
use serde_json::json;

fn output(conclusion: Value) -> String {
    let mut bytes = Vec::new();
    display(&json!({"conclusion": conclusion}), &mut bytes).unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn missing_values_and_ordered_nested_data() {
    assert_eq!(
        output(json!({})),
        concat!(
            "lane None branch None base None pr null\n",
            "lean None scribe None mt None gate None door_closed None\n",
            "routing_check: null\nksd: []\n",
        )
    );
    let rendered = output(json!({
        "gate_exits":{"z":[true,false,null,"'","\n"],"a":42},
        "routing_check":{"z":"文","a":"😀"},
        "atoms":[
            {"atom_id":"A","outcome":"deposited","notes":"unused","bind_only":true,
             "clause_matrix":[[],[]],"tautology_check":{"z":"δ","a":true}},
            {"atom_id":"B","outcome":"ejected","mathlib_trail":"a\nb","notes":"unused",
             "known_source_defects":["δ"],"tautology_check":false},
            {"atom_id":"C","outcome":"ejected","mathlib_trail":false,"notes":"selected"}
        ]
    }));
    assert_eq!(rendered, concat!(
        "lane None branch None base None pr null\n",
        "lean None scribe None mt None gate {'z': [True, False, None, \"'\", '\\n'], 'a': 42} door_closed None\n",
        "  A deposited   bind\n",
        "     clause_matrix rows: 2 | tautology_check: {\"z\": \"\\u03b4\", \"a\": true}\n",
        "  B ejected   \n     a\nb\n",
        "     clause_matrix rows: None | tautology_check: None\n",
        "  C ejected   \n     selected\n",
        "     clause_matrix rows: None | tautology_check: None\n",
        "routing_check: {\"z\": \"文\", \"a\": \"😀\"}\nksd: [null, [\"δ\"], null]\n",
    ));
}

#[test]
fn limits_apply_after_escaping() {
    let long = "😀".repeat(401);
    let result = output(json!({"pr":long, "routing_check":long, "atoms":[{
        "atom_id":long, "gid":long, "notes":long, "tautology_check":long,
        "known_source_defects":long
    }]}));
    let lines: Vec<_> = result.lines().collect();
    let escaped = format!("\"{}", "\\ud83d\\ude00".repeat(20));
    assert!(lines[0].ends_with(&format!("pr {}", &escaped[..200])));
    assert_eq!(
        lines[2],
        format!("  {} None  {} ", "😀".repeat(28), "😀".repeat(110))
    );
    assert_eq!(lines[3], format!("     {}", "😀".repeat(240)));
    assert!(lines[4].ends_with(&format!("tautology_check: {}", &escaped[..160])));
    assert_eq!(lines[5], format!("routing_check: \"{}", "😀".repeat(299)));
    assert_eq!(lines[6], format!("ksd: [\"{}", "😀".repeat(398)));
    for width in [28, 110, 160, 200, 240, 300, 400] {
        for length in [width - 1, width, width + 1] {
            assert_eq!(
                prefix(&"文".repeat(length), width),
                "文".repeat(length.min(width))
            );
        }
    }
}

#[test]
fn slice_list_fields_before_printing() {
    let rendered = output(json!({"atoms":[
        {"atom_id":["A","B"],"mathlib_trail":["a","b"],"gid":[1,2]},
        {"atom_id":"X","notes":["x","y"]}
    ]}));
    assert!(rendered.contains("  ['A', 'B'] None  [1, 2] \n     ['a', 'b']\n"));
    assert!(rendered.contains("     ['x', 'y']\n"));
    assert!(rendered.ends_with("ksd: [null, null]\n"));
}

#[test]
fn malformed_shapes_stop_before_the_summary() {
    for atoms in [
        json!(null),
        json!([null]),
        json!([{"atom_id":null}]),
        json!([{"gid":42}]),
    ] {
        let mut bytes = Vec::new();
        assert!(display(&json!({"conclusion":{"atoms":atoms}}), &mut bytes).is_err());
        assert!(!String::from_utf8(bytes).unwrap().contains("routing_check:"));
    }
}

#[test]
fn scalar_and_json_formats_are_distinct() {
    let v = json!([true, null, 1e-6, 1e17, "文\n\u{7f}"]);
    assert_eq!(
        Style::AsciiJson.render(&v),
        r#"[true, null, 1e-06, 1e+17, "\u6587\n\u007f"]"#
    );
    assert_eq!(
        Style::Repr.render(&v),
        r#"[True, None, 1e-06, 1e+17, '文\n\x7f']"#
    );
}
