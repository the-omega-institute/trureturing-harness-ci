//! Mock only the external Git boundary. Use real private files, text decoding,
//! finding collection and production assertion order.
use super::*;
use crate::{CASES, Case, Check, Inputs};
use std::{cell::Cell, io};

#[test]
fn selection_and_failure_identity_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("missing");
    let inputs = Inputs {
        git: Path::new("relative"),
        checkout: dir.path(),
        lean_assembly: &bad,
    };
    for (case, method, id) in [
        (
            CASES[0],
            "CommandCutoffAndConfiguredFloorRemainIndependentlyPinned",
            "5e12f7a6-f27d-7876-bd52-5110cb00cd98",
        ),
        (
            CASES[1],
            "CandidateEnumerationAndHangGuardReadUntrackedBytes",
            "50f3a152-cd28-0ea4-28a0-9412b174542e",
        ),
    ] {
        let row = case.execute(inputs);
        let typed = case.execute_typed(inputs);
        assert_eq!(
            case.execute_typed_cancellable(inputs, &AtomicUsize::new(0)),
            typed
        );
        assert_eq!(typed.assembly, row.assembly);
        assert_eq!(typed.class_name, row.class_name);
        assert_eq!(typed.method_name, row.method_name);
        assert_eq!(typed.display_name, row.display_name);
        assert_eq!(typed.test_id, row.test_id);
        assert_eq!(typed.outcome, TypedOutcome::Standard(row.outcome.clone()));
        assert_eq!(row.assembly, "StrataLint.ArchitectureTests");
        assert_eq!(
            row.class_name,
            "StrataLint.ArchitectureTests.ColdBuildBudgetReviewLineTests"
        );
        assert_eq!(row.method_name, method);
        assert_eq!(row.display_name, format!("{}.{}", row.class_name, method));
        assert_eq!(row.test_id, id);
        assert_eq!(
            row.outcome,
            if case == Case::Candidate {
                error("expected an absolute trusted Git executable")
            } else {
                error(format!(
                    "Expected an issued StrataLint.Lean.dll at '{}'.",
                    bad.display()
                ))
            }
        );
    }
    for len in [0, 150_016, 150_017] {
        fs::write(&bad, vec![0; len]).unwrap();
        assert!(matches!(
            Case::Budget.execute(inputs).outcome,
            Outcome::Error { .. }
        ));
    }
}

#[test]
fn cancelled_candidate_does_not_launch_or_change_budget_selection() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");
    let inputs = Inputs {
        git: &missing,
        checkout: dir.path(),
        lean_assembly: &missing,
    };
    let signal = AtomicUsize::new(15);
    let run = || Case::Candidate.execute_typed_cancellable(inputs, &signal);
    let interrupted = run();
    assert_eq!(interrupted.test_id, Case::Candidate.test_id());
    assert!(matches!(
        interrupted.outcome,
        TypedOutcome::Standard(Outcome::Error { .. })
    ));
    assert_eq!(
        Case::Budget.execute_typed_cancellable(inputs, &signal),
        Case::Budget.execute_typed(inputs)
    );
    assert_eq!(signal.swap(0, Ordering::SeqCst), 15);
    assert!(matches!(
        run().outcome,
        TypedOutcome::Standard(Outcome::LaunchFailed { .. })
    ));
}

#[test]
fn isolation_preserves_config_without_inheriting_parent_index() {
    let cmd = command(Path::new("/external/git"));
    let removed: Vec<_> = cmd
        .get_envs()
        .filter(|(_, v)| v.is_none())
        .map(|(k, _)| k.to_str().unwrap())
        .collect();
    for key in [
        "GIT_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
    ] {
        assert!(removed.contains(&key));
    }
    for key in [
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "GIT_CONFIG_NOSYSTEM",
    ] {
        assert!(!removed.contains(&key));
    }
}

const NAME: &str = "tools/tests/Candidate.cs";
const ORIGINAL: &[u8] =
    b"BoundedProcessRunner.Run(\"tool\", [], \".\", BoundedProcessRunner.HangDetectionBudget);\n";

