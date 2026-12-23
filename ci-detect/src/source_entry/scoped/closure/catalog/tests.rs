use super::stage::{Canonical, check_current, check_delta};
use super::*;
use std::{cell::RefCell, io};

const CURRENT: &[u8] = &[23, 2, 12, 26, 6, 25, 4, 10, 11, 21, 15, 19, 8, 20, 1, 3];
const SKIP: &[u8] = &[17, 22, 28, 30, 31, 32, 34];
const ACTIVE: &[u8] = &[
    1, 2, 3, 4, 6, 8, 10, 11, 12, 15, 17, 19, 20, 21, 22, 23, 25, 26, 28, 30, 31, 32, 34,
];
const ORDER: &str =
    "Rule execution order is not an exact, non-duplicated permutation of active rules.";

fn fake(step: Duration) -> Timing<impl FnMut() -> Option<Duration>, Vec<u8>> {
    let mut t = Duration::ZERO;
    Timing {
        clock: move || {
            t += step;
            Some(t)
        },
        sink: vec![],
    }
}

fn parsed(out: &Output) -> serde_json::Value {
    assert_eq!(out.stdout.last(), Some(&b'\n'));
    serde_json::from_slice(&out.stdout).unwrap()
}

fn ids(nums: &[u8]) -> Vec<String> {
    nums.iter().copied().map(id).collect()
}

fn plane() -> render::Diagnostic {
    render::Diagnostic {
        rule: 29,
        title: "plane".into(),
        severity: 1,
        effect: 0,
        path: "mixed".into(),
        message: "last".into(),
    }
}

fn pre(rule: u8, path: &str, message: &str) -> Diagnostic {
    Diagnostic {
        rule: rule.into(),
        title: "pre".into(),
        severity: 2,
        effect: BLOCK,
        path: path.into(),
        message: message.into(),
    }
}

