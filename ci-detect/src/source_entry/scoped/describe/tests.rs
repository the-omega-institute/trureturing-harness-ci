use super::*;

fn text(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

fn row<'a>(node: &'a [u16], kind: &'a [u16]) -> DescribeLatexRecord<'a> {
    DescribeLatexRecord {
        node_id: node,
        definition_path: &[65, 0, 0xdc00],
        kind: Some(kind),
        has_valid_latex: false,
        formula_provenance: None,
        projection_failure_reason: None,
    }
}

#[test]
fn emitted_record_borrows_exact_units_and_keeps_empty_projection_failure() {
    let mut emission = ScribeEmission {
        node_id: vec![0xd800, 0, 0xdc00],
        definition_path: vec![65, 0xdc00],
        kind: Some(text("lemma")),
        has_valid_latex: true,
        formula_provenance: Some(vec![]),
        projection_failure_reason: Some(vec![]),
    };
    let r = emission.record();
    assert_eq!(r.node_id, [0xd800, 0, 0xdc00]);
    assert_eq!(r.definition_path, [65, 0xdc00]);
    assert_eq!(r.kind, Some(text("lemma").as_slice()));
    assert!(r.has_valid_latex);
    assert_eq!(r.formula_provenance, Some([].as_slice()));
    assert_eq!(r.projection_failure_reason, Some([].as_slice()));
    assert!(describe_latex(Some(&[r])).unwrap().is_empty());
    emission.projection_failure_reason = None;
    assert_eq!(describe_latex(Some(&[emission.record()])).unwrap().len(), 1);
}

#[test]
fn no_capability_and_a_verified_empty_array_are_both_silent() {
    assert!(describe_latex(None).unwrap().is_empty());
    assert!(describe_latex(Some(&[])).unwrap().is_empty());
}

#[test]
fn required_kinds_are_exact_and_independent_of_latex_validity() {
    for kind in [
        "theorem",
        "lemma",
        "proposition",
        "Theorem",
        "lemma ",
        "lemma\0",
        "definition",
        "example",
        "remark",
        "\u{200b}",
    ] {
        let name = text(kind);
        for valid in [false, true] {
            let mut r = row(&[], &name);
            r.has_valid_latex = valid;
            let out = describe_latex(Some(&[r])).unwrap();
            assert_eq!(
                out.len(),
                usize::from(matches!(kind, "theorem" | "lemma" | "proposition"))
            );
        }
    }
}

#[test]
fn empty_failure_is_present_but_missing_origin_is_hand_authored() {
    let kind = text("lemma");
    for (origin, blocked) in [
        (None, true),
        (Some("lean-derived"), false),
        (Some("Lean-derived"), true),
        (Some("lean-derived\0"), true),
        (Some(""), true),
    ] {
        let value = origin.map(text);
        for failure in [None, Some(""), Some("missing")] {
            let reason = failure.map(text);
            let mut r = row(&[], &kind);
            r.formula_provenance = value.as_deref();
            r.projection_failure_reason = reason.as_deref();
            assert_eq!(
                describe_latex(Some(&[r])).unwrap().len(),
                usize::from(blocked && failure.is_none())
            );
        }
    }
}

#[test]
fn the_consumer_keeps_order_duplicates_and_raw_utf16_units() {
    let kind = text("proposition");
    let first = [0xd800, 0, 0xdc00];
    let second = [65];
    let rows = [row(&first, &kind), row(&second, &kind), row(&first, &kind)];
    let got = describe_latex(Some(&rows)).unwrap();
    assert_eq!(got.len(), rows.len());
    for (finding, input) in got.iter().zip(&rows) {
        let mut expected = text("theorem-class Describe ");
        expected.extend_from_slice(input.node_id);
        expected.extend(text(" is projectable and its formula must be Lean-derived"));
        assert_eq!(finding.path.as_deref(), Some(input.definition_path));
        assert_eq!(finding.message.as_deref(), Some(expected.as_slice()));
        assert_eq!(finding.effect, Some(1));
    }
}

#[test]
fn invalid_kind_precedes_suppression_and_discards_the_partial_result() {
    let theorem = text("theorem");
    let mut a = row(&[], &theorem);
    a.kind = None;
    a.projection_failure_reason = Some(&[]);
    let space = text("\u{85}\u{a0}\u{2000}\u{3000}");
    let mut b = row(&[], &space);
    let derived = text("lean-derived");
    b.formula_provenance = Some(&derived);
    let mut bad = [row(&[], &theorem), a, b];
    assert_eq!(
        describe_latex(Some(&bad)).unwrap_err(),
        "Value cannot be null. (Parameter 'kind')"
    );
    bad.swap(1, 2);
    assert_eq!(
        describe_latex(Some(&bad)).unwrap_err(),
        "The value cannot be an empty string or composed entirely of whitespace. (Parameter 'kind')"
    );
    assert_eq!(describe_latex(Some(&bad[..1])).unwrap().len(), 1);
}
