use super::*;
use crate::source_entry::{git::PIN, materials::ENGINEERING};

const QUERIES: &str = "Library/queries.yaml";
const D5: &str = "D5/X_Frontier/New.lean";
const PRIORITY: &[u8] = &[
    22, 23, 2, 12, 31, 26, 6, 25, 4, 10, 11, 21, 28, 15, 19, 8, 20, 1, 17, 3, 30, 32, 34,
];

fn fixture(paths: &[(&str, u8)], queries: Option<&[u8]>, run: impl FnOnce(&DeltaRuleContext<'_>)) {
    let mut current = Snapshot::default();
    let mut base = Snapshot::default();
    let mut changes = IndexMap::new();
    for &(path, kind) in paths {
        changes.insert(path.to_owned(), kind);
        if kind != 2 {
            put(&mut current, path, Some(b"now"));
        }
        if kind != 0 {
            put(
                &mut base,
                path,
                Some(if kind == 3 { b"now" } else { b"old" }),
            );
        }
    }
    put(&mut current, ENGINEERING, Some(br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":["Meta/tools-release.json"]}"#));
    put(&mut current, PIN, Some(b"physical"));
    if let Some(bytes) = queries {
        put(&mut current, QUERIES, Some(bytes));
    }
    let profile = Profile::evaluate(&changes).unwrap();
    let ctx = DeltaRuleContext::create(
        profile.view(&changes),
        &current,
        &base,
        |_| true,
        Path::new("install/managed"),
    )
    .unwrap();
    run(&ctx);
}

fn selected(ctx: &DeltaRuleContext<'_>) -> Vec<u8> {
    let mut active = Vec::new();
    let mut executed = Vec::new();
    ctx.visit_rules(|id, rule| {
        active.push(id);
        if let Some(rule) = rule {
            assert_eq!(rule as u8, id);
            executed.push(id);
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(active, PRIORITY);
    executed
}

#[test]
fn delta_uses_the_installed_active_order_and_skips_current_only_rules() {
    fixture(&[], None, |ctx| assert!(selected(ctx).is_empty()));
    for (path, expected) in [
        ("docs/develop/file.txt", &[][..]),
        ("notes", &[3]),
        ("Reg/lakefile.toml", &[1, 3]),
        ("Trureturing.lean", &[28, 1, 17, 3]),
        ("Reg/M.lean", &[31, 1, 3]),
        ("D5/X_Frontier/HeartsAuthorizations.md", &[8, 3]),
        ("Golden/Frozen/state/bad", &[31, 8]),
        ("Blueprint/.md", &[25]),
        ("Blueprint/.scribe.cs", &[22, 25, 3, 32]),
        ("Other.scribe.cs", &[22, 3]),
        ("Library/queries.yaml", &[17, 3]),
        (".github/other", &[3, 30]),
        ("tools/tests/fixture", &[22, 3]),
        ("tools/scripts/workflow/entry", &[22, 8, 1, 17, 3, 30]),
        (".github/workflows/entry", &[22, 8, 1, 17, 3, 30]),
        ("lake-manifest.json", &[22, 8, 1, 17]),
        ("lean-report-inputs.json", &[8, 1, 17, 3]),
        (PIN, &[3]),
    ] {
        fixture(&[(path, 0)], None, |ctx| {
            assert_eq!(selected(ctx), expected, "{path}");
        });
    }
}

#[test]
fn copies_deletions_and_new_modules_have_independent_predicates() {
    for (kind, expected) in [
        (3, &[8, 1, 17, 3][..]),
        (2, &[8, 1, 17, 3]),
        (1, &[31, 28, 8, 1, 17, 3]),
        (0, &[31, 28, 8, 1, 17, 3, 34]),
    ] {
        fixture(&[(D5, kind)], None, |ctx| {
            assert_eq!(selected(ctx), expected)
        });
    }
    fixture(
        &[
            ("Blueprint/Book.scribe.cs", 2),
            ("Reg/M.lean", 3),
            ("tools/tests/path", 3),
        ],
        None,
        |ctx| {
            assert_eq!(selected(ctx), [22, 25, 1, 3, 32]);
        },
    );
}

#[test]
fn literature_reads_only_exact_source_paths_and_canonical_targets() {
    let path = "Library/notes/alpha.md";
    for (queries, hit) in [
        ("queries:\n  - source_path: Library/notes/alpha.md", true),
        ("queries:\n  - target_gid: D5/L/alpha", true),
        ("queries:\n  - source_path: Library/notes/Alpha.md", false),
        ("queries:\n  - target_gid: D5/L/notes/alpha", false),
        (
            "queries:\n  - source_path: Library/notes/alpha.md\n    source_path: other",
            false,
        ),
        ("queries:\n  - not-a-map", false),
        ("queries: unknown", false),
    ] {
        fixture(&[(path, 3)], Some(queries.as_bytes()), |ctx| {
            assert_eq!(selected(ctx).contains(&17), hit, "{queries}");
        });
    }
}

#[test]
fn implementation_bypasses_ten_predicates_but_preserves_module_state() {
    // Invalid bytes here isolate the reader. Git would fail during snapshot decoding.
    for (kind, new) in [(0, true), (3, false)] {
        fixture(&[(ENGINEERING, 3), (D5, kind)], Some(b"\xff"), |ctx| {
            let mut expected = vec![22, 31, 25, 28, 8, 1, 17, 3, 30, 32];
            if new {
                expected.push(34);
            }
            assert_eq!(selected(ctx), expected);
        });
    }
    fixture(&[(QUERIES, 1)], Some(b"\xff"), |ctx| {
        assert_eq!(selected(ctx), [17, 3])
    });
}

#[test]
fn a_body_failure_precedes_later_applicability_and_preserves_replay() {
    fixture(&[("tools/tests/changed", 1)], Some(b"\xff"), |ctx| {
        for fail in [true, false, true] {
            let mut visits = Vec::new();
            let error = ctx
                .visit_rules(|id, rule| {
                    visits.push(id);
                    if fail && rule == Some(DeltaRule::Bootstrap) {
                        return Err("earlier body".into());
                    }
                    Ok(())
                })
                .unwrap_err();
            if fail {
                assert_eq!(error, "earlier body");
                assert_eq!(visits, [22]);
            } else {
                assert_eq!(
                    error,
                    "Repository file must be strict UTF-8: Library/queries.yaml."
                );
                assert_eq!(visits, &PRIORITY[..18]);
            }
        }
    });
}
