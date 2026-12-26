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

#[test]
fn project_requires_a_complete_selection_before_side_effects() {
    let temp = tempfile::tempdir().unwrap();
    let absent = temp.path().join("absent");
    let inputs = ProjectInputs {
        commands: invalid(&absent),
        assemblies: &absent,
        registered: &[],
    };
    let output = absent.join("results");
    for plan in [Plan::select(|_| false), Plan::from_filter(None).unwrap()] {
        assert!(execute_project(&plan, inputs, Some(&output)).is_err());
        assert!(!absent.exists());
    }
    let plan = Plan::select(|id| dispatch::producers().any(|p| p.identity().2 == id.test_id));
    assert_eq!(plan.cases().len(), 21);
    assert!(
        execute_project(&plan, inputs, Some(&output))
            .unwrap_err()
            .to_string()
            .contains("missing checkout")
    );
    assert!(!absent.exists());
    // No configured Git command. Assembly and direct reads still execute.
    let run = execute_project(&plan, inputs, None).unwrap();
    assert_eq!(run.summary.exit, 2);
    let direct = dispatch::producers()
        .filter(|p| !p.uses_inventory())
        .count();
    assert_eq!(run.summary.executed, direct);
    assert_eq!(direct, 9);
    assert_eq!(run.results.len(), 21);
    assert!(!absent.exists());
}

#[test]
fn queries_fail_individually_and_direct_reads_keep_their_precedence() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing");
    let issued = temp.path().join("solution");
    fs::write(&issued,r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#).unwrap();
    let files = [checkout::File {
        relative_path: "tools/StrataLint.sln".into(),
        full_path: issued,
    }];
    let commands = Inputs {
        git: &missing,
        ..invalid(&missing)
    };
    let inputs = ProjectInputs {
        commands,
        assemblies: &missing,
        registered: &files,
    };
    let plan = Plan::select(|id| {
        matches!(
            id.method_name,
            "EnumerateDeclaredReturnsEveryTrackedFileUnderThePrefix"
                | "CanonicalSolutionIncludesTruthOwnedTestProjectExactlyOnce"
                | "TestEvidenceReferencesOnlyIdentitySchemaAndProcessRuntime"
        )
    });
    for root in [None, Some(Path::new("")), Some(temp.path())] {
        let run = execute_project(&plan, inputs, root).unwrap();
        assert_eq!(
            run.summary,
            Summary {
                executed: 3,
                methods: 3,
                exit: 1
            }
        );
        assert!(matches!(&run.results[0], CaseResult::DirectoryNotFound(s)
            if s.starts_with("System.IO.DirectoryNotFoundException : ")));
        assert_eq!(run.results[1], CaseResult::Passed);
        assert!(matches!(&run.results[2],CaseResult::InvalidOperation(s)
            if s.contains("StrataLint.TestEvidence.dll") && !s.contains("csproj")));
        if let Some(dir) = run.directory {
            let report = fs::read_to_string(dir.join("canonical.trx")).unwrap();
            let doc = roxmltree::Document::parse(&report).unwrap();
            let rows: Vec<_> = doc
                .descendants()
                .filter(|n| n.has_tag_name("UnitTestResult"))
                .map(|n| {
                    (
                        n.attribute("testId").unwrap(),
                        n.attribute("outcome").unwrap(),
                    )
                })
                .collect();
            assert_eq!(
                rows,
                plan.cases()
                    .iter()
                    .zip(["Failed", "Passed", "Failed"])
                    .map(|(id, status)| (id.test_id, status))
                    .collect::<Vec<_>>()
            );
        } else {
            assert_ne!(root, Some(temp.path()));
        }
        assert!(!missing.exists());
    }
}

#[test]
fn checkout_exception_text_does_not_select_a_failure_kind() {
    use checkout::FailureKind as Kind;
    fn check(result: CaseResult, expected: FailureKind, text: &str) {
        let Export::Failed { kind, message } = result.export() else {
            panic!("expected a failed row")
        };
        assert_eq!(kind, expected);
        assert_eq!(message, text);
    }
    let detail = "System.Text.DecoderFallbackException : not a decoder";
    for (origin, kind, name) in [
        (
            Kind::Argument,
            FailureKind::Argument,
            "System.ArgumentException",
        ),
        (
            Kind::DirectoryNotFound,
            FailureKind::DirectoryNotFound,
            "System.IO.DirectoryNotFoundException",
        ),
        (
            Kind::FileNotFound,
            FailureKind::FileNotFound,
            "System.IO.FileNotFoundException",
        ),
        (
            Kind::UnauthorizedAccess,
            FailureKind::UnauthorizedAccess,
            "System.UnauthorizedAccessException",
        ),
        (Kind::Io, FailureKind::Io, "System.IO.IOException"),
        (
            Kind::InvalidData,
            FailureKind::InvalidData,
            "System.IO.InvalidDataException",
        ),
        (
            Kind::Json,
            FailureKind::Json,
            "System.Text.Json.JsonReaderException",
        ),
        (
            Kind::KeyNotFound,
            FailureKind::KeyNotFound,
            "System.Collections.Generic.KeyNotFoundException",
        ),
        (
            Kind::DecoderFallback,
            FailureKind::DecoderFallback,
            "System.Text.DecoderFallbackException",
        ),
        (
            Kind::InvalidOperation,
            FailureKind::InvalidOperation,
            "System.InvalidOperationException",
        ),
        (
            Kind::Timeout,
            FailureKind::TimeoutException,
            "System.TimeoutException",
        ),
        (
            Kind::Process,
            FailureKind::Win32Exception,
            "System.ComponentModel.Win32Exception",
        ),
    ] {
        let result = CaseResult::from(checkout::Failure {
            kind: origin,
            message: detail.into(),
        });
        assert_eq!(result.verdict(), Outcome::Failed);
        check(result, kind, &format!("{name} : {detail}"));
    }
    let decoder = CaseResult::from(cold::TypedOutcome::DecoderFallback {
        message: detail.into(),
    });
    let literal = CaseResult::from(cold::TypedOutcome::Standard(cold::Outcome::Failed {
        kind: architecture_policy::FailureKind::InvalidOperation,
        message: detail.into(),
    }));
    check(decoder, FailureKind::DecoderFallback, detail);
    check(
        literal,
        FailureKind::InvalidOperation,
        &format!("System.InvalidOperationException : {detail}"),
    );
}
#[test]
fn export_preserves_a_lexically_missing_checkout_across_retries() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    let real = base.join("physical");
    fs::create_dir_all(real.join("child")).unwrap();
    fs::create_dir(real.join("new")).unwrap();
    std::os::unix::fs::symlink(real.join("child"), base.join("alias")).unwrap();
    let root = base.join("alias/../new");
    assert!(root.is_dir());
    let mut commands = invalid(&root);
    commands.git = Path::new("/absolute/unused/git");
    let inputs = ProjectInputs {
        commands,
        assemblies: base,
        registered: &[],
    };
    let plan = Plan::select(|i| i.test_id.starts_with("5ef3592d"));
    let direct = || execute_project(&plan, inputs, None).unwrap();
    let control = direct();
    assert!(matches!(
        &control.results[..],
        [CaseResult::DirectoryNotFound(_)]
    ));
    let outside = base.join("outside");
    assert_eq!(
        execute_project(&plan, inputs, Some(&outside))
            .unwrap()
            .results,
        control.results
    );
    let lexical = base.join("new");
    for path in [
        lexical.clone(),
        lexical.join("trx"),
        outside.join("../new/reports"),
    ] {
        let result = execute_project(&plan, inputs, Some(&path));
        assert!(result.unwrap_err().to_string().contains("missing checkout"));
        assert!(!lexical.exists());
        assert_eq!(direct().results, control.results);
    }
    // Reversing the setup must also protect the raw Git working directory.
    fs::create_dir(&lexical).unwrap();
    fs::remove_dir(real.join("new")).unwrap();
    assert!(execute_project(&plan, inputs, Some(&real.join("new/results"))).is_err());
    assert!(!real.join("new").exists());
}