fn observe(
    setup: impl FnMut(&Path, &[&str], Duration, usize) -> Result<i32, FixtureError>,
    mut inventory: impl FnMut(usize, &Path) -> Result<Vec<String>, FixtureError>,
) -> (Check, usize) {
    let dir = tempfile::tempdir().unwrap();
    let mut reads = 0;
    let result = fixture(dir.path(), setup, |root| {
        reads += 1;
        inventory(reads, root).map_err(FixtureInventoryError::Standard)
    })
    .map_err(RawOutcome::legacy);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    (result, reads)
}

fn pass(_: &Path, _: &[&str], _: Duration, _: usize) -> Result<i32, FixtureError> {
    Ok(0)
}

fn current(n: usize) -> Vec<String> {
    if n == 5 { vec![] } else { vec![NAME.into()] }
}

#[test]
fn five_fresh_reads_straddle_the_actual_stage_rewrite_and_delete() {
    let calls = Cell::new(0);
    let result = observe(
        |root, args, timeout, limit| {
            assert_eq!(timeout, Duration::from_secs(300));
            assert_eq!(limit, 1_048_576);
            match calls.get() {
                0 => {
                    assert_eq!(args, ["init", "--quiet"]);
                    assert!(!root.join(NAME).exists());
                }
                4 => {
                    assert_eq!(args, ["add", "."]);
                    assert_eq!(fs::read(root.join(NAME)).unwrap(), ORIGINAL);
                }
                _ => panic!("unexpected setup"),
            }
            calls.set(calls.get() + 1);
            Ok(0)
        },
        |n, root| {
            let file = root.join(NAME);
            assert_eq!(calls.get(), if n < 4 { n } else { n + 1 });
            calls.set(calls.get() + 1);
            match n {
                1..=3 => assert_eq!(fs::read(file).unwrap(), ORIGINAL),
                4 => assert_eq!(fs::read(file).unwrap(), b"// canonical process routing\n"),
                5 => assert!(!file.exists()),
                _ => panic!("unexpected inventory"),
            }
            Ok(current(n))
        },
    );
    assert_eq!(result, (Ok(()), 5));
    assert_eq!(calls.get(), 7);
}

#[test]
fn setup_failure_or_timeout_stops_before_the_next_read_and_cleans() {
    for command in ["init", "add"] {
        for mode in 0..4 {
            let (result, reads) = observe(
                |_, args, _, _| {
                    if args[0] != command {
                        return Ok(0);
                    }
                    match mode {
                        0 => Ok(17),
                        1 => Err(FixtureError::Timeout(
                            "git timed out after 300 seconds".into(),
                        )),
                        2 => Err(FixtureError::Launch("no executable".into())),
                        _ => Err(FixtureError::Invalid(
                            "process output exceeded 1048576 bytes".into(),
                        )),
                    }
                },
                |n, _| Ok(current(n)),
            );
            assert_eq!(reads, if command == "init" { 0 } else { 3 });
            assert_eq!(result,Err(match mode {
                0=>assertion("Assert.Equal() Failure: Values differ\nExpected: 0\nActual:   17"),
                1=>Outcome::Skipped{message:"infrastructure-hang-guard expired for git: git timed out after 300 seconds".into()},
                2=>Outcome::LaunchFailed{message:"System.ComponentModel.Win32Exception : no executable".into()},
                _=>invalid("process output exceeded 1048576 bytes".into()),
            }));
            assert_eq!(observe(pass, |n, _| Ok(current(n))), (Ok(()), 5));
        }
    }
}

