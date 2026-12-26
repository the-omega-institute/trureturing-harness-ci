use super::*;
use std::cell::Cell;

fn invalid(root: &Path) -> Inputs<'_> {
    Inputs {
        checkout: root,
        git: Path::new("relative"),
        lean_assembly: root,
    }
}

fn row(id: Identity<'static>, result: CaseResult) -> Row {
    Row {
        assembly: id.assembly,
        class_name: id.class_name,
        method_name: id.method_name,
        display_name: id.display_name.to_owned(),
        test_id: id.test_id,
        result,
    }
}

fn seven() -> Plan {
    Plan::select(|id| {
        id.class_name.ends_with(".WorktreeCopyPolicyTests")
            || matches!(
                id.method_name,
                "CommandCutoffAndConfiguredFloorRemainIndependentlyPinned"
                    | "CandidateEnumerationAndHangGuardReadUntrackedBytes"
            )
    })
}

#[test]
fn selection_is_complete_before_execution_or_export() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("unused");
    for plan in [Plan::select(|_| false), Plan::from_filter(None).unwrap()] {
        assert!(execute(&plan, invalid(temp.path()), Some(&root)).is_err());
        assert!(!root.exists());
    }
    for (keys, expected) in [
        (&["x", "x"][..], Cardinality::Multiple),
        (&["xx", "X"], Cardinality::Empty),
        (&["X", "x"], Cardinality::One(1)),
    ] {
        assert_eq!(dispatch::resolve(keys, "x"), expected);
    }
}

#[test]
fn all_seven_real_producers_return_their_selected_identities_on_failure() {
    let plan = seven();
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(plan.cases().len(), 7);
    // No external command can start with a relative path. Metadata is a directory.
    for root in [None, Some(Path::new("")), Some(temp.path())] {
        let observed = execute(&plan, invalid(temp.path()), root).unwrap();
        assert_eq!(
            observed.summary,
            Summary {
                executed: 0,
                methods: 0,
                exit: 2
            }
        );
        assert_eq!(observed.results.len(), 7);
        assert!(
            observed
                .results
                .iter()
                .all(|r| matches!(r, CaseResult::Error(_)))
        );
        if let Some(directory) = observed.directory {
            assert_eq!(root, Some(temp.path()));
            let text = fs::read_to_string(directory.join("canonical.trx")).unwrap();
            let xml = roxmltree::Document::parse(&text).unwrap();
            let ids: Vec<_> = xml
                .descendants()
                .filter(|n| n.has_tag_name("UnitTestResult"))
                .map(|n| {
                    assert_eq!(n.attribute("outcome"), Some("Error"));
                    n.attribute("testId").unwrap()
                })
                .collect();
            assert_eq!(
                ids,
                plan.cases().iter().map(|i| i.test_id).collect::<Vec<_>>()
            );
        } else {
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
        }
    }
}

#[test]
fn ordinary_guard_exceptions_are_failures_even_without_export() {
    let temp = tempfile::tempdir().unwrap();
    let plan = Plan::select(|id| {
        id.class_name.ends_with(".WorktreeCopyPolicyTests")
            || id.method_name == "CandidateEnumerationAndHangGuardReadUntrackedBytes"
    });
    for root in [None, Some(temp.path())] {
        let hit = Cell::new(0);
        let calls = plan.cases().iter().map(|&id| {
            let hit = &hit;
            move || {
                hit.set(hit.get() + 1);
                let message = "expired & retry".to_owned();
                row(
                    id,
                    if id.class_name.ends_with(".WorktreeCopyPolicyTests") {
                        copy::Outcome::Skipped { message }.into()
                    } else {
                        cold::Outcome::Skipped { message }.into()
                    },
                )
            }
        });
        let observed = run(&plan, calls, root).unwrap();
        assert_eq!(hit.get(), 6);
        assert_eq!(
            observed.summary,
            Summary {
                executed: 6,
                methods: 3,
                exit: 1
            }
        );
        for item in observed.results {
            assert_eq!(item, CaseResult::HangGuard("expired & retry".to_owned()));
        }
        if let Some(dir) = observed.directory {
            let text = fs::read_to_string(dir.join("canonical.trx")).unwrap();
            let xml = roxmltree::Document::parse(&text).unwrap();
            assert_eq!(
                xml.descendants()
                    .filter(|n| n.has_tag_name("Message"))
                    .map(|n| n.text().unwrap())
                    .collect::<Vec<_>>(),
                ["Xunit.SkipException : expired & retry"; 6]
            );
        }
    }
}