#[test]
fn parent_components_in_a_report_protect_only_the_directories_it_creates() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    let real = base.join("real");
    fs::create_dir_all(real.join("child")).unwrap();
    std::os::unix::fs::symlink("real/child", base.join("via")).unwrap();
    let checkout = real.join("new/input");
    let issued = base.join("issued");
    fs::write(&issued,r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#).unwrap();
    let registered = [checkout::File {
        relative_path: "tools/StrataLint.sln".into(),
        full_path: issued,
    }];
    let plan = Plan::select(|i| i.test_id.starts_with("ffab3fc8"));
    let inputs = ProjectInputs {
        commands: invalid(&checkout),
        assemblies: base,
        registered: &registered,
    };
    let control = execute_project(&plan, inputs, None).unwrap();
    assert_eq!(control.results, [CaseResult::Passed]);
    for name in [
        "real/new/input/../../elsewhere",
        "real/new/gap/../input/report",
        "outside/../via/../new/input",
        "via/../other/../new/input/report",
    ] {
        let result = execute_project(&plan, inputs, Some(&base.join(name)));
        assert!(result.unwrap_err().to_string().contains("missing checkout"));
        assert!(!real.join("new").exists());
        assert!(!base.join("outside").exists());
        assert!(!real.join("other").exists());
    }
    for name in [
        "outside/gap/../report",
        "outside/gap/../report",
        "real/new/peer/../report",
        "via/../other/a/../../new/second",
    ] {
        let result = execute_project(&plan, inputs, Some(&base.join(name))).unwrap();
        assert_eq!(result.results, control.results);
        assert!(result.directory.unwrap().join("canonical.trx").is_file());
        assert!(!checkout.exists());
    }
    assert!(base.join("outside/gap").is_dir());
    assert!(real.join("other/a").is_dir());
    assert!(real.join("new/second").is_dir());
    assert_eq!(
        execute_project(&plan, inputs, None).unwrap().results,
        control.results
    );
}

#[test]
fn empty_checkout_preserves_registered_inputs_and_independent_scratch_protection() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    let root = Path::new("");
    let temp = base.join("scratch");
    let report = base.join("separate");
    let issued = base.join("issued");
    fs::write(&issued,r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#).unwrap();
    let registered = [checkout::File {
        relative_path: "tools/StrataLint.sln".into(),
        full_path: issued,
    }];
    let plan = Plan::select(|i| i.test_id.starts_with("ffab3fc8"));
    let inputs = ProjectInputs {
        commands: invalid(root),
        assemblies: base,
        registered: &registered,
    };
    let control = execute_project(&plan, inputs, None).unwrap();
    assert_eq!(control.results, [CaseResult::Passed]);
    for _ in 0..2 {
        let run = execute_project(&plan, inputs, Some(&report)).unwrap();
        assert_eq!(run.results, control.results);
        assert!(run.directory.unwrap().join("canonical.trx").is_file());
    }
    assert!(
        guard_roots(&temp.join("report"), root, &temp)
            .unwrap_err()
            .to_string()
            .contains("fixture directory")
    );
    assert!(!temp.exists());
}

