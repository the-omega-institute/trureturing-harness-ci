use super::*;
use crate::source_entry::{scoped::bootstrap::Profile, snapshot::Entry};

const OWNER: &str = "D5/Topic_A.lean";
const PIN: &str = "Golden/Frozen/state/D5/Topic_A.lean.json";
const REG: &str = "Reg/D5/Topic_A.lean";

fn snapshot(files: &[(&str, &[u8])]) -> Snapshot {
    let mut result = Snapshot::default();
    for &(path, bytes) in files {
        result.files.insert(
            path.to_owned(),
            Entry {
                body: Some(bytes.into()),
                identity: None,
                mode: "100644",
            },
        );
    }
    result
}

fn check(
    now: &Snapshot,
    old: &Snapshot,
    raw: &[(&str, u8)],
    run: impl FnOnce(&DeltaRuleContext<'_>),
) {
    let changes = raw.iter().map(|&(p, k)| (p.to_owned(), k)).collect();
    let profile = Profile::evaluate(&changes).unwrap();
    let ctx = DeltaRuleContext {
        current: now,
        baseline: old,
        delta: profile.view(&changes),
        registered: Default::default(),
        implementation_changed: false,
    };
    run(&ctx);
}

fn text(anchors: &str, utility: Option<&str>) -> String {
    let line = utility
        .map(|u| format!("   utility: {u}\n"))
        .unwrap_or_default();
    format!(
        "/- GID: owner\n   generality: G\n   mirror-B: none\n   mirror-E: none\n   anchors: [{anchors}]\n{line}   digest: x -/\n"
    )
}

#[test]
fn producer_and_selection_have_distinct_scopes() {
    let old = snapshot(&[(PIN, b"bad"), (OWNER, b"old"), (REG, b"old")]);
    for path in [OWNER, REG] {
        let now = snapshot(&[(path, b"changed")]);
        check(&now, &old, &[(path, 1)], |ctx| {
            assert!(changed_producers(ctx));
            assert!(!test_path(ctx, path, false).unwrap());
            assert_eq!(affected(ctx), Ok(true));
        });
        check(&old, &old, &[(path, 3)], |ctx| {
            assert_eq!(affected(ctx), Ok(false))
        });
        check(&Snapshot::default(), &old, &[(path, 2)], |ctx| {
            assert_eq!(affected(ctx), Ok(false))
        });
    }
    for path in [
        "reg/X.lean",
        "Reg/X.Lean",
        "Trureturing.lean",
        "D5X/Test.lean",
    ] {
        check(&snapshot(&[(path, b"")]), &old, &[(path, 0)], |ctx| {
            assert_eq!(affected(ctx), Ok(false))
        });
    }
}

#[test]
fn only_a_present_d5_owner_is_a_first_pin_producer() {
    for (path, has_owner, producer, selected) in [
        (PIN, true, true, true),
        (PIN, false, false, true),
        (
            "Golden/Frozen/state/Reg/D5/Topic_A.lean.json",
            true,
            false,
            true,
        ),
        ("Golden/Frozen/state/invalid", true, false, true),
        ("Golden/Frozen/stateful/invalid", true, false, false),
    ] {
        let mut now = snapshot(&[(path, b"not JSON"), (OWNER, b""), (REG, b"")]);
        if !has_owner {
            now.files.shift_remove(OWNER);
        }
        check(&now, &Snapshot::default(), &[(path, 0)], |ctx| {
            assert_eq!(changed_producers(ctx), producer);
            assert_eq!(test_path(ctx, path, false), Ok(selected));
            assert_eq!(affected(ctx), Ok(selected));
        });
        check(&now, &snapshot(&[(path, b"old")]), &[(path, 1)], |ctx| {
            assert_eq!(affected(ctx), Ok(false))
        });
    }
}

#[test]
fn changed_bytes_and_header_passes_keep_their_order() {
    let path = "D5/_Bad.lean";
    let state = "Golden/Frozen/state/D5/_Bad.lean.json";
    let now = snapshot(&[(OWNER, b"a"), (path, b"b")]);
    let old = snapshot(&[(OWNER, b"a"), (PIN, b""), (path, b"a"), (state, b"")]);
    check(&now, &old, &[(OWNER, 3), (path, 1)], |ctx| {
        assert!(!test_path(ctx, OWNER, false).unwrap());
        assert!(test_path(ctx, path, false).unwrap());
        assert!(!test_path(ctx, path, true).unwrap());
    });
    let mut unread = snapshot(&[(OWNER, b"")]);
    unread.files[OWNER].body = None;
    check(&unread, &snapshot(&[(OWNER, b"")]), &[(OWNER, 3)], |ctx| {
        assert_eq!(affected(ctx), Ok(false))
    });
}

#[test]
fn header_compares_validity_and_raw_utility_including_absent_and_empty() {
    let legacy = text("", None);
    let empty = text("", Some(""));
    let header = text("free", Some("unparsed 😸"));
    assert_eq!(read(legacy.as_bytes(), false), Ok(Some(None)));
    assert_eq!(read(empty.as_bytes(), false), Ok(Some(Some(""))));
    assert_eq!(
        read(header.as_bytes(), false),
        Ok(Some(Some("unparsed 😸")))
    );
    assert_eq!(
        read(
            header.replace("digest: x", "digest: \t\u{3000}").as_bytes(),
            false
        ),
        Ok(None)
    );
    assert_eq!(
        read(header.replace("utility: ", "utility:").as_bytes(), false),
        Ok(None)
    );
    assert_eq!(
        read(
            header.replace("digest: x", "digest: x -/ y").as_bytes(),
            false
        ),
        Ok(Some(Some("unparsed 😸")))
    );
    let now = snapshot(&[(OWNER, legacy.as_bytes())]);
    let old = snapshot(&[(OWNER, empty.as_bytes()), (PIN, b"{}")]);
    check(&now, &old, &[(OWNER, 1)], |ctx| {
        assert_eq!(test_path(ctx, OWNER, true), Ok(true))
    });
    assert_eq!(changed_header(&Snapshot::default(), &old, OWNER), Ok(false));
}

#[test]
fn wrapped_anchors_are_only_a_protected_fallback_after_a_valid_candidate() {
    let current = text("", Some("u"));
    let now = snapshot(&[(OWNER, current.as_bytes())]);
    for (anchors, valid) in [
        (
            "lit/test2024a,\n  lake/module/A.B,\n\tmathlib/decl/_A._b",
            true,
        ),
        ("mathlib/module/A.B,\n  ,", true),
        (",\n  ", true),
        ("lit/Test2024a,\n  lake/module/A.B", false),
        ("lake/module/A,\n  mathlib/decl/A.b", false),
        ("lit/key2024a,\nlake/module/A.B", false),
        ("bad,\n  mathlib/module/A.B", false),
    ] {
        let prev = text(anchors, Some("u"));
        let old = snapshot(&[(OWNER, prev.as_bytes())]);
        assert_eq!(read(prev.as_bytes(), false), Ok(None));
        assert_eq!(changed_header(&now, &old, OWNER), Ok(!valid));
        assert_eq!(
            changed_header(&snapshot(&[(OWNER, b"bad")]), &old, OWNER),
            Ok(false)
        );
    }
}

#[test]
fn earlier_hits_delay_header_faults_and_a_fresh_call_recovers() {
    // These invalid bodies isolate the reader. Snapshot::decode rejects them earlier on Git inputs.
    let bad = snapshot(&[
        (OWNER, b"\xff"),
        (PIN, b""),
        (REG, b"now"),
        ("Golden/Frozen/state/bad", b""),
    ]);
    let old = snapshot(&[(OWNER, b"\xff"), (PIN, b"")]);
    check(&bad, &old, &[(OWNER, 3), (REG, 0)], |ctx| {
        assert_eq!(affected(ctx), Ok(true))
    });
    check(
        &bad,
        &old,
        &[(OWNER, 3), ("Golden/Frozen/state/bad", 0)],
        |ctx| assert_eq!(affected(ctx), Ok(true)),
    );
    check(&bad, &old, &[(OWNER, 3)], |ctx| {
        assert_eq!(
            affected(ctx).unwrap_err(),
            "Unable to translate bytes [FF] at index 0 from specified code page to Unicode."
        );
    });
    let good = snapshot(&[(OWNER, b"valid UTF-8"), (PIN, b"")]);
    check(&good, &good, &[(OWNER, 3)], |ctx| {
        assert_eq!(affected(ctx), Ok(false))
    });
}

#[test]
fn protected_header_prefix_stops_at_six_or_seven_complete_lines() {
    for utility in [None, Some("u")] {
        let mut source = text("", utility).into_bytes();
        let end = source.len();
        source.extend_from_slice(b"\xff");
        assert_eq!(ordinary_prefix(&source).len(), end);
        assert_eq!(read(&source, true), Ok(Some(utility)));
        let digest = source.iter().rposition(|&b| b == b'x').unwrap();
        source[digest] = 0xff;
        assert_eq!(
            read(&source, false).unwrap_err(),
            format!(
                "Unable to translate bytes [FF] at index {digest} from specified code page to Unicode."
            )
        );
    }
}

#[test]
fn first_header_error_follows_raw_order_even_for_copy_sources() {
    let second = "D5/Z.lean";
    let pin = "Golden/Frozen/state/D5/Z.lean.json";
    let bad = snapshot(&[(OWNER, b"\xff"), (PIN, b""), (second, b"z\xfe"), (pin, b"")]);
    for (first, last, fault) in [
        (OWNER, second, "[FF] at index 0"),
        (second, OWNER, "[FE] at index 1"),
    ] {
        check(&bad, &bad, &[(first, 3), (last, 3)], |ctx| {
            assert_eq!(
                affected(ctx).unwrap_err(),
                format!("Unable to translate bytes {fault} from specified code page to Unicode.")
            );
        });
    }
}

#[test]
fn registration_templates_and_downgrade_keep_their_effects_and_order() {
    let before = text(
        "",
        Some("kind=bounded-enumeration; basis=terminal=task:D5-T1234"),
    );
    let after = text("", Some("none"));
    let old = snapshot(&[(OWNER, before.as_bytes())]);
    let now = snapshot(&[(OWNER, after.as_bytes()), (REG, b"metadata")]);
    check(&now, &old, &[(OWNER, 1), (REG, 0)], |ctx| {
        let rows = ctx
            .utility_findings(&Default::default(), std::path::Path::new("managed"))
            .unwrap();
        let messages: Vec<_> = rows
            .into_iter()
            .map(|r| {
                let s = String::from_utf16(&r.message.unwrap()).unwrap();
                (s.split(' ').next().unwrap().to_string(), r.effect)
            })
            .collect();
        assert_eq!(
            messages,
            [
                ("INFORMATION-REGISTRATION-EVIDENCE-MISSING".to_owned(), None),
                ("DTR-Evidence".to_owned(), Some(0)),
                ("UTILITY-CLASSIFICATION-CHANGED".to_owned(), Some(0)),
                ("UTILITY-CLASSIFICATION-DOWNGRADE".to_owned(), None),
                ("UTILITY-OBSERVED".to_owned(), Some(0)),
                ("UTILITY-INPUT-UNKNOWN".to_owned(), None)
            ]
        );
    });
}

#[test]
fn template_fault_precedes_the_service_and_only_parsed_headers_need_a_command() {
    let valid = text("", None);
    let managed = std::path::Path::new("managed");
    use crate::source_entry::scoped::AuthenticatedModule;
    let files = [(
        OWNER.to_owned(),
        AuthenticatedModule::duplicate_fixture(OWNER, vec![]),
    )]
    .into();
    let malformed = format!("{valid}/-");
    let now = snapshot(&[(OWNER, malformed.as_bytes()), (PIN, b"")]);
    check(&now, &Snapshot::default(), &[(PIN, 0)], |ctx| {
        assert_eq!(
            ctx.utility_findings(&files, managed).err().as_deref(),
            Some("unterminated Lean comment in declaration-name source")
        );
    });
    for body in [valid.as_bytes(), b"no header", valid.as_bytes()] {
        let now = snapshot(&[(OWNER, body), (PIN, b"")]);
        check(&now, &Snapshot::default(), &[(PIN, 0)], |ctx| {
            let next = ctx.utility_findings(&files, managed);
            if body == b"no header" {
                let findings = next.unwrap();
                assert_eq!(findings.len(), 2);
                assert_eq!(findings[0].effect, Some(0));
                assert_eq!(findings[1].effect, None);
                assert_eq!(
                    findings[1].message.as_deref(),
                    Some(wide(&format!("UTILITY-MISSING module={OWNER}")).as_slice())
                );
            } else {
                assert_eq!(
                    next.err().as_deref(),
                    Some("missing issued first-freeze utility command")
                );
            }
        });
    }
}

#[test]
fn task_scan_is_literal_and_short_circuits_before_a_later_error() {
    let now = snapshot(&[
        (REG, b"TASK D5-T9999"),
        (OWNER, b"TASK  D5-T0001 TASK D5-T00020 TASK D5-T0002"),
        ("D5/Z.lean", b"\xff"),
    ]);
    let mut log = vec![];
    validation::tasks(&now, |p, k| {
        assert_eq!(p, OWNER);
        log.push(k.to_owned());
        log.len() < 2
    })
    .unwrap();
    assert_eq!(log, ["D5-T0002", "D5-T0002"]);
    assert!(validation::tasks(&now, |_, _| true).is_err());
}

#[test]
fn changed_content_checks_the_first_reference_without_reading_materials() {
    use crate::source_entry::scoped::{AuthenticatedModule, utility};
    let source = "D5/S1/Topic/Main.lean";
    let files = [(
        source.to_string(),
        AuthenticatedModule::duplicate_fixture(source, vec![]),
    )]
    .into();
    for (basis, reason) in [
        (
            "D5/S0/Other/Cell.bar",
            "target_module=D5/S0/Other/Cell.lean reason=current-lean-report-missing",
        ),
        ("D5/S1/Topic/Main.bar", "target=D5/S1/Topic/Main.bar"),
    ] {
        let u = format!("kind=checker; basis=consumer={basis}; instance=D5/S2/Topic/Last.foo");
        let d = utility::admission(&u).unwrap();
        let e = validation::changed(&Snapshot::default(), &files, source, &d)
            .unwrap()
            .unwrap();
        assert!(e.ends_with(reason), "{e}");
    }
    let none = utility::admission("none").unwrap();
    assert_eq!(
        validation::changed(&Snapshot::default(), &files, source, &none),
        Ok(None)
    );
    assert!(files[source].duplicate_materials_unread());
}