#[test]
fn explicit_checkout_text_and_git_exceptions_are_executed_failures() {
    let temp = tempfile::tempdir().unwrap();
    let plan = Plan::select(|id| {
        matches!(
            id.method_name,
            "ExecutableSourcesUseTheCanonicalCopyImplementation"
                | "CandidateEnumerationAndHangGuardReadUntrackedBytes"
        )
    });
    assert_eq!(plan.cases().len(), 2);
    let launch = "System.ComponentModel.Win32Exception : no such file";
    let timeout = "System.TimeoutException : timeout & retry";
    for (copy_result, cold_result, expected, texts) in [
        (
            copy::Outcome::Failed {
                kind: copy::FailureKind::AssertTrueWithMessage,
                message: String::new(),
            },
            cold::Outcome::InventoryTimeout {
                message: timeout.into(),
            },
            [
                CaseResult::AssertTrueWithMessage(String::new()),
                CaseResult::InventoryTimeout(timeout.into()),
            ],
            [None, Some(timeout)],
        ),
        (
            copy::Outcome::LaunchFailed {
                message: launch.into(),
            },
            cold::Outcome::LaunchFailed {
                message: launch.into(),
            },
            [
                CaseResult::LaunchFailed(launch.into()),
                CaseResult::LaunchFailed(launch.into()),
            ],
            [Some(launch), Some(launch)],
        ),
    ] {
        let converted = [CaseResult::from(copy_result), CaseResult::from(cold_result)];
        assert_eq!(converted, expected);
        let calls = plan
            .cases()
            .iter()
            .copied()
            .zip(converted)
            .map(|(id, result)| move || row(id, result));
        let observed = run(&plan, calls, Some(temp.path())).unwrap();
        assert_eq!(
            observed.summary,
            Summary {
                executed: 2,
                methods: 2,
                exit: 1
            }
        );
        let report = observed.directory.unwrap().join("canonical.trx");
        let text = fs::read_to_string(report).unwrap();
        let xml = roxmltree::Document::parse(&text).unwrap();
        let messages: Vec<_> = xml
            .descendants()
            .filter(|n| n.has_tag_name("UnitTestResult"))
            .map(|r| {
                assert_eq!(r.attribute("outcome"), Some("Failed"));
                r.descendants()
                    .find(|n| n.has_tag_name("Message"))
                    .map(|n| n.text().unwrap())
            })
            .collect();
        assert_eq!(messages, texts);
    }
}

#[test]
fn methods_exclude_errors_and_include_failed_theories_once() {
    let plan = seven();
    let temp = tempfile::tempdir().unwrap();
    let results = [
        CaseResult::Passed,
        CaseResult::Assertion("a".into()),
        CaseResult::InvalidOperation("b".into()),
        CaseResult::UnsupportedSyntax("c".into()),
        CaseResult::ArgumentOutOfRange("d".into()),
        CaseResult::Passed,
        cold::Outcome::Error {
            message: "invalid metadata".into(),
        }
        .into(),
    ];
    let calls = plan
        .cases()
        .iter()
        .copied()
        .zip(results)
        .map(|(id, result)| move || row(id, result));
    let observed = run(&plan, calls, Some(temp.path())).unwrap();
    assert_eq!(
        observed.summary,
        Summary {
            executed: 6,
            methods: 3,
            exit: 2
        }
    );
    let text = fs::read_to_string(observed.directory.unwrap().join("canonical.trx")).unwrap();
    let xml = roxmltree::Document::parse(&text).unwrap();
    let counts = xml
        .descendants()
        .find(|n| n.has_tag_name("Counters"))
        .unwrap();
    for (key, expected) in [
        ("total", "7"),
        ("passed", "2"),
        ("failed", "4"),
        ("error", "1"),
    ] {
        assert_eq!(counts.attribute(key), Some(expected));
    }
}

#[test]
fn invalid_identities_and_interrupted_runs_never_publish() {
    let plan = seven();
    let temp = tempfile::tempdir().unwrap();
    for n in 0..=7 {
        let calls = plan.cases().iter().copied().take(n).map(|id| {
            move || {
                let mut got = row(id, CaseResult::Passed);
                if n == 7 {
                    got.assembly = "Other";
                }
                got
            }
        });
        assert!(run(&plan, calls, Some(temp.path())).is_err());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }
}