#[test]
fn later_report_links_can_reuse_only_previously_planned_directories() {
    use std::os::unix::fs::symlink;

    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    let checkout = base.join("protected");
    let issued = base.join("issued");
    fs::write(&issued,r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#).unwrap();
    let registered = [checkout::File {
        relative_path: "tools/StrataLint.sln".into(),
        full_path: issued,
    }];
    let plan = Plan::select(|i| i.test_id.starts_with("ffab3fc8"));
    let inputs = ProjectInputs {
        commands: invalid(&checkout),
        assemblies: base,
        registered: &registered,
    };
    let control = execute_project(&plan, inputs, None).unwrap();
    assert_eq!(control.results, [CaseResult::Passed]);
    symlink("gap", base.join("alias")).unwrap();
    symlink(base.join("gap/child"), base.join("absolute")).unwrap();
    symlink("absolute/..", base.join("back")).unwrap();
    symlink("gap/../loop", base.join("loop")).unwrap();
    let elsewhere = base.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink("gap", elsewhere.join("alias")).unwrap();
    for name in [
        "gap/../alias/../protected/results",
        "gap/child/../../back/../protected/../report",
        "gap/../absolute/report",
        "gap/../elsewhere/alias",
        "gap/../loop",
        "alias/../gap",
    ] {
        let error = execute_project(&plan, inputs, Some(&base.join(name))).unwrap_err();
        if name.contains("protected") {
            assert!(error.to_string().contains("missing checkout"));
        }
        assert!(!checkout.exists() && !base.join("gap").exists());
        assert!(!elsewhere.join("gap").exists());
    }
    for (name, at) in [
        ("gap/../alias", "gap"),
        ("gap/../alias/report", "gap/report"),
        ("gap/child/../../absolute/report", "gap/child/report"),
        ("gap/child/../../back/retry", "gap/retry"),
    ] {
        let result = execute_project(&plan, inputs, Some(&base.join(name))).unwrap();
        assert_eq!(result.results, control.results);
        let directory = result.directory.unwrap().canonicalize().unwrap();
        assert_eq!(
            directory.parent().unwrap(),
            base.join(at).canonicalize().unwrap()
        );
        assert!(directory.join("canonical.trx").is_file());
        assert!(!checkout.exists());
        fs::remove_dir_all(base.join("gap")).unwrap();
    }
}

#[test]
fn an_external_report_accepts_cancelled_missing_checkout_components() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    let issued = base.join("issued");
    fs::write(&issued,r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#).unwrap();
    let registered = [checkout::File {
        relative_path: "tools/StrataLint.sln".into(),
        full_path: issued,
    }];
    let plan = Plan::select(|i| i.test_id.starts_with("ffab3fc8"));
    for root in [base.join("gone/.."), base.join("gone/child/../..")] {
        let inputs = ProjectInputs {
            commands: invalid(&root),
            assemblies: base,
            registered: &registered,
        };
        let control = execute_project(&plan, inputs, None).unwrap();
        assert_eq!(control.results, [CaseResult::Passed]);
        let outside = base.join("elsewhere");
        let report = execute_project(&plan, inputs, Some(&outside)).unwrap();
        assert_eq!(report.results, control.results);
        assert!(report.directory.unwrap().join("canonical.trx").is_file());
        assert!(execute_project(&plan, inputs, Some(&base.join("gone/child/results"))).is_err());
        assert!(!base.join("gone").exists());
    }
}

#[test]
fn unrelated_reports_preserve_observations_across_blocked_prefixes() {
    use std::os::unix::fs::symlink;
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    let real = base.join("physical");
    fs::create_dir_all(real.join("child")).unwrap();
    fs::create_dir_all(real.join("ordinary/leaf")).unwrap();
    fs::create_dir_all(real.join("link/leaf")).unwrap();
    symlink(real.join("child"), base.join("via")).unwrap();
    fs::write(base.join("ordinary"), b"file").unwrap();
    symlink("missing", base.join("link")).unwrap();
    symlink("cycle", base.join("cycle")).unwrap();
    fs::create_dir_all(real.join("cycle/leaf")).unwrap();
    let too_long = format!("{}/..", "x".repeat(256));
    let issued = base.join("issued");
    fs::write(&issued,r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#).unwrap();
    let registered = [checkout::File {
        relative_path: "tools/StrataLint.sln".into(),
        full_path: issued,
    }];
    let plan = Plan::select(|i| i.test_id.starts_with("ffab3fc8"));
    for (index, name) in [
        "ordinary/..",
        "via/../ordinary/leaf",
        "via/../link/leaf",
        "link/..",
        "cycle/..",
        "via/../cycle/leaf",
        &too_long,
    ]
    .into_iter()
    .enumerate()
    {
        let root = base.join(name);
        let inputs = ProjectInputs {
            commands: invalid(&root),
            assemblies: base,
            registered: &registered,
        };
        let control = execute_project(&plan, inputs, None).unwrap();
        assert_eq!(control.results, [CaseResult::Passed]);
        let outside = base.join(format!("outside-{index}"));
        for _ in 0..2 {
            let exported = execute_project(&plan, inputs, Some(&outside)).unwrap();
            assert_eq!(exported.results, control.results);
            assert!(exported.directory.unwrap().join("canonical.trx").is_file());
        }
    }
}

#[test]
fn reports_never_supply_a_missing_link_target() {
    use std::os::unix::fs::symlink;
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    symlink("new", base.join("link")).unwrap();
    symlink(base.join("link"), base.join("chain")).unwrap();
    for name in ["link", "chain/leaf", "link/../leaf"] {
        let checkout = base.join(name);
        let plan = Plan::select(|i| i.test_id.starts_with("5ef3592d"));
        let inputs = ProjectInputs {
            commands: invalid(&checkout),
            assemblies: base,
            registered: &[],
        };
        let output = base.join("new/leaf/results");
        assert!(execute_project(&plan, inputs, Some(&output)).is_err());
        assert!(!base.join("new").exists());
    }
}

// The kernel can walk a short checkout spelling even when concatenating
// all of its relative link targets would exceed the syscall path limit.
#[test]
#[cfg(target_os = "linux")]
fn temporary_expansion_length_cannot_hide_a_missing_target() {
    use std::os::unix::fs::symlink;

    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    let segment = "a".repeat(153);
    fs::create_dir(base.join(&segment)).unwrap();
    symlink(
        format!("{}new", format!("{segment}/../").repeat(26)),
        base.join("single"),
    )
    .unwrap();
    for i in 0..32 {
        let next = if i < 31 {
            format!("link{}", i + 1)
        } else {
            "new".into()
        };
        symlink(
            format!("{segment}/../{next}"),
            base.join(format!("link{i}")),
        )
        .unwrap();
    }
    let plan = Plan::select(|i| i.test_id.starts_with("5ef3592d"));
    for link in ["single", "link0"] {
        let root = base.join(link);
        let mut commands = invalid(&root);
        commands.git = Path::new("/absolute/unused/git");
        let inputs = ProjectInputs {
            commands,
            assemblies: base,
            registered: &[],
        };
        let direct = || execute_project(&plan, inputs, None).unwrap().results;
        let control = direct();
        assert!(matches!(&control[..], [CaseResult::DirectoryNotFound(_)]));
        let outside = base.join(format!("outside-{link}"));
        assert_eq!(
            execute_project(&plan, inputs, Some(&outside))
                .unwrap()
                .results,
            control
        );
        for _ in 0..2 {
            let result = execute_project(&plan, inputs, Some(&base.join("new/reports")));
            assert!(result.unwrap_err().to_string().contains("missing checkout"));
            assert!(!base.join("new").exists());
            assert_eq!(direct(), control);
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn repeated_separators_do_not_hide_a_short_lexical_lookup() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    let plan = Plan::select(|i| i.test_id.starts_with("5ef3592d"));
    for pad in ["/", "./"] {
        let mut spelling = base.as_os_str().to_owned();
        spelling.push("/");
        spelling.push(pad.repeat(4096));
        spelling.push("new");
        let root = Path::new(&spelling);
        let mut commands = invalid(root);
        commands.git = Path::new("/absolute/unused/git");
        let inputs = ProjectInputs {
            commands,
            assemblies: base,
            registered: &[],
        };
        let direct = || execute_project(&plan, inputs, None).unwrap().results;
        let control = direct();
        assert!(matches!(&control[..], [CaseResult::DirectoryNotFound(_)]));
        for _ in 0..2 {
            assert!(execute_project(&plan, inputs, Some(&base.join("new/report"))).is_err());
            assert!(!base.join("new").exists());
            assert_eq!(direct(), control);
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn long_directory_aliases_preserve_the_actual_parent_of_a_missing_path() {
    use std::os::unix::fs::symlink;
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    for i in 0..20 {
        fs::create_dir(base.join(i.to_string())).unwrap();
    }
    let segment = "x".repeat(220);
    for i in 0..19 {
        let dir = base.join(i.to_string());
        symlink(format!("../{}", i + 1), dir.join(&segment)).unwrap();
        let tail = if i == 18 { "new" } else { "p" };
        symlink(format!("{segment}/{tail}"), dir.join("p")).unwrap();
    }
    let root = base.join("0/p");
    let mut commands = invalid(&root);
    commands.git = Path::new("/absolute/unused/git");
    let inputs = ProjectInputs {
        commands,
        assemblies: base,
        registered: &[],
    };
    let plan = Plan::select(|i| i.test_id.starts_with("5ef3592d"));
    let direct = execute_project(&plan, inputs, None).unwrap().results;
    assert!(matches!(&direct[..], [CaseResult::DirectoryNotFound(_)]));
    let outside = base.join("0/new/reports");
    for _ in 0..2 {
        let exported = execute_project(&plan, inputs, Some(&outside)).unwrap();
        assert_eq!(exported.results, direct);
        assert!(exported.directory.unwrap().join("canonical.trx").is_file());
        let inside = base.join("19/new/reports");
        let err = execute_project(&plan, inputs, Some(&inside)).unwrap_err();
        assert!(err.to_string().contains("missing checkout"));
        assert!(!base.join("19/new").exists());
    }
}

// A raw stat can fail even though the cold fixture resolves the same spelling
// component by component. Its physical checkout can differ from the file root.
#[cfg(target_os = "linux")]
#[test]
fn cold_build_export_cannot_supply_a_canonical_checkout() {
    let t = tempfile::tempdir().unwrap();
    let base = t.path();
    fs::create_dir_all(base.join("lex/new")).unwrap();
    fs::create_dir_all(base.join("real/sub")).unwrap();
    std::os::unix::fs::symlink("../real/sub", base.join("lex/via")).unwrap();
    let plan = Plan::select(|id| id.test_id.starts_with("50f3a152"));
    for (prefix, suffix) in [("lex", "via/../new"), ("real", "new")] {
        for pad in ["/", "./"] {
            let mut spelling = base.join(prefix).into_os_string();
            spelling.push("/");
            spelling.push(pad.repeat(4096));
            spelling.push(suffix);
            let root = Path::new(&spelling);
            let mut commands = invalid(root);
            commands.git = Path::new("/absolute/unused/git");
            let inputs = ProjectInputs {
                commands,
                assemblies: base,
                registered: &[],
            };
            let control = execute(&plan, commands, None).unwrap();
            assert_eq!(control.summary.exit, 2);
            let outside = base.join("external");
            assert_eq!(
                execute_project(&plan, inputs, Some(&outside))
                    .unwrap()
                    .results,
                control.results
            );
            let missing = base.join("real/new");
            let output = missing.join("reports");
            for attempt in 0..2 {
                let result = if attempt == 0 {
                    execute(&plan, commands, Some(&output))
                } else {
                    execute_project(&plan, inputs, Some(&output))
                };
                assert!(result.unwrap_err().to_string().contains("missing checkout"));
                assert!(!missing.exists());
                assert_eq!(
                    execute(&plan, commands, None).unwrap().results,
                    control.results
                );
            }
        }
    }
}

// Every fixture checks where its scratch parent lies relative to the
// canonical checkout. A report must never make that comparison start working.
#[test]
fn every_copy_fixture_protects_the_physical_checkout() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    fs::create_dir_all(root.join("lex/new")).unwrap();
    fs::create_dir_all(root.join("real/sub")).unwrap();
    fs::create_dir_all(root.join("real/new")).unwrap();
    std::os::unix::fs::symlink("../real/sub", root.join("lex/via")).unwrap();
    let checkout = root.join("lex/via/../gap/../new");
    let mut commands = invalid(&checkout);
    commands.git = Path::new("/absolute/unused/git");
    let inputs = ProjectInputs {
        commands,
        assemblies: root,
        registered: &[],
    };
    let missing = root.join("real/gap");
    let dest = missing.join("reports");
    let cold = Plan::select(|id| id.test_id == cold::Case::Candidate.test_id());
    let original = execute(&cold, commands, None).unwrap();
    assert!(matches!(&original.results[..], [CaseResult::Error(_)]));
    for fixture in copy::CASES
        .into_iter()
        .filter(|c| *c != copy::Case::Checkout)
    {
        let plan = Plan::select(|id| id.test_id == fixture.test_id());
        let outside = root.join("external");
        let control = execute(&plan, commands, None).unwrap();
        let exported = execute_project(&plan, inputs, Some(&outside)).unwrap();
        for result in [control, exported] {
            assert!(matches!(&result.results[..], [CaseResult::LaunchFailed(_)]));
        }
        for run in [
            execute(&plan, commands, Some(&dest)),
            execute_project(&plan, inputs, Some(&dest)),
        ] {
            assert!(run.unwrap_err().to_string().contains("missing checkout"));
            assert!(!missing.exists());
            assert_eq!(
                execute(&cold, commands, None).unwrap().results,
                original.results
            );
        }
    }
    assert!(
        missing_directory(Path::new(""), Lookup::Canonical)
            .unwrap()
            .is_none()
    );
}

// An invocation with a narrower filter can run between attempts at the
// cold build. Its export must leave the same roots missing for the retry.
#[test]
fn changing_selection_cannot_supply_a_physical_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let physical = temp.path().canonicalize().unwrap();
    let base = physical.as_path();
    let lex = base.join("lex");
    let real = base.join("real");
    fs::create_dir_all(lex.join("new")).unwrap();
    fs::create_dir_all(real.join("sub")).unwrap();
    std::os::unix::fs::symlink("../real/sub", lex.join("via")).unwrap();
    // At the native pathname limit a stat can fail while canonicalization
    // still reaches the missing physical directory. Beyond that point
    // Darwin can reject both operations before reaching the symlink.
    #[cfg(target_os = "macos")]
    let limit = libc::PATH_MAX as usize;
    #[cfg(not(target_os = "macos"))]
    let limit = 4096;
    let missing = real.join("new");
    let suffix = "via/../new";
    let short = lex.as_os_str().len() + 1 + suffix.len();
    for pad in ["/", "./"] {
        for width in [short, limit - 1, limit, limit + 1, short + 4096 * pad.len()] {
            let mut spelling = lex.as_os_str().to_owned();
            spelling.push("/");
            let extra = width - short;
            spelling.push(pad.repeat(extra / pad.len()));
            spelling.push("/".repeat(extra % pad.len()));
            spelling.push(suffix);
            assert_eq!(spelling.len(), width);
            let root = Path::new(&spelling);
            let lookup = |p: &Path| p.canonicalize().map_err(|e| e.kind());
            fs::create_dir(&missing).unwrap();
            if width < limit {
                assert!(root.is_dir());
            } else {
                assert_eq!(
                    Errno::from_io_error(&fs::metadata(root).unwrap_err()),
                    Some(Errno::NAMETOOLONG)
                );
            }
            let resolved = lookup(root);
            fs::remove_dir(&missing).unwrap();
            if width <= limit || resolved.is_ok() {
                assert_eq!(resolved.unwrap(), missing);
                assert_eq!(lookup(root), Err(io::ErrorKind::NotFound));
                check_cross_selection(base, root, &missing, true);
            } else {
                assert_eq!(resolved, lookup(root));
                assert_eq!(
                    Errno::from_io_error(&root.canonicalize().unwrap_err()),
                    Some(Errno::NAMETOOLONG)
                );
                check_cross_selection(base, root, &missing, false);
            }
        }
    }
}

fn check_cross_selection(base: &Path, root: &Path, missing: &Path, reachable: bool) {
    let mut commands = invalid(root);
    commands.git = Path::new("/absolute/unused/git");
    let project = ProjectInputs {
        commands,
        assemblies: base,
        registered: &[],
    };
    let out = missing.join("report");
    let cold = Plan::select(|id| id.test_id.starts_with("50f3a152"));
    let control = execute(&cold, commands, None).unwrap();
    assert_eq!(control.summary.exit, 2);
    let checkout = Plan::select(|id| id.test_id.starts_with("96599045"));
    let files = Plan::select(|id| {
        ["5ef3592d", "b361f0e6", "e0cc2785"]
            .iter()
            .any(|p| id.test_id.starts_with(p))
    });
    for file_only in [false, true] {
        let result = if file_only {
            execute_project(&files, project, Some(&out))
        } else {
            execute(&checkout, commands, Some(&out))
        };
        if reachable {
            assert!(result.unwrap_err().to_string().contains("missing checkout"));
            assert!(!missing.exists());
        } else {
            let report = result.unwrap().directory.unwrap();
            assert!(report.join("canonical.trx").is_file());
        }
        assert_eq!(
            execute(&cold, commands, None).unwrap().results,
            control.results
        );
        if !reachable {
            fs::remove_dir_all(missing).unwrap();
        }
    }
}

#[test]
fn report_cannot_supply_the_next_selections_scratch_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let temp = root.join("missing");
    let output = temp.join("report");
    let external = root.join("separate");
    assert!(
        guard_roots(&output, root, &temp)
            .unwrap_err()
            .to_string()
            .contains("fixture directory")
    );
    guard_roots(&external, root, &temp).unwrap();
    assert!(!temp.exists());
    fs::create_dir(&temp).unwrap();
    guard_roots(&output, root, &temp).unwrap();
    assert!(!output.exists());
    for project in [false, true] {
        for copy in [false, true] {
            for cold in [false, true] {
                assert_eq!(
                    policy::protect_roots(project, copy, cold),
                    project || copy || cold
                );
            }
        }
    }
}

#[test]
fn graph_rows_run_independently_of_checkout_and_make() {
    let temp = tempfile::tempdir().unwrap();
    let absent = temp.path().join("absent");
    let inputs = ProjectInputs {
        commands: invalid(&absent),
        registered: &[],
        assemblies: &absent,
    };
    let plan = Plan::select(|i| i.class_name.ends_with(".ProductionSourceGraphTests"));
    assert_eq!(plan.cases().len(), 3);
    for case in plan.cases() {
        let single = Plan::select(|i| i.test_id == case.test_id);
        let run = execute_project(&single, inputs, None).unwrap();
        assert_eq!(run.results, [CaseResult::Passed]);
        assert_eq!(run.summary.executed, 1);
    }
    let run = execute_project(&plan, inputs, Some(&temp.path().join("results"))).unwrap();
    assert_eq!(
        (run.summary.executed, run.summary.methods, run.summary.exit),
        (3, 3, 0)
    );
    assert!(!absent.exists());
    assert!(execute(&plan, inputs.commands, None).is_err());
}

#[test]
fn filtered_banned_checks_use_only_their_registered_file() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("violations");
    let missing = t.path().join("no-checkout");
    let registered = [checkout::File {
        relative_path: "tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs".into(),
        full_path: file.clone(),
    }];
    let inputs = ProjectInputs {
        commands: invalid(&missing),
        assemblies: &missing,
        registered: &registered,
    };
    let plan = Plan::select(|i| i.test_id.starts_with("e1e987d1"));
    let source = "// banned-api-proof\n".repeat(27);
    fs::write(&file, &source).unwrap();
    let go = || execute_project(&plan, inputs, None).unwrap().results;
    assert_eq!(go(), [CaseResult::Passed]);
    fs::write(&file, []).unwrap();
    assert!(
        matches!(&go()[..],[CaseResult::Assertion(message)] if message.ends_with("Actual:   0"))
    );
    fs::remove_file(&file).unwrap();
    assert!(matches!(&go()[..], [CaseResult::FileNotFound(_)]));
    fs::write(&file, &source).unwrap();
    assert_eq!(go(), [CaseResult::Passed]);
    assert!(!missing.exists());
}

#[test]
fn fast_rows_respect_map_priority_and_keep_independent_failures() {
    let t = tempfile::tempdir().unwrap();
    let source = "// banned-api-proof\n".repeat(27);
    let key = fast::Material::Violations.relative_path();
    let fallback = t.path().join(key);
    fs::create_dir_all(fallback.parent().unwrap()).unwrap();
    fs::write(&fallback, &source).unwrap();
    let input = ProjectInputs {
        commands: invalid(t.path()),
        assemblies: t.path(),
        registered: &[],
    };
    let plan = Plan::select(|i| {
        i.class_name.ends_with(".BannedApiCoverageTests")
            || i.class_name.ends_with(".ProductionSourceGraphTests")
    });
    let run = |i| execute_project(&plan, i, None).unwrap();
    let outcomes = run(input);
    assert_eq!(
        (
            outcomes.summary.executed,
            outcomes.summary.methods,
            outcomes.summary.exit
        ),
        (6, 6, 1)
    );
    let absent = t.path().join("not-issued");
    let registered = [
        checkout::File {
            relative_path: key.into(),
            full_path: absent.clone(),
        },
        checkout::File {
            relative_path: key.into(),
            full_path: fallback,
        },
    ];
    let with_map = ProjectInputs {
        registered: &registered,
        ..input
    };
    let failed = run(with_map);
    for ((id, before), after) in plan
        .cases()
        .iter()
        .zip(&outcomes.results)
        .zip(&failed.results)
    {
        if id.test_id.starts_with("15f516c4") {
            assert!(matches!(before, CaseResult::DirectoryNotFound(_)));
            assert_eq!(before, after);
        } else if id.class_name.ends_with(".BannedApiCoverageTests") {
            assert_eq!(before, &CaseResult::Passed);
            assert!(
                matches!(after,CaseResult::FileNotFound(message) if message.contains("not-issued"))
            );
        } else {
            assert_eq!(before, &CaseResult::Passed);
            assert_eq!(before, after);
        }
    }
    let encoded: Vec<_> = std::iter::once(0xfeff)
        .chain(source.encode_utf16())
        .flat_map(u16::to_be_bytes)
        .collect();
    fs::write(&absent, encoded).unwrap();
    assert_eq!(run(with_map).results, outcomes.results);
}

#[test]
fn fast_selection_does_not_require_a_checkout_to_export_registered_results() {
    let t = tempfile::tempdir().unwrap();
    let issued = t.path().join("proof");
    fs::write(&issued, "// banned-api-proof\n".repeat(27)).unwrap();
    let registered = [checkout::File {
        relative_path: fast::Material::Violations.relative_path().into(),
        full_path: issued,
    }];
    let plan = Plan::select(|id| id.test_id.starts_with("e1e987d1"));
    for (files, exit) in [(&registered[..], 0), (&[][..], 1)] {
        let input = ProjectInputs {
            commands: invalid(Path::new("")),
            assemblies: t.path(),
            registered: files,
        };
        let plain = execute_project(&plan, input, None).unwrap();
        assert_eq!((plain.summary.executed, plain.summary.exit), (1, exit));
        let report = t.path().join(format!("out-{exit}"));
        for _ in 0..2 {
            let run = execute_project(&plan, input, Some(&report)).unwrap();
            assert_eq!(run.results, plain.results);
            assert!(run.directory.unwrap().join("canonical.trx").is_file());
        }
    }
}

#[test]
fn fast_exceptions_have_one_type_and_graph_failures_stay_executed() {
    let message = "System.InvalidOperationException : Sequence contains no elements";
    let result = CaseResult::from(fast::Outcome::Failed {
        kind: fast::FailureKind::InvalidOperation,
        message: message.into(),
    });
    assert_eq!(result, CaseResult::InvalidOperation(message.into()));
    let result = CaseResult::from(graph::Outcome::Failed {
        kind: graph::FailureKind::UnsupportedSyntax,
        message: "syntax".into(),
    });
    assert_eq!(result, CaseResult::UnsupportedSyntax("syntax".into()));
    assert_eq!(result.verdict(), Outcome::Failed);
}

#[test]
fn only_the_file_theory_can_request_the_registered_source() {
    for method in remote::CASES {
        let id = method.test_id.as_bytes();
        let file = method.test_id.starts_with("f67f0615");
        assert_eq!(policy::valid_remote_input(id, None), !file);
        assert_eq!(
            policy::valid_remote_input(id, Some(remote::WORKTREE.as_bytes())),
            file
        );
        assert!(!policy::valid_remote_input(
            id,
            Some(b"WorktreeCommandTests.cs")
        ));
    }
}

#[test]
fn remote_literals_and_revision_arguments_run_without_any_repository() {
    let temp = tempfile::tempdir().unwrap();
    let absent = temp.path().join("missing");
    let inputs = ProjectInputs {
        commands: invalid(&absent),
        registered: &[],
        assemblies: &absent,
    };
    let plan = Plan::select(|i| {
        i.class_name
            .ends_with(".RemoteStateEarlyFeedbackPolicyTests")
            && !i.test_id.starts_with("f67f0615")
    });
    let run = execute_project(&plan, inputs, None).unwrap();
    assert_eq!(
        (run.summary.executed, run.summary.methods, run.summary.exit),
        (15, 12, 0)
    );
    assert!(
        run.results
            .iter()
            .all(|result| matches!(result, CaseResult::Passed))
    );
    assert!(!absent.exists());
    for id in plan.cases() {
        let single = Plan::select(|i| i.test_id == id.test_id);
        let run = execute_project(&single, inputs, None).unwrap();
        assert_eq!(run.results, [CaseResult::Passed]);
    }
    assert!(execute(&plan, inputs.commands, None).is_err());
}

#[test]
fn remote_file_uses_original_key_reports_the_failure_and_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join(remote::WORKTREE);
    let registered = root.join("registered");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, "class OK {}").unwrap();
    let fallback = ProjectInputs {
        commands: invalid(root),
        registered: &[],
        assemblies: root,
    };
    let map = [checkout::File {
        relative_path: remote::WORKTREE.into(),
        full_path: registered.clone(),
    }];
    let selected = ProjectInputs {
        registered: &map,
        ..fallback
    };
    let plan = Plan::select(|i| i.test_id.starts_with("f67f0615"));
    let run = |context| execute_project(&plan, context, None).unwrap().results;
    assert_eq!(run(fallback), [CaseResult::Passed]);
    assert!(matches!(&run(selected)[..], [CaseResult::FileNotFound(_)]));
    fs::write(&registered, "class {").unwrap();
    assert!(
        matches!(&run(selected)[..],[CaseResult::Assertion(msg)] if msg.contains("Assert.Empty()") && msg.contains(remote::WORKTREE))
    );
    let all = Plan::select(|i| {
        i.class_name
            .ends_with(".RemoteStateEarlyFeedbackPolicyTests")
    });
    let report = root.join("reports");
    let bad = execute_project(&all, selected, Some(&report)).unwrap();
    assert_eq!(
        (bad.summary.executed, bad.summary.methods, bad.summary.exit),
        (16, 13, 1)
    );
    assert_eq!(
        bad.results
            .iter()
            .filter(|r| **r == CaseResult::Passed)
            .count(),
        15
    );
    let prior = bad.directory.unwrap().join("canonical.trx");
    let bytes = fs::read(&prior).unwrap();
    fs::write(&registered, "class Recovered {}").unwrap();
    let good = execute_project(&all, selected, Some(&report)).unwrap();
    assert_eq!(
        (
            good.summary.executed,
            good.summary.methods,
            good.summary.exit
        ),
        (16, 13, 0)
    );
    assert_ne!(prior, good.directory.unwrap().join("canonical.trx"));
    assert_eq!(fs::read(prior).unwrap(), bytes);
}

#[test]
fn empty_remote_file_name_is_an_executed_failure_with_or_without_export() {
    let dir = tempfile::tempdir().unwrap();
    let map = [checkout::File {
        relative_path: remote::WORKTREE.into(),
        full_path: PathBuf::new(),
    }];
    let plan = Plan::select(|i| i.test_id.starts_with("f67f0615"));
    let input = ProjectInputs {
        commands: invalid(dir.path()),
        registered: &map,
        assemblies: dir.path(),
    };
    let plain = execute_project(&plan, input, None).unwrap();
    assert!(matches!(&plain.results[..], [CaseResult::Io(_)]));
    let reports = dir.path().join("reports");
    for _ in 0..2 {
        let run = execute_project(&plan, input, Some(&reports)).unwrap();
        assert_eq!((run.summary.executed, run.summary.exit), (1, 1));
        assert_eq!(run.results, plain.results);
        assert!(run.directory.unwrap().join("canonical.trx").is_file());
    }
}

#[test]
fn reports_cannot_replace_missing_remote_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let absent = dir.path().join("missing");
    let map = [checkout::File {
        relative_path: remote::WORKTREE.into(),
        full_path: absent.join("member"),
    }];
    let plan = Plan::select(|i| i.test_id.starts_with("f67f0615"));
    for registered in [&map[..], &[][..]] {
        let args = ProjectInputs {
            commands: invalid(&absent),
            registered,
            assemblies: dir.path(),
        };
        for path in [absent.join("reports"), absent.join("member/reports")] {
            assert!(execute_project(&plan, args, Some(&path)).is_err());
            assert!(!absent.exists());
        }
        let run = execute_project(&plan, args, Some(&dir.path().join("reports"))).unwrap();
        assert_eq!((run.summary.executed, run.summary.exit), (1, 1));
    }
}