#[test]
fn inventory_failures_stop_at_the_first_fault_and_recover() {
    let detail = "git timed out after 120 seconds; completion observations [record-order-only; exception-type=System.Threading.Tasks.TaskCanceledException; exception-message=A task was canceled.; token=shared-linked]";
    for stop in 1..=5 {
        for (fault, expected) in [
            (
                FixtureError::Timeout(detail.into()),
                Outcome::InventoryTimeout {
                    message: format!(
                        "System.TimeoutException : {detail}\n---- System.Threading.Tasks.TaskCanceledException : A task was canceled."
                    ),
                },
            ),
            (
                FixtureError::Launch(detail.into()),
                Outcome::LaunchFailed {
                    message: format!("System.ComponentModel.Win32Exception : {detail}"),
                },
            ),
            (FixtureError::Invalid(detail.into()), invalid(detail.into())),
        ] {
            let mut fault = Some(fault);
            let actual = observe(pass, |n, _| {
                if n == stop {
                    Err(fault.take().unwrap())
                } else {
                    Ok(current(n))
                }
            });
            assert_eq!(actual, (Err(expected), stop));
            assert_eq!(observe(pass, |n, _| Ok(current(n))), (Ok(()), 5));
        }
    }
}

#[test]
fn timeout_keeps_the_supplied_cause_and_never_invents_one() {
    for detail in [
        "git timed out after 120 seconds",
        "git timed out after 120 seconds; completion observations [exception-site=exit-wait.result; exception-type=System.OperationCanceledException]",
        "git timed out after 120 seconds; exception-type=outside; exception-message=value; token=other",
    ] {
        assert_eq!(
            inventory_timeout(detail),
            format!("System.TimeoutException : {detail}")
        );
    }
    let detail = "git timed out after 120 seconds; completion observations [record-order-only; exception-type=System.OperationCanceledException; exception-message=Observed; detail; token=other-or-none]";
    assert_eq!(
        inventory_timeout(detail),
        format!(
            "System.TimeoutException : {detail}\n---- System.OperationCanceledException : Observed; detail"
        )
    );
    assert_eq!(
        git_error(
            FixtureInventoryError::Standard(FixtureError::Timeout(detail.into())),
            Step::Add
        )
        .legacy(),
        Outcome::Skipped {
            message: format!("infrastructure-hang-guard expired for git: {detail}")
        }
    );
}

#[test]
fn every_assertion_can_fail_at_its_original_position() {
    for (stop, mode, expected) in [
        (1, 0, "Assert.Equal() Failure: Collections differ"),
        (1, 1, "Assert.Equal() Failure: Collections differ"),
        (2, 0, "Assert.Single() Failure: The collection was empty"),
        (
            2,
            1,
            "Assert.Single() Failure: The collection contained 2 items",
        ),
        (2, 2, "Assert.Equal() Failure: Strings differ"),
        (3, 0, "Assert.Single() Failure: The collection was empty"),
        (
            3,
            1,
            "Assert.Single() Failure: The collection contained 2 items",
        ),
        (
            4,
            2,
            "Assert.Empty() Failure: Collection was not empty\nCollection: [\"tools/tests/Candidate.cs:1\"]",
        ),
        (5, 0, "Assert.Empty() Failure: Collection was not empty"),
    ] {
        let (result, reads) = observe(pass, |n, root| {
            if n != stop {
                return Ok(current(n));
            }
            let file = root.join(NAME);
            Ok(match (n, mode) {
                (1, 0) => vec!["tools/testsX/Candidate.cs".into()],
                (1, 1) => vec!["tools/tests/candidate.cs".into()],
                (2, 0) => vec![],
                (2, 1) => vec![NAME.into(), "other".into()],
                (2, 2) => {
                    fs::write(file, b"bad").unwrap();
                    current(n)
                }
                (3, 0) => {
                    fs::write(file, b"// clean\n").unwrap();
                    current(n)
                }
                (3, 1) => {
                    fs::write(file, [ORIGINAL, ORIGINAL].concat()).unwrap();
                    current(n)
                }
                (4, 2) => {
                    fs::write(file, ORIGINAL).unwrap();
                    current(n)
                }
                (5, 0) => vec![NAME.into()],
                _ => unreachable!(),
            })
        });
        assert_eq!(reads, stop);
        let Err(Outcome::Failed {
            kind: FailureKind::Assertion,
            message,
        }) = result
        else {
            panic!("{result:?}")
        };
        assert!(message.starts_with(expected), "{message}");
    }
}

