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
fn selection_repeats_raw_byte_and_baseline_pin_checks_in_change_order() {
    let raw = [
        ("Golden/Frozen/state/invalid", 0),
        ("D5/Z.lean", 1),
        ("D5/Deleted.lean", 2),
        ("D5/X.Lean", 0),
        ("D5/Same.lean", 1),
        ("D5/Pinned.lean", 1),
        ("Golden/Frozen/state/D5/Repeat.lean.json", 1),
        ("D5/.lean", 0),
        ("D5/A.lean", 0),
        ("D5/Empty.lean", 1),
        ("Golden/Frozen/state/D5/A.lean.json", 0),
        ("Golden/Frozen/stateful/other", 0),
    ];
    let mut now = snapshot(&raw.map(|(path, _)| (path, b"\xff\0".as_slice())));
    now.files.shift_remove("D5/Deleted.lean");
    now.files["D5/Empty.lean"].body = None;
    let old = snapshot(&[
        ("D5/Deleted.lean", b"\xff\x01"),
        ("D5/Z.lean", b"\xff\x01"),
        ("D5/Pinned.lean", b"\xff\x01"),
        ("Golden/Frozen/state/D5/Repeat.lean.json", b"\xff\x01"),
        ("D5/Same.lean", b"\xff\0"),
        ("D5/Empty.lean", b""),
        ("Golden/Frozen/state/D5/Pinned.lean.json", b""),
        ("Golden/Frozen/state/D5/.lean.json", b""),
    ]);
    check(&now, &old, &raw, |ctx| {
        let paths = ctx.changes().raw();
        let count = i32::try_from(paths.len()).unwrap();
        let mut reader = Reader { ctx, error: None };
        for _ in 0..2 {
            let mut start = 0;
            for expected in [
                "Golden/Frozen/state/invalid",
                "D5/Z.lean",
                "D5/.lean",
                "D5/A.lean",
                "Golden/Frozen/state/D5/A.lean.json",
            ] {
                let hit = selection::first(&mut reader, start, count, false).unwrap();
                assert_eq!(paths.get_index(hit as usize).unwrap().0, expected);
                start = hit + 1;
            }
            assert_eq!(
                selection::first(&mut reader, start, count, false),
                Ok(count)
            );
        }
    });
}