#[test]
fn only_the_executable_inventory_may_select_the_entry_producer() {
    for id in crate::execution::CASES {
        let entry = id.method_name == "TrackedDotnetExecutableEntryPointsAreEnumerated";
        assert_eq!(policy::entry_route(id.test_id.as_bytes(), true), entry);
        assert_eq!(policy::entry_route(id.test_id.as_bytes(), false), !entry);
    }
    let method = entries::METHODS[0];
    assert!(!policy::entry_route(&method.test_id.as_bytes()[..35], true));
    assert!(!policy::entry_route(
        method.test_id.to_uppercase().as_bytes(),
        true
    ));
}

#[test]
fn entry_selection_is_lazy_and_protects_missing_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("missing");
    let output = root.join("out");
    let mut input = ProjectInputs {
        commands: invalid(&root),
        assemblies: &root,
        registered: &[],
    };
    let run = |plan: &Plan, input: ProjectInputs<'_>, export: Option<&Path>| {
        execute_referenced(plan, input, &[], &[], export)
    };
    let entry = Plan::select(|i| i.test_id == entries::METHODS[0].test_id);
    let other = Plan::select(|i| i.test_id == graph::METHODS[0].test_id());
    assert_eq!(run(&other, input, None).unwrap().summary.exit, 0);
    assert!(execute_project(&entry, input, None).is_err());
    assert!(run(&Plan::select(|_| true), input, Some(&output)).is_err());
    assert!(run(&entry, input, Some(&output)).is_err());
    assert!(!root.exists());
    for export in [None, Some(Path::new("")), Some(temp.path())] {
        let observed = run(&entry, input, export).unwrap();
        assert_eq!(
            observed.summary,
            Summary {
                executed: 0,
                methods: 0,
                exit: 2
            }
        );
        assert_eq!(
            observed.results,
            [CaseResult::Error(
                "expected an absolute Git executable".into()
            )]
        );
    }
    let git = root.join("git");
    input.commands.git = &git;
    let observed = run(&entry, input, None).unwrap();
    assert_eq!(
        observed.summary,
        Summary {
            executed: 1,
            methods: 1,
            exit: 1
        }
    );
    assert!(matches!(
        observed.results.as_slice(),
        [CaseResult::DirectoryNotFound(_)]
    ));
    assert!(!root.exists());
}