fn events(sink: &[u8]) -> Vec<(String, String)> {
    std::str::from_utf8(sink)
        .unwrap()
        .lines()
        .map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_eq!(v["event"], "gate_stage_timing");
            assert_eq!(v["level"], "information");
            assert_eq!(v["scope"], "admission-check");
            assert!(v["elapsed_seconds"].as_f64().unwrap() >= 1.);
            (
                v["stage"].as_str().unwrap().to_owned(),
                v["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn validation_order_and_duplicate_group_order_precede_visits() {
    let check = |ds: &[Descriptor], order: &[u8], expected: &str| {
        let e = Completed::collect(ds, order, |_| panic!("visited before preflight")).unwrap_err();
        assert_eq!(
            e,
            format!("Rule catalog execution failed closed: {expected}")
        );
    };
    let mut broken = DEFAULT.to_vec();
    broken[5].life = Life::Deferred(None);
    check(&broken, PRIORITY, "Deferred rule SL-007 has no case id.");
    check(&broken, &PRIORITY[1..], ORDER);
    let mut repeated = PRIORITY.to_vec();
    repeated[0] = repeated[1];
    check(&broken, &repeated, ORDER);
    repeated[0] = 7;
    check(DEFAULT, &repeated, ORDER);
    broken[0].id = 33;
    broken[1].id = 29;
    broken.push(broken[1]);
    broken.push(broken[0]);
    check(
        &broken,
        &[],
        "Rule catalog is incomplete or duplicated: missing=[SL-001,SL-002] duplicated=[SL-033,SL-029] unexpected=[SL-033,SL-029].",
    );
    let mut reversed = DEFAULT.to_vec();
    reversed.reverse();
    let result = Completed::collect(&reversed, ACTIVE, |_| Ok(())).unwrap();
    assert_eq!(
        result
            .deferred
            .iter()
            .map(|d| (d.rule, d.case))
            .collect::<Vec<_>>(),
        [
            (7, "D5-T0011"),
            (9, "D5-T0012"),
            (13, "D5-T0013"),
            (14, "D5-T0010")
        ]
    );
}

#[test]
fn default_current_calls_only_sixteen_in_priority_order_and_sorts_ids() {
    let seen = RefCell::new(vec![]);
    let mut timing = fake(Duration::from_secs(1));
    let out = check_current(
        &mut timing,
        &[],
        || {
            Ok((
                || {
                    seen.borrow_mut().push(0);
                    Ok(vec![])
                },
                |n| {
                    seen.borrow_mut().push(n);
                    Ok(vec![])
                },
            ))
        },
        || Ok(Canonical::Accepted),
    );
    assert_eq!(out.exit, 0);
    assert!(out.stderr.is_empty());
    let mut order = CURRENT.to_vec();
    order.insert(10, 0);
    assert_eq!(*seen.borrow(), order);
    let v = parsed(&out);
    let mut sorted = CURRENT.to_vec();
    sorted.sort();
    assert_eq!(v["executed"], serde_json::json!(ids(&sorted)));
    assert_eq!(v["skipped"], serde_json::json!(ids(SKIP)));
    assert_eq!(v["deferred"].as_array().unwrap().len(), 4);
    assert_eq!(v["diagnostics"], serde_json::json!([]));
    let mut expected: Vec<_> = CURRENT
        .iter()
        .map(|i| (format!("rule-sl-{i:03}"), "passed".into()))
        .collect();
    expected.extend([
        ("rule-passes".into(), "passed".into()),
        ("canonicalization".into(), "passed".into()),
    ]);
    assert_eq!(events(&timing.sink), expected);
}

#[test]
fn prepass_rows_are_preserved_and_only_fail_outer_timing() {
    let mut timing = fake(Duration::from_secs(1));
    let out = check_current(
        &mut timing,
        &[],
        || {
            Ok((
                || Ok(vec![pre(15, "same", "tie"), pre(0, "p", "shape")]),
                |n| {
                    Ok(if n == 15 {
                        vec![Finding::new("same", "tie", Some(OBSERVE))]
                    } else {
                        vec![]
                    })
                },
            ))
        },
        || Ok(Canonical::Accepted),
    );
    assert_eq!(out.exit, 1);
    assert_eq!(out.stderr, "SL-000 p: shape\nSL-015 same: tie\n");
    let v = parsed(&out);
    let d = &v["diagnostics"];
    assert_eq!(d[1]["Title"], "pre");
    assert_eq!(d[2]["Title"], "Machine field and GID grammar");
    let ev = events(&timing.sink);
    assert_eq!(
        ev.iter().filter(|(_, s)| s == "failed").collect::<Vec<_>>(),
        [&("rule-passes".into(), "failed".into())]
    );
}

#[test]
fn stable_utf16_order_equals_null_and_unpaired_surrogate_precede_rendering() {
    let mut timing = fake(Duration::ZERO);
    let out = check_current(
        &mut timing,
        &[],
        || {
            Ok((
                || Ok(vec![]),
                |n| {
                    if n != 3 {
                        return Ok(vec![]);
                    }
                    let row = |p: Text, m: Text, e| Finding {
                        path: p,
                        message: m,
                        effect: e,
                    };
                    let s = |s: &str| Some(s.encode_utf16().collect());
                    Ok(vec![
                        row(s("\u{e000}"), s("x"), None),
                        row(s("😀"), s("y"), None),
                        row(s("😀"), s("x"), Some(OBSERVE)),
                        row(s("😀"), s("x"), None),
                        row(s("😀"), s("x"), Some(HUMAN)),
                        row(s("😀"), s("x"), None),
                        row(Some(vec![0xd800]), Some(vec![0xdc00]), Some(OBSERVE)),
                        row(s(""), s(""), Some(OBSERVE)),
                        row(None, None, Some(OBSERVE)),
                    ])
                },
            ))
        },
        || Ok(Canonical::Accepted),
    );
    assert_eq!(out.exit, 1);
    assert_eq!(
        out.stderr,
        "SL-003 😀: x\nSL-003 😀: x\nSL-003 😀: x\nSL-003 😀: y\nSL-003 \u{e000}: x\n"
    );
    let v = parsed(&out);
    let rows = v["diagnostics"].as_array().unwrap();
    assert!(rows[0]["Path"].is_null());
    assert_eq!(rows[1]["Path"], "");
    assert_eq!(rows[2]["Path"], "�");
    assert_eq!(rows[2]["Message"], "�");
    assert_eq!(
        rows.iter()
            .map(|d| d["AdmissionEffect"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [0, 0, 0, 0, 1, 2, 1, 1, 1]
    );
    assert!(out.stdout.is_ascii());
}

#[test]
fn effective_block_overrides_do_not_stop_later_rules_and_plane_never_votes() {
    let mut timing = fake(Duration::from_secs(1));
    let mut observation = plane();
    observation.effect = BLOCK;
    let out = check_current(
        &mut timing,
        &[observation],
        || {
            Ok((
                || Ok(vec![]),
                |n| {
                    Ok(match n {
                        23 => vec![Finding::new(
                            "p𐀀",
                            "a\r\nb\u{c}c\u{b}d\u{85}e\u{2028}f\u{2029}g###[x##[y",
                            Some(BLOCK),
                        )],
                        3 => vec![Finding::new(
                            "p",
                            "中文\u{0}\"\\/<>&'+\u{60}",
                            Some(OBSERVE),
                        )],
                        _ => vec![],
                    })
                },
            ))
        },
        || Ok(Canonical::Accepted),
    );
    assert_eq!(out.exit, 1);
    assert_eq!(
        out.stderr,
        "SL-023 p𐀀: a b c\u{b}d e f g###\\u005Bx##\\u005By\n"
    );
    let v = parsed(&out);
    assert_eq!(v["diagnostics"][0]["DisplaySeverity"], 1);
    assert_eq!(v["diagnostics"][1]["DisplaySeverity"], 2);
    assert_eq!(v["diagnostics"][2]["Title"], "plane");
    let ev = events(&timing.sink);
    assert_eq!(ev[0].1, "failed");
    assert_eq!(ev[15].1, "passed");
    assert_eq!(ev[16].1, "failed");
}

#[test]
fn only_body_errors_have_per_rule_failed_timing_not_stamp_errors() {
    for meta in [false, true] {
        let mut timing = fake(Duration::from_secs(1));
        let out = check_current(
            &mut timing,
            &[plane()],
            || {
                Ok((
                    || Ok(vec![]),
                    |n| {
                        assert_eq!(n, 23);
                        if meta {
                            Ok(vec![Finding::new("p", "m", Some(3))])
                        } else {
                            Err("failed\r\n##[error]\n".into())
                        }
                    },
                ))
            },
            || Ok(Canonical::Accepted),
        );
        assert_eq!(out.exit, 2);
        let e = if meta {
            "invalid native finding metadata"
        } else {
            "failed\r\n##[error]\n"
        };
        assert_eq!(
            out.stderr,
            format!("Rule catalog execution failed closed: {e}\n")
        );
        assert_eq!(out.stdout, render::json(None, &[plane()]).unwrap());
        let ev = events(&timing.sink);
        assert_eq!(ev.len(), 3);
        assert_eq!(ev[0].1, if meta { "passed" } else { "failed" });
        assert_eq!(ev[1].1, "failed");
        assert_eq!(ev[2].1, "passed");
    }
}

#[test]
fn current_canonicalization_can_replace_a_catalog_failure_or_suppress_blocking_text() {
    for (fail_pre, throw) in [(true, false), (false, false), (false, true)] {
        let mut timing = fake(Duration::from_secs(1));
        let out = check_current(
            &mut timing,
            &[],
            || {
                Ok((
                    || {
                        if fail_pre {
                            Err("path".into())
                        } else {
                            Ok(vec![pre(0, "a", "b")])
                        }
                    },
                    |n| {
                        assert!(!fail_pre || n != 15);
                        Ok(vec![])
                    },
                ))
            },
            || {
                if throw {
                    Err("thrown".into())
                } else {
                    Ok(Canonical::Failure("returned".into()))
                }
            },
        );
        assert_eq!(out.exit, 2);
        assert_eq!(
            out.stderr,
            if throw {
                "INFRASTRUCTURE_FAILURE thrown\n"
            } else {
                "INFRASTRUCTURE_FAILURE returned\n"
            }
        );
        assert_eq!(out.stdout.is_empty(), fail_pre || throw);
        if !fail_pre && !throw {
            assert_eq!(parsed(&out)["diagnostics"][0]["RuleId"]["Value"], "SL-000");
        }
        assert_eq!(events(&timing.sink).last().unwrap().1, "failed");
    }
}

#[test]
fn a_context_failure_does_not_enter_the_catalog_or_canonicalization() {
    type NoPaths = fn() -> Result<Vec<Diagnostic>>;
    type NoBody = fn(u8) -> Result<Vec<Finding>>;
    let mut timing = fake(Duration::from_secs(1));
    let out = check_current(
        &mut timing,
        &[],
        || Err::<(NoPaths, NoBody), _>("context".into()),
        || panic!(),
    );
    assert_eq!(out.exit, 2);
    assert_eq!(out.stderr, "INFRASTRUCTURE_FAILURE context\n");
    assert_eq!(
        events(&timing.sink),
        [("rule-passes".into(), "failed".into())]
    );
    let out = check_delta(
        &mut timing,
        &[plane()],
        || Err(render::failure(&[plane()], false, "scope".into())),
        |_, _| panic!(),
    );
    assert_eq!(out.stderr, "INFRASTRUCTURE_FAILURE scope\n");
    assert_eq!(out.stdout, render::json(None, &[plane()]).unwrap());
}

#[test]
fn zero_and_one_second_threshold_unavailable_timestamps_and_broken_sink() {
    let mut t = fake(Duration::from_nanos(999_999_999));
    t.measure("rule-sl-003", |_| Ok::<_, ()>(()), |_| false)
        .unwrap();
    assert!(t.sink.is_empty());
    let mut t = fake(Duration::from_secs(1));
    t.measure("rule-sl-003", |_| Err::<(), _>("first"), |_| false)
        .unwrap_err();
    assert_eq!(
        String::from_utf8(t.sink).unwrap(),
        "{\"event\":\"gate_stage_timing\",\"level\":\"information\",\"scope\":\"admission-check\",\"stage\":\"rule-sl-003\",\"status\":\"failed\",\"elapsed_seconds\":1}\n"
    );
    let mut t = fake(Duration::from_nanos(1_250_000_099));
    t.measure("rule-passes", |_| Ok::<_, ()>(()), |_| false)
        .unwrap();
    assert!(t.sink.ends_with(b"\"elapsed_seconds\":1.25}\n"));
    let mut t = Timing {
        clock: || None,
        sink: Vec::new(),
    };
    t.measure("rule-passes", |_| Ok::<_, ()>(()), |_| false)
        .unwrap();
    assert!(t.sink.is_empty());
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut t = Timing {
        clock: fake(Duration::from_secs(1)).clock,
        sink: Broken,
    };
    let out = check_current(
        &mut t,
        &[],
        || Ok((|| Ok(vec![]), |_| Ok(vec![]))),
        || Ok(Canonical::Accepted),
    );
    assert_eq!(out.exit, 0);
    let mut real = timing::realtime(Vec::new());
    let output = check_current(
        &mut real,
        &[],
        || Ok((|| Ok(vec![]), |_| Ok(vec![]))),
        || Ok(Canonical::Accepted),
    );
    assert_eq!(output.stdout, out.stdout);
}

fn fixture_body(
    ctx: &DeltaRuleContext<'_>,
    rule: DeltaRule,
    files: &indexmap::IndexMap<String, super::super::AuthenticatedModule>,
    utility: impl FnOnce() -> Result<Vec<Finding>>,
) -> Result<Vec<Finding>> {
    // Single-rule fixtures below isolate unrelated utility work. The
    // catalog test for SL-031 calls delta_body directly with real reports.
    if rule == DeltaRule::Utility {
        return utility();
    }
    use std::path::Path;
    delta_body(
        ctx,
        rule,
        files,
        Path::new("repo"),
        Path::new("install/managed"),
        |text| {
            assert_eq!(text, "now");
            Ok(vec![])
        },
    )
}

fn scoped(
    paths: &[(&str, u8)],
    broken_queries: bool,
    plane: &[render::Diagnostic],
    body: impl FnMut(&DeltaRuleContext<'_>, DeltaRule) -> Result<Vec<Finding>>,
) -> (Output, Vec<u8>) {
    let queries = broken_queries.then_some(&b"\xff"[..]);
    super::super::tests::with_delta(paths, queries, |ctx| {
        let mut timing = fake(Duration::from_secs(1));
        let out = check_delta(&mut timing, plane, || Ok(ctx), body);
        (out, timing.sink)
    })
}

#[test]
fn real_delta_visit_yields_empty_and_all_eleven_with_implementation_recheck() {
    use crate::source_entry::materials::ENGINEERING;
    let new = "D5/X_Frontier/New.lean";
    for (name, paths, expected) in [
        ("empty", &[][..], &[][..]),
        (
            "all",
            &[(ENGINEERING, 3), (new, 0)],
            &[22, 31, 25, 28, 8, 1, 17, 3, 30, 32, 34],
        ),
        (
            "copy",
            &[(ENGINEERING, 3), (new, 3)],
            &[22, 31, 25, 28, 8, 1, 17, 3, 30, 32],
        ),
        ("add", &[(new, 0)], &[31, 28, 8, 1, 17, 3, 34]),
        ("delete", &[(new, 2)], &[8, 1, 17, 3]),
    ] {
        let mut seen = vec![];
        let (out, t) = scoped(paths, false, &[], |_, r| {
            seen.push(r as u8);
            Ok(vec![])
        });
        assert_eq!(out.exit, 0, "{}", out.stderr);
        assert_eq!(seen, expected, "{name}");
        let ev = events(&t);
        assert_eq!(ev.len(), seen.len() + 1);
        assert_eq!(ev.last().unwrap(), &("rule-passes".into(), "passed".into()));
        let v = parsed(&out);
        seen.sort();
        assert_eq!(v["executed"], serde_json::json!(ids(&seen)));
        let skips: Vec<_> = ACTIVE
            .iter()
            .copied()
            .filter(|n| !seen.contains(n))
            .collect();
        assert_eq!(v["skipped"], serde_json::json!(ids(&skips)));
        assert_eq!(v["deferred"].as_array().unwrap().len(), 4);
    }
}

#[test]
fn judge_body_uses_the_selected_snapshot_without_requesting_a_callback() {
    for (path, selected) in [
        ("notes.txt", false),
        ("tools/scripts/workflow/check.sh", true),
        (".github/workflows/check.yml", true),
    ] {
        let mut calls = 0;
        let (out, times) = scoped(&[(path, 0)], false, &[], |ctx, rule| {
            if rule != DeltaRule::Judge {
                return Ok(vec![]);
            }
            calls += 1;
            fixture_body(ctx, rule, &Default::default(), || {
                panic!("unexpected utility check")
            })
        });
        assert_eq!(calls, usize::from(selected));
        assert_eq!(
            events(&times)
                .iter()
                .filter(|e| e.0 == "rule-sl-030")
                .count(),
            calls
        );
        assert_ne!(out.exit, 2, "{}", out.stderr);
        assert_eq!(
            parsed(&out)["executed"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "SL-030"),
            selected
        );
    }
}

#[test]
fn duplicate_body_uses_authenticated_metadata_once_in_the_selected_slot() {
    use crate::source_entry::scoped::{AuthenticatedModule, Declaration};
    let path = "D5/X_Frontier/New.lean";
    let decl = |name: &str| Declaration {
        name: name.into(),
        name_key: name.into(),
        kind: "theorem".into(),
        type_sha256: format!("sha256:{}", "a".repeat(64)),
        statement_id: format!("sha256:{}", "b".repeat(64)),
        axioms: vec![],
        include_in_statement: true,
    };
    let file = AuthenticatedModule::duplicate_fixture(path, vec![decl("z"), decl("a")]);
    let files = [(path.to_owned(), file)].into_iter().collect();
    for (kind, fail) in [(0, true), (0, false), (3, false)] {
        let mut remaining = vec![];
        let (out, times) = scoped(&[(path, kind)], false, &[], |ctx, rule| {
            fixture_body(ctx, rule, &files, || {
                remaining.push(rule as u8);
                if fail {
                    Err("earlier body".into())
                } else {
                    Ok(vec![])
                }
            })
        });
        assert!(files[path].duplicate_materials_unread());
        let selected = !fail && kind == 0;
        assert_eq!(
            events(&times)
                .iter()
                .filter(|e| e.0 == "rule-sl-028")
                .count(),
            usize::from(selected)
        );
        if fail {
            assert_eq!(remaining, [31]);
            assert_eq!(out.exit, 2);
            assert_eq!(
                out.stderr,
                "Rule catalog execution failed closed: earlier body\n"
            );
            continue;
        }
        assert_eq!(out.exit, 0, "{}", out.stderr);
        let v = parsed(&out);
        let rows = v["diagnostics"].as_array().unwrap();
        assert_eq!(rows.len(), usize::from(selected));
        if selected {
            assert_eq!(remaining, [31]);
            assert!(
                events(&times)
                    .iter()
                    .any(|(name, state)| name == "rule-sl-034" && state == "passed")
            );
            assert_eq!(rows[0]["RuleId"]["Value"], "SL-028");
            assert_eq!(rows[0]["AdmissionEffect"], OBSERVE);
            assert_eq!(rows[0]["DisplaySeverity"], 1);
            assert_eq!(rows[0]["Path"], path);
            assert_eq!(
                rows[0]["Message"],
                format!("duplicate-statement: a repeats the elaborated statement of {path}:z")
            );
        }
    }
}

#[test]
fn lake_change_runs_imports_in_the_catalog_and_recovers_after_a_bad_document() {
    let lake = "Reg/lakefile.toml";
    // with_delta supplies the non-TOML body "now" for a new file.
    for (path, selected) in [(lake, true), ("Reg/notes.md", false)] {
        let (out, times) = scoped(&[(path, 0)], false, &[], |ctx, rule| {
            fixture_body(ctx, rule, &indexmap::IndexMap::new(), || Ok(vec![]))
        });
        assert_eq!(
            events(&times)
                .iter()
                .filter(|e| e.0 == "rule-sl-001")
                .count(),
            usize::from(selected)
        );
        let result = parsed(&out);
        let rows = result["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["RuleId"]["Value"] == "SL-001")
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), usize::from(selected));
        if selected {
            assert_eq!(out.exit, 1);
            assert_eq!(rows[0]["Path"], lake);
            assert_eq!(rows[0]["AdmissionEffect"], BLOCK);
            assert!(
                rows[0]["Message"]
                    .as_str()
                    .unwrap()
                    .starts_with("REG-IMPLEMENTATION: ")
            );
        } else {
            assert_eq!(out.exit, 0);
        }
    }
}

#[test]
fn pin_and_assumptions_skip_state_findings_but_assumptions_still_need_bootstrap() {
    use crate::source_entry::scoped::AuthenticatedModule;
    let path = "D5/Pinned.lean";
    let assumptions = "D5/Sub/X_Assumptions/A.lean";
    let paths = [
        (path, 0),
        ("Golden/Frozen/state/D5/Pinned.lean.json", 1),
        (assumptions, 0),
    ];
    let files = [path, assumptions]
        .map(|p| {
            (
                p.to_owned(),
                AuthenticatedModule::duplicate_fixture(p, vec![]),
            )
        })
        .into();
    let (out, times) = scoped(&paths, false, &[], |ctx, rule| {
        fixture_body(ctx, rule, &files, || Ok(vec![]))
    });
    let v = parsed(&out);
    assert_eq!(out.exit, 3, "{v}");
    assert!(events(&times).iter().any(|(n, _)| n == "rule-sl-034"));
    let rows = v["diagnostics"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{v}");
    assert_eq!(rows[0]["RuleId"]["Value"], "SL-022");
    assert_eq!(rows[0]["AdmissionEffect"], HUMAN);
    assert_eq!(rows[0]["Path"], assumptions);
}

#[test]
fn module_state_reports_only_unpinned_closed_additions_and_never_blocks() {
    use crate::source_entry::scoped::AuthenticatedModule;
    let paths = [
        ("D5/lower.lean", 0),
        ("D5/Z.lean", 0),
        ("D5/Old.lean", 1),
        ("D5/X_Frontier/F.lean", 0),
        ("D5/Sub/X_Frontier/F.lean", 0),
    ];
    let files = paths
        .iter()
        .filter(|(p, _)| p.ends_with(".lean"))
        .map(|&(p, _)| {
            (
                p.to_owned(),
                AuthenticatedModule::duplicate_fixture(p, vec![]),
            )
        })
        .collect();
    let (out, times) = scoped(&paths, false, &[], |ctx, rule| {
        fixture_body(ctx, rule, &files, || Ok(vec![]))
    });
    assert_eq!(out.exit, 0, "{}", out.stderr);
    assert_eq!(
        events(&times)
            .iter()
            .filter(|(n, _)| n == "rule-sl-034")
            .count(),
        1
    );
    let v = parsed(&out);
    let rows = v["diagnostics"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{v}");
    for row in rows {
        assert_eq!(row["RuleId"]["Value"], "SL-034");
        assert_eq!(row["AdmissionEffect"], OBSERVE);
        assert_eq!(row["DisplaySeverity"], 1);
    }
    assert_eq!(rows[0]["Path"], "D5/Z.lean");
    assert_eq!(
        rows[0]["Message"],
        "MODULE_STATE_MISSING module=D5/Z.lean: Closed module has no Golden/Frozen/state/D5/Z.lean.json"
    );
    assert_eq!(rows[1]["Path"], "D5/lower.lean");
    assert_eq!(
        rows[1]["Message"],
        "MODULE_STATE_INPUT_INVALID module=D5/lower.lean: path does not encode a canonical repository Lean module"
    );
}

#[test]
fn selected_skeleton_and_capacity_checks_run_in_priority_order() {
    let path = "Blueprint/D5/F.scribe.cs";
    let (out, times) = scoped(&[(path, 1)], false, &[], |ctx, r| {
        fixture_body(ctx, r, &indexmap::IndexMap::new(), || Ok(vec![]))
    });
    let ev = events(&times);
    let positions = |id: &str| ev.iter().position(|e| e.0 == id).unwrap();
    assert!(positions("rule-sl-025") < positions("rule-sl-003"));
    assert!(positions("rule-sl-003") < positions("rule-sl-032"));
    assert_eq!(out.exit, 1, "{}", out.stderr);
    let v = parsed(&out);
    let rows = v["diagnostics"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{v}");
    assert_eq!(rows[0]["RuleId"]["Value"], "SL-022");
    assert_eq!(rows[0]["AdmissionEffect"], HUMAN);
    assert_eq!(rows[1]["RuleId"]["Value"], "SL-025");
    assert_eq!(rows[1]["Path"], path);
    assert_eq!(rows[1]["AdmissionEffect"], BLOCK);
}

#[test]
fn bootstrap_uses_the_raw_protected_paths_in_its_own_slot() {
    let changes = [("tools/z", 3), ("notes", 1), ("tools/a", 2)];
    let files = indexmap::IndexMap::new();
    let (out, times) = scoped(&changes, false, &[], |ctx, rule| {
        fixture_body(ctx, rule, &files, || Ok(vec![]))
    });
    assert_eq!(events(&times)[0], ("rule-sl-022".into(), "passed".into()));
    assert_eq!(out.exit, 3, "{}", out.stderr);
    assert!(out.stderr.is_empty());
    let v = parsed(&out);
    let rows = v["diagnostics"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (row, path) in rows.iter().zip(["tools/a", "tools/z"]) {
        assert_eq!(row["RuleId"]["Value"], "SL-022");
        assert_eq!(row["AdmissionEffect"], HUMAN);
        assert_eq!(row["DisplaySeverity"], 1);
        assert_eq!(row["Path"], path);
        assert_eq!(row["Message"], "protected-surface change detected (SL-022)");
    }
}

#[test]
fn real_bootstrap_annotation_other_gate_block_and_plane_have_distinct_votes() {
    for (name, extra, exit, failed) in [
        ("annotated", None, 3, false),
        ("gate", Some(HUMAN), 1, false),
        ("reject", Some(BLOCK), 1, true),
    ] {
        let mut observation = plane();
        observation.effect = BLOCK;
        let (out, t) = scoped(
            &[("tools/tests/changed", 1)],
            false,
            &[observation],
            |ctx, r| match r {
                DeltaRule::Capacity => Ok(extra
                    .map(|e| Finding::new("z\r\n##[warning]", "one\r##[two]\nend", Some(e)))
                    .into_iter()
                    .collect()),
                _ => fixture_body(ctx, r, &indexmap::IndexMap::new(), || {
                    panic!("unexpected utility check")
                }),
            },
        );
        assert_eq!(out.exit, exit, "{name} {}", out.stderr);
        let ev = events(&t);
        assert_eq!(ev.len(), 3);
        assert_eq!(ev[0], ("rule-sl-022".into(), "passed".into()));
        assert_eq!(ev[1].1, if failed { "failed" } else { "passed" });
        assert_eq!(ev[2].1, ev[1].1);
        let v = parsed(&out);
        assert_eq!(v["executed"], serde_json::json!(["SL-003", "SL-022"]));
        let rows = v["diagnostics"].as_array().unwrap();
        assert_eq!(rows.last().unwrap()["Title"], "plane");
        assert_eq!(
            rows[rows.len() - 2]["Message"],
            "protected-surface change detected (SL-022)"
        );
        assert_eq!(
            out.stderr,
            if extra.is_some() {
                "SL-003 z ##\\u005Bwarning]: one ##\\u005Btwo] end\n"
            } else {
                ""
            }
        );
    }
}

#[test]
fn earlier_body_or_later_applicability_failure_discards_partial_rows_then_recovers() {
    for (fail, broken) in [(true, true), (false, true), (false, false)] {
        let mut seen = vec![];
        let (out, t) = scoped(&[("tools/tests/changed", 1)], broken, &[plane()], |_, r| {
            seen.push(r as u8);
            if fail {
                Err("earlier body".into())
            } else {
                Ok(vec![Finding::new("p", "raw", Some(OBSERVE))])
            }
        });
        if broken {
            assert_eq!(seen, [22]);
            assert_eq!(out.exit, 2);
            assert_eq!(out.stdout, render::json(None, &[plane()]).unwrap());
            let error = if fail {
                "earlier body"
            } else {
                "Unable to translate bytes [FF] at index 0 from specified code page to Unicode."
            };
            assert_eq!(
                out.stderr,
                format!("Rule catalog execution failed closed: {error}\n")
            );
            assert_eq!(
                events(&t),
                [
                    (
                        "rule-sl-022".into(),
                        if fail {
                            "failed".into()
                        } else {
                            "passed".into()
                        }
                    ),
                    ("rule-passes".into(), "failed".into())
                ]
            );
        } else {
            assert_eq!(seen, [22, 3]);
            assert_eq!(out.exit, 0);
            assert!(out.stderr.is_empty());
            assert_eq!(parsed(&out)["diagnostics"].as_array().unwrap().len(), 3);
        }
    }
}

#[test]
fn current_explicit_exit_three_is_rejected_before_stdout() {
    let mut timing = fake(Duration::ZERO);
    let out = check_current(
        &mut timing,
        &[],
        || {
            Ok((
                || {
                    let mut d = pre(22, "p", "m");
                    d.effect = HUMAN;
                    Ok(vec![d])
                },
                |_| Ok(vec![]),
            ))
        },
        || Ok(Canonical::Accepted),
    );
    assert_eq!(out.exit, 2);
    assert!(out.stdout.is_empty());
    assert_eq!(
        out.stderr,
        "INFRASTRUCTURE_FAILURE output: explicit command returned an invalid exit code\n"
    );
}

#[test]
fn diagnostics_exhaust_all_short_effect_sequences_without_filtering_duplicates() {
    // Independent check of the C# RenderFindings branches (including report=false).
    for len in 0..=5 {
        for mut digits in 0..4u32.pow(len) {
            let mut set = Completed::default();
            let mut lines = String::new();
            let mut annotated = false;
            let mut blocked = false;
            for _ in 0..len {
                let (rule, effect) = match digits % 4 {
                    0 => (3, OBSERVE),
                    1 => (3, BLOCK),
                    2 => (15, HUMAN),
                    _ => (22, HUMAN),
                };
                digits /= 4;
                let mut row = pre(rule, "p", "m");
                row.effect = effect;
                match (rule, effect) {
                    (22, HUMAN) => annotated = true,
                    (_, BLOCK) => {
                        blocked = true;
                        lines.push_str("SL-003 p: m\n");
                    }
                    (_, HUMAN) => lines.push_str("SL-015 p: m\n"),
                    _ => {}
                }
                set.diagnostics.push(row);
            }
            let expected = if !lines.is_empty() {
                1
            } else if annotated {
                3
            } else {
                0
            };
            assert_eq!(render::decision(&set).unwrap().0 & 4 != 0, blocked);
            assert_eq!(
                render::findings(&set, false).unwrap(),
                (expected, String::new())
            );
            assert_eq!(render::findings(&set, true).unwrap(), (expected, lines));
        }
    }
}

#[test]
fn every_default_effect_and_override_matches_registered_severity() {
    for &d in DEFAULT {
        let nominal = match d.id {
            7 | 9 | 22 => HUMAN,
            23 | 28 | 34 => OBSERVE,
            _ => BLOCK,
        };
        assert_eq!(d.effect, nominal);
        for effect in [None, Some(OBSERVE), Some(BLOCK), Some(HUMAN)] {
            let row = d.stamp(Finding::new("p", "m", effect)).unwrap();
            assert_eq!(row.rule, i32::from(d.id));
            assert_eq!(row.title, d.title);
            assert_eq!(row.effect, effect.unwrap_or(nominal));
            assert_eq!(row.severity, if row.effect == BLOCK { 2 } else { 1 });
        }
    }
}

#[test]
fn every_current_exception_stops_at_its_own_priority_and_keeps_no_rows() {
    for (i, &fail) in CURRENT.iter().enumerate() {
        let mut seen = Vec::new();
        let mut t = fake(Duration::ZERO);
        let out = check_current(
            &mut t,
            &[],
            || {
                Ok((
                    || Ok(vec![pre(0, "z", "before")]),
                    |n| {
                        seen.push(n);
                        if n == fail {
                            Err(format!("body {n}"))
                        } else {
                            Ok(vec![Finding::new("a", "b", None)])
                        }
                    },
                ))
            },
            || Ok(Canonical::Accepted),
        );
        assert_eq!(seen, &CURRENT[..=i]);
        assert_eq!(out.exit, 2);
        assert!(out.stdout.is_empty());
        assert_eq!(
            out.stderr,
            format!("Rule catalog execution failed closed: body {fail}\n")
        );
    }
}

#[test]
fn every_selected_delta_exception_prevents_later_bodies() {
    use crate::source_entry::materials::ENGINEERING;
    let order = [22, 31, 25, 28, 8, 1, 17, 3, 30, 32, 34];
    for (i, &fail) in order.iter().enumerate() {
        let mut seen = vec![];
        let (out, t) = scoped(
            &[(ENGINEERING, 3), ("D5/X_Frontier/New.lean", 0)],
            false,
            &[],
            |_, r| {
                seen.push(r as u8);
                if r as u8 == fail {
                    Err(format!("body {fail}"))
                } else {
                    Ok(vec![Finding::new("p", "first", None)])
                }
            },
        );
        assert_eq!(seen, &order[..=i]);
        assert_eq!(out.exit, 2);
        assert!(out.stdout.is_empty());
        assert_eq!(
            out.stderr,
            format!("Rule catalog execution failed closed: body {fail}\n")
        );
        assert_eq!(events(&t).len(), i + 2);
    }
}

#[test]
fn narrative_selection_keeps_the_rule_timer_and_scans_only_the_changed_sources() {
    use std::path::Path;
    for (path, calls) in [("Blueprint/B.scribe.cs", 1), ("other.scribe.cs", 0)] {
        let mut seen = Vec::new();
        let (out, times) = scoped(&[(path, 1)], false, &[], |ctx, rule| {
            delta_body(
                ctx,
                rule,
                &Default::default(),
                Path::new("repo"),
                Path::new("install/managed"),
                |source| {
                    seen.push(source.to_owned());
                    Ok(vec!["diagnostic".encode_utf16().collect()])
                },
            )
        });
        assert_eq!(seen, vec!["now"; calls]);
        assert_eq!(
            events(&times)
                .iter()
                .filter(|e| e.0 == "rule-sl-032")
                .count(),
            calls
        );
        let result = parsed(&out);
        let rows: Vec<_> = result["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["RuleId"]["Value"] == "SL-032")
            .collect();
        assert_eq!(rows.len(), calls);
        if calls > 0 {
            assert_eq!(rows[0]["Path"], path);
            assert_eq!(rows[0]["Message"], "diagnostic");
            assert_eq!(rows[0]["AdmissionEffect"], BLOCK);
            assert_eq!(out.exit, 1);
        }
    }
}

#[test]
fn utility_runs_once_in_the_selected_slot_with_authenticated_materials() {
    use crate::source_entry::scoped::AuthenticatedModule;
    use std::path::Path;
    let path = "D5/Topic_A.lean";
    let files = [(
        path.to_owned(),
        AuthenticatedModule::duplicate_fixture(path, vec![]),
    )]
    .into();
    for (kind, selected) in [(0, true), (3, false), (0, true)] {
        let (out, times) = scoped(&[(path, kind)], false, &[], |ctx, rule| {
            if rule != DeltaRule::Utility {
                return Ok(vec![]);
            }
            delta_body(
                ctx,
                rule,
                &files,
                Path::new("repo"),
                Path::new("install/managed"),
                |_| panic!("unexpected Scribe scan"),
            )
        });
        let count = events(&times)
            .iter()
            .filter(|t| t.0 == "rule-sl-031")
            .count();
        assert_eq!(count, usize::from(selected), "{}", out.stderr);
        assert_eq!(out.exit, i32::from(selected), "{}", out.stderr);
        let v = parsed(&out);
        let rows = v["diagnostics"].as_array().unwrap();
        if selected {
            assert!(
                rows.iter()
                    .all(|r| r["RuleId"]["Value"] == "SL-031" && r["Path"] == path)
            );
            assert!(
                rows.iter()
                    .any(|r| r["Message"] == format!("UTILITY-MISSING module={path}")
                        && r["AdmissionEffect"] == BLOCK),
                "{v}"
            );
            assert!(rows.iter().any(|r| {
                r["Message"]
                    .as_str()
                    .unwrap()
                    .starts_with("UTILITY-OBSERVED ")
                    && r["AdmissionEffect"] == OBSERVE
            }));
        } else {
            assert!(rows.is_empty());
        }
    }
}

#[test]
fn verification_uses_the_threshold_and_preserves_plane_only_on_failure() {
    let mut scope = super::super::tests::scope(&[]);
    scope.inputs.observations.push(plane());
    for millis in [999, 1000, 1001] {
        for (failure, status) in [
            (None, "passed"),
            (Some(1), "failed"),
            (Some(2), "failed"),
            (None, "passed"),
        ] {
            let mut clock = fake(Duration::from_millis(millis));
            let out = scope.verify(&mut clock, |_| match failure {
                Some(1) => Err(ScribeFailure::Rejected("bad\n".into())),
                Some(_) => Err(ScribeFailure::Infrastructure("failure".into())),
                None => Ok(()),
            });
            let expected = if millis < 1000 {
                vec![]
            } else {
                vec![("scribe-verify".to_owned(), status.to_owned())]
            };
            assert_eq!(events(&clock.sink), expected);
            match failure {
                Some(exit) => {
                    let out = out.unwrap_err();
                    assert_eq!(out.exit, exit);
                    assert_eq!(
                        out.stderr,
                        if exit == 1 {
                            "bad\n\n"
                        } else {
                            "INFRASTRUCTURE_FAILURE failure\n"
                        }
                    );
                    assert_eq!(out.stdout, render::json(None, &[plane()]).unwrap());
                }
                None => assert!(out.is_ok()),
            }
        }
    }
}

#[test]
fn only_the_bootstrap_profile_selects_delta() {
    use dispatch::ScopedPass::*;
    for comparison in [false, true] {
        for baseline in [false, true] {
            assert_eq!(
                dispatch::scoped_pass(false, comparison, baseline),
                VerifyCurrent
            );
            assert_eq!(
                dispatch::scoped_pass(true, comparison, baseline),
                if comparison && baseline {
                    Delta
                } else {
                    Incomplete
                }
            );
        }
    }
}