#[test]
fn occupied_destination_preserves_bytes_and_retry_isolated() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("export");
    fs::write(&path, "keep").unwrap();
    let plan = seven();
    assert!(execute(&plan, invalid(temp.path()), Some(&path)).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"keep");
    fs::remove_file(&path).unwrap();
    let first = execute(&plan, invalid(temp.path()), Some(&path)).unwrap();
    let second = execute(&plan, invalid(temp.path()), Some(&path)).unwrap();
    assert_ne!(first.directory, second.directory);
}

#[test]
fn export_requires_the_correct_counts_even_on_errors() {
    let expected = Counts {
        passed: 1,
        failed: 3,
        errors: 2,
    };
    for p in 0..=6 {
        for f in 0..=6 {
            for e in 0..=6 {
                let actual = Counts {
                    passed: p,
                    failed: f,
                    errors: e,
                };
                assert_eq!(
                    policy::matches_export(&expected, &actual, 6, 6),
                    expected == actual
                );
            }
        }
    }
    assert!(!policy::matches_export(&expected, &expected, 6, 5));
    assert!(!policy::matches_export(&expected, &expected, 5, 5));
    assert!(!policy::matches_export(
        &Counts::default(),
        &Counts::default(),
        0,
        0
    ));
}

#[test]
fn reporting_cannot_supply_a_missing_checkout() {
    let parent = tempfile::tempdir().unwrap();
    let missing = parent.path().join("missing");
    let mut inputs = invalid(&missing);
    inputs.git = Path::new("/absolute/unused/git");
    let plan =
        Plan::select(|id| id.method_name == "ExecutableSourcesUseTheCanonicalCopyImplementation");
    let external = parent.path().join("outside");
    let control = execute(&plan, inputs, None).unwrap();
    assert_eq!(control.summary.exit, 2);
    let report = execute(&plan, inputs, Some(&external)).unwrap();
    assert_eq!(report.results, control.results);
    assert!(report.directory.unwrap().join("canonical.trx").is_file());
    let alias = parent.path().join("alias");
    std::os::unix::fs::symlink(parent.path(), &alias).unwrap();
    for output in [
        missing.clone(),
        missing.join("reports"),
        alias.join("missing/reports"),
        external.join("../missing/reports"),
    ] {
        assert!(execute(&plan, inputs, Some(&output)).is_err());
        assert!(!missing.exists());
        assert_eq!(
            execute(&plan, inputs, None).unwrap().results,
            control.results
        );
    }
    fs::create_dir(&missing).unwrap();
    let recovered = execute(&plan, inputs, Some(&missing.join("results"))).unwrap();
    assert!(recovered.directory.unwrap().join("canonical.trx").exists());
}

#[test]
fn neither_producer_can_convert_an_assertion_to_success() {
    let message = "git init exited 17";
    for result in [
        CaseResult::from(copy::Outcome::Failed {
            kind: copy::FailureKind::Assertion,
            message: message.into(),
        }),
        CaseResult::from(cold::Outcome::Failed {
            kind: cold::FailureKind::Assertion,
            message: message.into(),
        }),
    ] {
        assert_eq!(result, CaseResult::Assertion(message.into()));
        assert_eq!(result.verdict(), Outcome::Failed);
        let Export::Failed {
            kind: FailureKind::Assertion,
            message: actual,
        } = result.export()
        else {
            panic!("expected an assertion failure")
        };
        assert_eq!(actual, message);
    }
}

#[test]
fn creation_follows_the_last_observation_and_identity_check() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("reports");
    let plan = seven();
    for wrong_last_id in [true, false] {
        let calls = plan.cases().iter().copied().enumerate().map(|(i, id)| {
            let path = &path;
            move || {
                assert!(!path.exists());
                let mut observed = row(id, CaseResult::Passed);
                if wrong_last_id && i == 6 {
                    observed.test_id = "unexpected";
                }
                observed
            }
        });
        let result = run(&plan, calls, Some(&path));
        assert_eq!(result.is_err(), wrong_last_id);
        assert_eq!(path.is_dir(), !wrong_last_id);
    }
}