#[test]
fn inventory_exports_preserve_each_missing_file_and_its_parent() {
    use crate::platform::Assembly;
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let link = root.join("alias");
    symlink(root, &link).unwrap();
    let program = root.join("Program.cs");
    let project = root.join("App.csproj");
    let app = root.join("App.dll");
    let runtime = root.join("runtime/System.dll");
    let input = ProjectInputs {
        commands: invalid(root),
        assemblies: root,
        registered: &[
            checkout::File {
                relative_path: "tools/App/Program.cs".into(),
                full_path: program.clone(),
            },
            checkout::File {
                relative_path: "tools/App/App.csproj".into(),
                full_path: project.clone(),
            },
        ],
    };
    let entry = Plan::select(|id| id.test_id == entries::METHODS[0].test_id);
    let other = Plan::select(|id| id.test_id == graph::METHODS[0].test_id());
    let framework = Assembly {
        path: &runtime,
        identity: "",
        mvid: "",
        sha256: "",
    };
    let application = Assembly {
        path: &app,
        ..framework
    };
    use crate::platform::{PinnedReferences, ReferenceManifest};
    let pins = PinnedReferences {
        framework: ReferenceManifest {
            root: runtime.parent().unwrap(),
            sha256: [0; 32],
            files: &[framework],
        },
        application: ReferenceManifest {
            root,
            sha256: [0; 32],
            files: &[application],
        },
    };
    let run = |plan: &Plan, output: &Path| {
        execute_referenced(plan, input, &[framework], &[application], Some(output))
    };
    let pinned = |plan: &Plan, output: &Path| execute_pinned(plan, input, pins, Some(output));
    let parent = runtime.parent().unwrap();
    let census = Plan::select(|id| id.test_id == census::METHOD.test_id);
    let sibling = parent.join("results");
    assert!(pinned(&census, &sibling).is_err());
    assert!(run(&entry, &sibling).is_err());
    assert!(pinned(&entry, &sibling).is_err());
    assert!(!parent.exists());
    for path in [&program, &project, &app, &runtime] {
        let alias = link.join(path.strip_prefix(root).unwrap());
        for output in [
            path.join("results"),
            alias.join("..").join("out"),
            root.join("gap/../alias")
                .join(path.strip_prefix(root).unwrap())
                .join("out"),
        ] {
            for _ in 0..2 {
                let blocked = pinned(&census, &output).unwrap_err();
                assert!(blocked.to_string().contains("inventory input"), "{blocked}");
                assert!(pinned(&entry, &output).is_err());
                let err = run(&entry, &output).unwrap_err();
                assert!(err.to_string().contains("inventory input"), "{err}");
                assert!(!path.exists() && !root.join("gap").exists());
            }
        }
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"can restore").unwrap();
        fs::remove_file(path).unwrap();
    }
    let safe = root.join("reports");
    assert_eq!(run(&entry, &safe).unwrap().summary.exit, 2);
    assert_eq!(pinned(&other, &runtime).unwrap().summary.exit, 0);
    assert_eq!(run(&other, &runtime).unwrap().summary.exit, 0);
}

