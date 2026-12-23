use super::*;

const A: &str = "Blueprint/Z.scribe.cs";
const B: &str = "Blueprint/B.scribe.cs";
const C: &str = "Blueprint/C.scribe.cs";
const D: &str = "Blueprint/D.scribe.cs";

fn run(
    changes: &[(&str, u8)],
    current: &[(&str, Option<&[u8]>)],
    baseline: &[(&str, Option<&[u8]>)],
    scan: impl FnMut(&str) -> Result<Vec<Vec<u16>>>,
) -> Result<Vec<Finding>> {
    let mut now = Snapshot::default();
    let mut old = Snapshot::default();
    for &(p, b) in current {
        put(&mut now, p, b);
    }
    for &(p, b) in baseline {
        put(&mut old, p, b);
    }
    put(
        &mut now,
        crate::source_entry::materials::ENGINEERING,
        Some(br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":[]}"#),
    );
    let raw = changes.iter().map(|&(p, k)| (p.to_owned(), k)).collect();
    let profile = Profile::evaluate(&raw)?;
    let ctx = DeltaRuleContext::create(
        profile.view(&raw),
        &now,
        &old,
        |_| false,
        Path::new("install/managed"),
    )?;
    ctx.narrative_findings(scan)
}

#[test]
fn pairing_uses_the_correct_snapshot_before_text_decoding() {
    let changes = [(A, 0), (B, 2), (C, 0), (D, 2)];
    let now = [(A, Some(b"\xff".as_slice())), (C, None)];
    let old = [(B, Some(b"\xff".as_slice())), (D, Some(b"".as_slice()))];
    assert!(
        run(&changes, &now, &old, |_| panic!("unique move"))
            .unwrap()
            .is_empty()
    );
    let mut called = false;
    run(&changes, &now, &old[..1], |text| {
        assert_eq!(text, "");
        called = true;
        Ok(vec![])
    })
    .unwrap();
    assert!(called);
    let err = run(&changes, &now, &old[1..], |_| panic!("malformed source")).unwrap_err();
    assert!(err.contains("[FF]"), "{err}");
}

#[test]
fn ambiguous_moves_and_copies_preserve_change_order_and_message_units() {
    let body = Some(b"same".as_slice());
    for (changes, expected) in [
        ([(A, 0), (C, 0), (B, 2), (D, 3)], vec![A, C, D]),
        ([(D, 3), (A, 0), (C, 2), (B, 2)], vec![D, A]),
        ([(A, 0), (B, 2), (D, 3), (C, 1)], vec![D, C]),
    ] {
        let now: Vec<_> = changes
            .iter()
            .filter(|(_, k)| *k != 2)
            .map(|(p, _)| (*p, body))
            .collect();
        let rows = run(&changes, &now, &[(B, body), (C, body)], |source| {
            assert_eq!(source, "same");
            Ok(vec![vec![0xd800], vec![0, 42]])
        })
        .unwrap();
        assert_eq!(rows.len(), 2 * expected.len());
        for (pair, path) in rows.as_chunks::<2>().0.iter().zip(expected) {
            assert_eq!(pair[0].message, Some(vec![0xd800]));
            assert_eq!(pair[1].message, Some(vec![0, 42]));
            for row in pair {
                assert_eq!(row.path, Some(path.encode_utf16().collect()));
                assert_eq!(row.effect, None);
            }
        }
    }
}

#[test]
fn unchanged_files_and_markdown_do_not_scan_and_errors_stop_the_pass() {
    let changes = [("Blueprint/x.md", 1), (A, 1), (D, 1), (C, 1)];
    let now = [
        (B, Some(b"\xff".as_slice())),
        (A, Some(b"first".as_slice())),
        (C, Some(b"last".as_slice())),
    ];
    for fail in [false, true, false] {
        let mut seen = Vec::new();
        let rows = run(&changes, &now, &[], |source| {
            seen.push(source.to_owned());
            if fail {
                return Err("scanner failure".into());
            }
            Ok(vec![])
        });
        if fail {
            assert_eq!(rows.unwrap_err(), "scanner failure");
            assert_eq!(seen, ["first"]);
        } else {
            assert!(rows.unwrap().is_empty());
            assert_eq!(seen, ["first", "last"]);
        }
    }
}