#[test]
fn frozen_body_and_implementation_edits_wake_utility_without_readmission() {
    use crate::source_entry::{
        materials::ENGINEERING,
        scoped::{AuthenticatedModule, Declaration, DeltaRule},
    };
    let ring = "D5/S0/Carrier/Ring.lean";
    let pin = "Golden/Frozen/state/D5/S0/Carrier/Ring.lean.json";
    let implementation = "tools/StrataLint.Engine/Rules/TheoryGeneration/UtilityAdmissionRule.cs";
    let registration =
        br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":[]}"#;
    let header = text("", None).replace("owner", "D5/S0/Carrier/Ring");
    let source = format!("{header}theorem goldenRing : True := trivial\n");
    assert_eq!(raw_header(&source, false), Some(None));
    let edited = format!("{source}-- body-only change\n");
    let theorem = Declaration {
        name: "goldenRing".into(),
        name_key: "goldenRing".into(),
        kind: "theorem".into(),
        type_sha256: format!("sha256:{}", "a".repeat(64)),
        statement_id: format!("sha256:{}", "b".repeat(64)),
        axioms: vec![],
        include_in_statement: true,
    };
    let files = admission::Files::from([(
        ring.to_owned(),
        AuthenticatedModule::duplicate_fixture(ring, vec![theorem]),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let managed = dir.path().canonicalize().unwrap();
    for (path, kind) in [(ring, 1), (implementation, 0)] {
        let mut entries = vec![
            (ring, source.as_bytes()),
            (ENGINEERING, registration.as_slice()),
        ];
        if path == ring {
            entries.push((pin, b"{}"));
        }
        let old = snapshot(&entries);
        if path == ring {
            entries[0].1 = edited.as_bytes();
        } else {
            entries.push((implementation, b"// candidate rule implementation\n"));
        }
        let now = snapshot(&entries);
        let changes = [(path.to_owned(), kind)].into();
        let profile = Profile::evaluate(&changes).unwrap();
        let ctx = DeltaRuleContext::create(
            profile.view(&changes),
            &now,
            &old,
            |p| files.contains_key(p),
            &managed,
        )
        .unwrap();
        assert_eq!(ctx.implementation_changed(), path == implementation);
        assert_eq!(
            templates::producers(&ctx),
            if path == ring { vec![ring] } else { vec![] }
        );
        assert_eq!(affected(&ctx), Ok(path == ring));
        assert_eq!(test_path(&ctx, path, false), Ok(false));
        assert_eq!(test_path(&ctx, path, true), Ok(false));
        let mut visits = 0;
        ctx.visit_rules(|id, rule| {
            if id == 31 {
                assert_eq!(rule, Some(DeltaRule::Utility));
                visits += 1;
                assert!(ctx.utility_findings(&files, &managed)?.is_empty());
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(visits, 1);
        assert!(files[ring].duplicate_materials_unread());
    }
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

#[test]
#[ignore = "current-admission builds the Rust deposit mock separately"]
fn first_freeze_command_contract() {
    use crate::source_entry::scoped::{AuthenticatedModule, Refutation};
    use serde_json::{Value, json};
    use std::{env, fs, path::PathBuf};

    const RING: &str = "D5/S0/Carrier/Ring.lean";
    const CONSUMER: &str = "D5/S0/Carrier/ValuesBinding.lean";
    const MID: &str = "D5/S0/Carrier/Intermediate.lean";
    const ABSENT: &str = "D5/S0/Carrier/Absent.lean";
    const NEW: &str = "Golden/Frozen/state/D5/S0/Carrier/Ring.lean.json";
    let dir = tempfile::tempdir().unwrap();
    let managed = dir.path().canonicalize().unwrap();
    let mock = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap()).join("mock-first-freeze");
    fs::copy(mock, managed.join("trureturing-lean-deposit")).unwrap();
    let service = |code: u8, out: &str, err: &str| {
        fs::write(managed.join("code"), code.to_string()).unwrap();
        fs::write(managed.join("stdout"), out).unwrap();
        fs::write(managed.join("stderr"), err).unwrap();
    };
    let request = || {
        let path = managed.join("request");
        let sent: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        fs::remove_file(path).unwrap();
        sent
    };
    let fixture = AuthenticatedModule::utility_fixture;
    let files = admission::Files::from([
        (
            RING.into(),
            fixture(
                RING,
                &[],
                Some(Refutation {
                    claim: "Carrier.claim".into(),
                    result: "Carrier.goldenRing".into(),
                    is_closed_negation: true,
                }),
            ),
        ),
        (
            CONSUMER.into(),
            fixture(
                CONSUMER,
                &["D5.S0.Carrier.Absent", "D5.S0.Carrier.Intermediate"],
                None,
            ),
        ),
        (MID.into(), fixture(MID, &["D5.S0.Carrier.Ring"], None)),
    ]);
    let body = text(
        "",
        Some(
            "kind=numeric-reduction; basis=consumer=D5/S0/Carrier/ValuesBinding.fixtureValue; premises=D5/S0/Carrier/Ring.goldenRing",
        ),
    );
    let now = snapshot(&[
        (RING, body.as_bytes()),
        (CONSUMER, b""),
        (MID, b""),
        (ABSENT, b""),
        (NEW, b"pin"),
    ]);
    let previous = snapshot(&[(RING, b"old")]);
    let decision = |finding: Option<&str>| json!([{"target":RING,"finding":finding}]).to_string();
    let block = format!("UTILITY-CONSUMER-UNREACHABLE module={RING} consumer_module={CONSUMER}");
    let observation = format!(
        "UTILITY-OBSERVED module={RING} kind=numeric-reduction basis=consumer target=D5/S0/Carrier/ValuesBinding.fixtureValue semantics=unverified-by-machine"
    );

    for changes in [[(NEW, 0), (RING, 1)], [(RING, 1), (NEW, 0)]] {
        check(&now, &previous, &changes, |ctx| {
            let run = || ctx.utility_findings(&files, &managed);
            service(2, "[]", "broken \r\n");
            assert_eq!(run().err().as_deref(), Some("first-freeze utility: broken"));
            let sent = request();
            assert_eq!(sent["modules"].as_array().unwrap().len(), 1);
            assert_eq!(sent["modules"][0]["target"], RING);
            let inputs = &sent["modules"][0]["inputs"];
            assert_eq!(inputs["current"], body);
            assert_eq!(inputs["tasks"], json!([]));
            assert_eq!(inputs["frozen"], false);
            assert_eq!(inputs["previous"], Value::Null);
            let rows = inputs["report"].as_array().unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0]["path"], RING);
            assert_eq!(rows[1]["path"], CONSUMER);
            assert_eq!(rows[0]["error"], false);
            assert_eq!(
                rows[0]["refutation"],
                json!({"claim":"Carrier.claim","result":"Carrier.goldenRing","closed":true})
            );
            assert_eq!(rows[1]["refutation"], Value::Null);
            assert_eq!(
                rows[0]["declarations"],
                json!([
                    {"name":"Carrier.goldenRing","kind":"theorem","included":true,"axioms":["propext"]},
                    {"name":"probe","kind":"axiom","included":false,"axioms":[]}
                ])
            );
            assert_eq!(
                sent["graph"],
                json!([
                    {"path":RING,"module":"D5.S0.Carrier.Ring","imports":[]},
                    {"path":CONSUMER,"module":"D5.S0.Carrier.ValuesBinding","imports":["D5.S0.Carrier.Absent","D5.S0.Carrier.Intermediate"]},
                    {"path":MID,"module":"D5.S0.Carrier.Intermediate","imports":["D5.S0.Carrier.Ring"]},
                    {"path":ABSENT,"module":"D5.S0.Carrier.Absent","imports":null}
                ])
            );
            service(0, "[]", "");
            assert_eq!(
                run().err().as_deref(),
                Some("incomplete first-freeze utility decisions")
            );
            assert_eq!(request(), sent);
            for finding in [Some(block.as_str()), None] {
                service(0, &decision(finding), "");
                let results = run().unwrap();
                assert_eq!(request(), sent);
                let visible: Vec<_> = results
                    .iter()
                    .map(|row| {
                        assert_eq!(row.path.as_deref(), Some(wide(RING).as_slice()));
                        (
                            String::from_utf16(row.message.as_ref().unwrap()).unwrap(),
                            row.effect,
                        )
                    })
                    .filter(|(msg, effect)| {
                        *effect != Some(0) || msg.starts_with("UTILITY-OBSERVED")
                    })
                    .collect();
                let mut expected = vec![
                    ("registration-marker".to_owned(), None),
                    (observation.clone(), Some(0)),
                ];
                if let Some(message) = finding {
                    expected.push((message.to_owned(), None));
                }
                assert_eq!(visible, expected);
            }
        });
    }
    assert!(
        files
            .values()
            .all(AuthenticatedModule::duplicate_materials_unread)
    );
    // Batch order follows changed pins. Visible observations follow UTF-16 path order.
    let task = format!(
        "{}-- TASK D5-T0001\n",
        text("", Some("kind=checker; basis=terminal=task:D5-T0001"))
    );
    let six = text("", None);
    let now = snapshot(&[
        (PIN, b"pin"),
        (NEW, b"pin"),
        (OWNER, task.as_bytes()),
        (RING, six.as_bytes()),
        (REG, b"TASK D5-T9999"),
    ]);
    check(&now, &Snapshot::default(), &[(PIN, 0), (NEW, 0)], |ctx| {
        let response = json!([
            {"target":OWNER,"finding": format!("UTILITY-INSTANCE-MISSING module={OWNER}")},
            {"target":RING,"finding":format!("UTILITY-MISSING module={RING}")}
        ]);
        service(0, &response.to_string(), "");
        let results = ctx
            .utility_findings(&admission::Files::new(), &managed)
            .unwrap();
        let sent = request();
        assert_eq!(
            sent,
            json!({"modules":[
            {"target":OWNER,"inputs":{"frozen":false,"previous":null,"current":task,"tasks":[{"path":OWNER,"code":"D5-T0001"}],"report":[]}},
            {"target":RING,"inputs":{"frozen":false,"previous":null,"current":six,"tasks":[],"report":[]}}
        ],"graph":[]})
        );
        let rows: Vec<_> = results
            .into_iter()
            .filter_map(|r| {
                let message = String::from_utf16(&r.message.unwrap()).unwrap();
                message
                    .starts_with("UTILITY-")
                    .then_some((message, r.effect))
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    format!(
                        "UTILITY-OBSERVED module={RING} kind=unparsed basis=n/a target=n/a semantics=unverified-by-machine"
                    ),
                    Some(0)
                ),
                (format!("UTILITY-MISSING module={RING}"), None),
                (
                    format!(
                        "UTILITY-OBSERVED module={OWNER} kind=checker basis=terminal target=task:D5-T0001 semantics=unverified-by-machine"
                    ),
                    Some(0)
                ),
                (format!("UTILITY-INSTANCE-MISSING module={OWNER}"), None)
            ]
        );
    });

    // The fixed release consumes the same requests directly in the packaging job.
    // Feed only recorded decisions to the caller here. Missing and rejected
    // intermediate reports have the same projection after authentication.
    let cases: Vec<Value> = serde_json::from_str(include_str!(concat!(
        std::env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/first_freeze.json"
    )))
    .unwrap();
    assert_eq!(cases.len(), 20);
    for case in cases {
        let name = &case["name"];
        let expected = &case["request"];
        let inputs = &expected["modules"][0]["inputs"];
        let body = inputs["current"].as_str().unwrap();
        let mut sources = vec![(RING, body.as_bytes()), (NEW, b"pin".as_slice())];
        let mut files = admission::Files::new();
        let graph = expected["graph"].as_array().unwrap();
        let reports = inputs["report"].as_array().unwrap();
        for path in [RING, CONSUMER, MID, ABSENT] {
            let node = graph.iter().find(|r| r["path"] == path);
            if path != RING && node.is_some() {
                sources.push((path, b""));
            }
            let report = reports.iter().find(|r| r["path"] == path);
            if report.is_none() && !node.is_some_and(|n| n["imports"].is_array()) {
                continue;
            }
            let imports = node.map_or_else(Vec::new, |n| {
                serde_json::from_value(n["imports"].clone()).unwrap()
            });
            let refuted = report.is_some_and(|r| !r["refutation"].is_null());
            files.insert(
                path.into(),
                AuthenticatedModule::first_freeze_fixture(path, imports, refuted),
            );
        }
        let response = &case["response"];
        service(0, &response.to_string(), "");
        check(
            &snapshot(&sources),
            &Snapshot::default(),
            &[(NEW, 0)],
            |ctx| {
                let rows = ctx.utility_findings(&files, &managed).unwrap();
                assert_eq!(request(), *expected, "{name}");
                let observed = case["observe"].as_str().unwrap();
                let mut messages = vec![(
                    format!(
                        "UTILITY-OBSERVED module={RING} {observed} semantics=unverified-by-machine"
                    ),
                    Some(0),
                )];
                if let Some(error) = response[0]["finding"].as_str() {
                    messages.push((error.into(), None));
                }
                let actual: Vec<_> = rows
                    .into_iter()
                    .map(|row| {
                        assert_eq!(row.path.as_deref(), Some(wide(RING).as_slice()), "{name}");
                        (
                            String::from_utf16(&row.message.unwrap()).unwrap(),
                            row.effect,
                        )
                    })
                    .collect();
                assert_eq!(actual, messages, "{name}");
            },
        );
        assert!(
            files
                .values()
                .all(AuthenticatedModule::duplicate_materials_unread)
        );
    }
}