#[test]
fn paired_table_export_preserves_the_effective_project_and_its_missing_parent() {
    use crate::platform::ReferenceManifest;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let rel = "tools/StrataLint.TestEvidence/StrataLint.TestEvidence.csproj";
    let checkout = root.join("host");
    let alias = root.join("alias");
    fs::create_dir(&checkout).unwrap();
    std::os::unix::fs::symlink(&checkout, &alias).unwrap();
    let selected = Plan::select(|id| id.test_id.starts_with("5e7c4204"));
    let other = Plan::select(|id| id.test_id.starts_with("e0cc2785"));
    let group = ReferenceManifest {
        root,
        sha256: [0; 32],
        files: &[],
    };
    let pins = PinnedReferences {
        framework: group,
        application: group,
    };
    let fallback = checkout.join(rel);
    let declared = root.join("catalog/Evidence.csproj");
    let files = [checkout::File {
        relative_path: rel.into(),
        full_path: declared.clone(),
    }];
    let run = |plan, registered, output: &Path| {
        let inputs = ProjectInputs {
            commands: invalid(&checkout),
            assemblies: root,
            registered,
        };
        execute_metadata(plan, inputs, pins, Some(output))
    };
    let output = alias.join(rel).join("../../../../outside");
    for at in [&fallback, &declared] {
        let registered = if at == &declared { &files[..] } else { &[] };
        for _ in 0..2 {
            for path in [
                at.join("out"),
                at.parent().unwrap().join("out"),
                at.join("../out"),
            ] {
                assert!(run(&selected, registered, &path).is_err());
            }
            if registered.is_empty() {
                assert!(run(&selected, registered, &output).is_err());
            }
            assert!(!at.exists());
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, b"restored").unwrap();
            fs::remove_file(at).unwrap();
            fs::remove_dir(at.parent().unwrap()).unwrap();
        }
    }
    // A different owner does not read the paired project. A declared path
    // takes precedence over the checkout fallback even when missing.
    assert_eq!(run(&other, &[], &output).unwrap().summary.exit, 2);
    fs::remove_dir(&fallback).unwrap();
    assert_eq!(run(&selected, &files, &output).unwrap().summary.exit, 2);
    assert!(!declared.exists());
}