#[test]
fn cleanup_retries_transient_io_only_with_the_original_bound() {
    for (kind, expected) in [
        (io::ErrorKind::PermissionDenied, 1),
        (io::ErrorKind::NotFound, 1),
        (io::ErrorKind::DirectoryNotEmpty, 40),
    ] {
        let mut attempts = 0;
        let mut waits = 0;
        let result = cleanup(
            || {
                attempts += 1;
                Err(kind.into())
            },
            |d| {
                assert_eq!(d, Duration::from_millis(25));
                waits += 1;
            },
        );
        assert_eq!(result.is_ok(), kind == io::ErrorKind::NotFound);
        assert_eq!(attempts, expected);
        assert_eq!(waits, expected - 1);
    }
    let mut attempts = 0;
    cleanup(
        || {
            attempts += 1;
            if attempts == 1 {
                Err(io::ErrorKind::DirectoryNotEmpty.into())
            } else {
                Ok(())
            }
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(attempts, 2);
}

#[test]
fn decoder_and_identical_valid_stderr_stop_at_each_inventory_and_recover() {
    let detail = "Unable to translate bytes [FF] at index 3 from specified code page to Unicode.";
    let dir = tempfile::tempdir().unwrap();
    for stop in 1..=5 {
        for decoder in [true, false] {
            let invoke = || {
                let mut reads = 0;
                let failure = fixture(dir.path(), pass, |_| {
                    reads += 1;
                    if reads != stop {
                        return Ok(current(reads));
                    }
                    Err(if decoder {
                        FixtureInventoryError::DecoderFallback(detail.into())
                    } else {
                        FixtureInventoryError::Standard(FixtureError::Invalid(detail.into()))
                    })
                })
                .unwrap_err();
                assert_eq!(reads, stop);
                assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
                failure
            };
            assert_eq!(invoke().legacy(), invalid(detail.into()));
            assert_eq!(
                invoke().typed(),
                if decoder {
                    TypedOutcome::DecoderFallback {
                        message: format!("System.Text.DecoderFallbackException : {detail}"),
                    }
                } else {
                    TypedOutcome::Standard(invalid(detail.into()))
                }
            );
            assert_eq!(observe(pass, |n, _| Ok(current(n))), (Ok(()), 5));
        }
    }
}

#[test]
fn nonzero_inventory_diagnostics_keep_their_type_even_when_text_mentions_timeout() {
    for text in [
        "git timed out after 120 seconds",
        "git ls-files --stage failed",
        "index broken",
    ] {
        let (actual, reads) = observe(pass, |_, _| Err(FixtureError::Invalid(text.into())));
        assert_eq!(reads, 1);
        assert_eq!(actual, Err(invalid(text.into())));
    }
}

#[test]
fn pins_names_and_literal_flags_are_exact() {
    use policy::Field;
    assert!(!policy::trusted("a", &[]));
    assert!(!policy::trusted("a", &["ab"]));
    assert!(!policy::trusted("ab", &["a"]));
    assert!(policy::trusted("b", &["a", "b", "c"]));
    assert!(!policy::policy_type("Other", "LeanCacheBudgetPolicy"));
    assert!(!policy::policy_type(
        "StrataLint.EngineeringScope",
        "LeanCacheProvisioner"
    ));
    assert!(policy::policy_type(
        "StrataLint.EngineeringScope",
        "LeanCacheBudgetPolicy"
    ));
    for (name, cutoff, floor) in [
        ("DefaultProvisionBudgetSeconds", true, false),
        ("MinimumConfigurableBudgetSeconds", false, true),
        ("DefaultProvisionBudgetSecondsX", false, false),
        ("MinProvisionBudgetSeconds", false, false),
    ] {
        assert_eq!(policy::matches_field(name, Field::Cutoff), cutoff);
        assert_eq!(policy::matches_field(name, Field::Floor), floor);
    }
    assert!(policy::int32_literal(true, true, 8));
    assert!(!policy::int32_literal(false, true, 8));
    assert!(!policy::int32_literal(true, false, 8));
    assert!(!policy::int32_literal(true, true, 9));
    assert!(!policy::int32_literal(true, true, 0x108));
}