#[test]
fn table_inputs_are_protected_before_report_creation() {
    use crate::platform::{Assembly, ReferenceManifest};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let budget = root.join("StrataLint.Lean.ecma335");
    let engine = root.join("StrataLint.Engine.ecma335");
    let files = [Assembly {
        path: &engine,
        identity: "",
        mvid: "",
        sha256: "",
    }];
    let group = ReferenceManifest {
        root,
        sha256: [0; 32],
        files: &files,
    };
    let pins = PinnedReferences {
        framework: group,
        application: group,
    };
    let input = ProjectInputs {
        commands: Inputs {
            lean_assembly: &budget,
            ..invalid(root)
        },
        assemblies: root,
        registered: &[],
    };
    for (method, missing) in [
        ("EngineReferencesExactlyDeclaredDependencies", &engine),
        (
            "CommandCutoffAndConfiguredFloorRemainIndependentlyPinned",
            &budget,
        ),
    ] {
        let plan = Plan::select(|id| id.method_name == method);
        assert_eq!(plan.cases().len(), 1);
        let collision = missing.join("reports");
        let err = execute_metadata(&plan, input, pins, Some(&collision)).unwrap_err();
        assert!(err.to_string().contains("input path"));
        assert!(!missing.exists());
        let run = execute_metadata(&plan, input, pins, None).unwrap();
        assert_eq!(run.summary.exit, 2);
        assert!(matches!(run.results.as_slice(), [CaseResult::Error(_)]));
    }
}

#[test]
fn census_requires_the_pinned_runner_and_keeps_independent_rows() {
    use crate::platform::{PinnedReferences, ReferenceManifest};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let input = ProjectInputs {
        commands: invalid(root),
        assemblies: root,
        registered: &[],
    };
    let group = ReferenceManifest {
        root,
        sha256: [0; 32],
        files: &[],
    };
    let pins = PinnedReferences {
        framework: group,
        application: group,
    };
    let plan = Plan::from_filter(Some("ProductionTypesAreNotReferencedOnlyByTests")).unwrap();
    assert_eq!(plan.cases().len(), 1);
    let id = plan.cases()[0].test_id;
    let output = root.join("results");
    assert!(execute_project(&plan, input, Some(&output)).is_err());
    assert!(execute_referenced(&plan, input, &[], &[], Some(&output)).is_err());
    assert!(!output.exists());
    let git_error = || CaseResult::Error("expected an absolute Git executable".into());
    let run = execute_pinned(&plan, input, pins, None).unwrap();
    assert_eq!(
        run.summary,
        Summary {
            executed: 0,
            methods: 0,
            exit: 2
        }
    );
    assert_eq!(run.results, [git_error()]);
    assert!(run.directory.is_none());
    let other = graph::METHODS[0].test_id();
    let pair = Plan::select(|x| x.test_id == id || x.test_id == other);
    let run = execute_pinned(&pair, input, pins, Some(&output)).unwrap();
    assert_eq!(
        run.summary,
        Summary {
            executed: 1,
            methods: 1,
            exit: 2
        }
    );
    for (case, result) in pair.cases().iter().zip(run.results) {
        if case.test_id == id {
            assert_eq!(result, git_error());
        } else {
            assert_eq!(result, CaseResult::Passed);
        }
    }
    let report = fs::read_to_string(run.directory.unwrap().join("canonical.trx")).unwrap();
    assert!(report.contains(id));
    assert!(report.contains(other));
    assert!(report.contains("expected an absolute Git executable"));
}

#[test]
fn only_the_census_uses_the_full_pinned_projection() {
    for id in crate::execution::CASES {
        let selected = id.method_name == census::METHOD.method_name;
        assert_eq!(selected, id.test_id == census::METHOD.test_id);
        for pinned in [false, true] {
            for route in [false, true] {
                let expected = if selected { pinned && route } else { !route };
                assert_eq!(
                    policy::census_route(id.test_id.as_bytes(), route, pinned),
                    expected
                );
            }
        }
    }
    assert!(!policy::census_route(
        &census::METHOD.test_id.as_bytes()[..35],
        true,
        true
    ));
}

#[test]
fn census_keeps_failures_distinct_from_unknown_bindings() {
    use census::{FailureKind as Kind, Outcome as Event};
    let failure = |kind| {
        CaseResult::from(Event::Failed {
            kind,
            message: "detail".into(),
        })
    };
    assert_eq!(
        failure(Kind::Assertion),
        CaseResult::Assertion("detail".into())
    );
    assert_eq!(
        failure(Kind::InvalidOperation),
        CaseResult::InvalidOperation("System.InvalidOperationException : detail".into())
    );
    assert_eq!(
        CaseResult::from(Event::Error {
            message: "unresolved".into()
        }),
        CaseResult::Error("unresolved".into())
    );
    assert_eq!(CaseResult::from(Event::Passed), CaseResult::Passed);
}
