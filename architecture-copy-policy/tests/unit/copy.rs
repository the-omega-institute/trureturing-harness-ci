use super::*;

#[test]
fn original_cases_have_five_distinct_ids_and_two_methods() {
    let ids = [
        "ce7e004c-3577-3391-fd02-9058540e1e0d",
        "717d7b24-bcc7-b900-d76d-ee8d7d3e8804",
        "cc90a105-e75e-cc5b-a8e8-5dda325f0196",
        "eda52c3b-9ada-1874-ec86-c461dba0cc23",
        "96599045-b64d-8b99-eac4-fcbf020442f8",
    ];
    assert_eq!(CASES.map(Case::test_id), ids);
    assert_eq!(
        CASES
            .map(Case::method_name)
            .into_iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        2
    );
}

use std::io::{self, Seek, Write};
use std::os::unix::net::UnixDatagram;

const GREP: &[&str] = &[
    "grep",
    "--untracked",
    "-n",
    "-I",
    "-e",
    "cp -c",
    "-e",
    "\"-c\", \"-R\"",
    "--",
    ":(glob)**/*.lean",
    ":(glob).github/scripts/**",
    ":(glob)Blueprint/**/*.scribe.cs",
    ":(glob)Directory.Build.props",
    ":(glob)Directory.Packages.props",
    ":(glob)Makefile",
    ":(glob)docs/reports/**/*.c",
    ":(glob)docs/reports/**/*.cpp",
    ":(glob)docs/reports/**/*.h",
    ":(glob)docs/reports/**/*.mjs",
    ":(glob)docs/reports/**/*.py",
    ":(glob)tools/**",
];

fn output(exit: i32, data: &[u8]) -> Result<Output, Outcome> {
    Ok(Output {
        exit,
        stdout: data.to_vec(),
    })
}

fn assertion(row: Observation) -> String {
    match row.outcome {
        Outcome::Failed {
            kind: FailureKind::Assertion,
            message,
        } => message,
        other => panic!("expected an assertion, got {other:?}"),
    }
}

#[test]
fn checkout_reads_every_time_and_uses_only_exit_one() -> io::Result<()> {
    let checkout = tempfile::tempdir()?;
    for (exit, stdout) in [
        (1, b"not empty".as_slice()),
        (0, b"tools/example.txt:1:# cp -c source destination\n"),
        (0, b"tools/example.txt:1:\"-c\", \"-R\"\n"),
        (128, b""),
        (128, b" \t\r\n  "),
        (
            128,
            b"System.ComponentModel.Win32Exception : text from grep",
        ),
        (0, b"\n"),
        (2, b"invalid\xff\x80\n"),
        (1, b""),
    ] {
        let mut calls = 0;
        let row = Case::Checkout.execute_with(checkout.path(), |cwd, args| {
            calls += 1;
            assert_eq!(cwd, checkout.path());
            assert_eq!(args, GREP);
            output(exit, stdout)
        });
        assert_eq!(calls, 1);
        assert_eq!(row.assembly, "StrataLint.ArchitectureTests");
        assert_eq!(
            row.class_name,
            "StrataLint.ArchitectureTests.WorktreeCopyPolicyTests"
        );
        assert_eq!(
            row.display_name,
            "StrataLint.ArchitectureTests.WorktreeCopyPolicyTests.ExecutableSourcesUseTheCanonicalCopyImplementation"
        );
        if exit == 1 {
            assert_eq!(row.outcome, Outcome::Passed);
        } else {
            assert_eq!(
                row.outcome,
                Outcome::Failed {
                    kind: FailureKind::AssertTrueWithMessage,
                    message: String::from_utf8_lossy(stdout).into_owned(),
                }
            );
        }
    }
    assert!(checkout.path().read_dir()?.next().is_none());
    Ok(())
}

const INIT: &[&str] = &["init", "--quiet"];
const ADD: &[&str] = &["add", "."];
const BASE: &[&str] = &[
    "-c",
    "user.name=Fixture",
    "-c",
    "user.email=fixture@example.invalid",
    "commit",
    "--quiet",
    "--allow-empty",
    "-m",
    "base",
];
const SOURCE: &[&str] = &[
    "-c",
    "user.name=Fixture",
    "-c",
    "user.email=fixture@example.invalid",
    "commit",
    "--quiet",
    "-m",
    "source",
];
const VIOLATING: &[&str] = &[
    "-c",
    "user.name=Fixture",
    "-c",
    "user.email=fixture@example.invalid",
    "commit",
    "--quiet",
    "-m",
    "violation",
];

#[test]
fn each_transition_uses_the_original_bytes_and_an_isolated_repository() -> io::Result<()> {
    let checkout = tempfile::tempdir()?;
    let mut seen = std::collections::HashSet::new();
    for (case, name, steps) in [
        (Case::Untracked, "untracked", vec![INIT, BASE, GREP, GREP]),
        (Case::Staged, "staged", vec![INIT, BASE, GREP, ADD, GREP]),
        (
            Case::Unstaged,
            "unstaged",
            vec![INIT, BASE, ADD, SOURCE, GREP, GREP],
        ),
        (
            Case::Committed,
            "committed",
            vec![INIT, BASE, GREP, ADD, VIOLATING, GREP],
        ),
    ] {
        let mut index = 0;
        let mut fixture = None;
        let mut clean = true;
        let row = case.execute_with(checkout.path(), |root, args| {
            assert_eq!(fixture.get_or_insert_with(|| root.to_owned()), root);
            assert!(!root.starts_with(checkout.path()));
            assert_eq!(steps[index], args);
            index += 1;
            let path = root.join("tools/candidate.py");
            if index <= 2 {
                assert!(!path.exists());
            } else {
                let expected = if clean {
                    "# canonical copy implementation\n"
                } else {
                    "# cp -c source destination\n"
                };
                assert_eq!(fs::read(path)?, expected.as_bytes());
            }
            if args == GREP {
                if clean {
                    clean = false;
                    return output(1, b"");
                }
                return output(0, b"\xfftools/candidate.py:1:# cp -c source destination\n");
            }
            output(0, b"")
        });
        assert_eq!(row.outcome, Outcome::Passed);
        assert_eq!(
            row.display_name,
            format!(
                "StrataLint.ArchitectureTests.WorktreeCopyPolicyTests.CandidateSourceViolationsAreRejected(state: \"{name}\")"
            )
        );
        assert_eq!(row.test_id, case.test_id());
        assert_eq!(index, steps.len());
        let fixture = fixture.unwrap();
        assert!(!fixture.exists());
        assert!(seen.insert(fixture));
    }
    assert!(checkout.path().read_dir()?.next().is_none());
    Ok(())
}

#[test]
fn every_failed_transition_stops_before_later_assertions_and_cleans_up() -> io::Result<()> {
    let checkout = tempfile::tempdir()?;
    for (case, clean) in [(Case::Committed, 3), (Case::Unstaged, 5)] {
        for fail_at in 1..=6 {
            let mut index = 0;
            let mut fixture = None;
            let row = case.execute_with(checkout.path(), |root, _| {
                fixture = Some(root.to_owned());
                index += 1;
                if index == fail_at {
                    output(128, b"no witness")
                } else {
                    output(i32::from(index == clean), b"")
                }
            });
            assert_eq!(index, fail_at);
            assert!(!fixture.unwrap().exists());
            assert_eq!(
                assertion(row),
                format!(
                    "Assert.Equal() Failure: Values differ\nExpected: {}\nActual:   128",
                    i32::from(fail_at == clean)
                )
            );
        }
    }
    Ok(())
}

#[test]
fn a_zero_exit_requires_the_literal_stdout_witness() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    for (bytes, pass) in [
        (b"tools/candidate.py:10:".as_slice(), false),
        (b"tools/candidate.py:1", false),
        (b"TOOLS/candidate.py:1:", false),
        (b"", false),
        (b"\npre tools/candidate.py:1:\n", true),
    ] {
        let mut call = 0;
        let row = Case::Untracked.execute_with(tmp.path(), |_, _| {
            call += 1;
            output(i32::from(call == 3), bytes)
        });
        if pass {
            assert_eq!(row.outcome, Outcome::Passed);
        } else {
            assert!(assertion(row).contains("Not found: \"tools/candidate.py:1:\""));
        }
    }
    Ok(())
}

#[test]
fn launch_and_fixture_faults_are_local_and_a_later_case_still_runs() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let inputs = Inputs {
        checkout: tmp.path(),
        git: &tmp.path().join("missing"),
    };
    let rows = evaluate(inputs);
    let mut observed = std::collections::HashSet::new();
    for row in rows {
        let Outcome::LaunchFailed { message } = row.outcome else {
            panic!("expected a native launch failure for {row:?}");
        };
        assert!(message.starts_with(&format!(
            "System.ComponentModel.Win32Exception : An error occurred trying to start process '{}' with working directory '",
            inputs.git.display()
        )));
        assert!(message.ends_with("'. No such file or directory"));
        assert!(observed.insert(row.test_id));
    }
    assert_eq!(observed, CASES.map(Case::test_id).into_iter().collect());
    let row = Case::Checkout.execute(Inputs {
        git: Path::new("relative"),
        ..inputs
    });
    assert!(matches!(row.outcome, Outcome::Error { .. }));
    let mut dir = None;
    let row = Case::Committed.execute_with(tmp.path(), |root, args| {
        dir = Some(root.to_owned());
        if args == BASE {
            fs::write(root.join("tools"), "not a directory")?;
        }
        output(0, b"")
    });
    assert!(matches!(row.outcome, Outcome::Error { .. }));
    assert!(!dir.unwrap().exists());
    let row = Case::Checkout.execute_with(Path::new("."), |_, _| panic!("unresolved checkout"));
    assert!(matches!(row.outcome, Outcome::Error { .. }));
    let row = Case::Checkout.execute_with(tmp.path(), |_, _| output(1, b""));
    assert_eq!(row.outcome, Outcome::Passed);
    Ok(())
}

#[test]
fn denied_launch_has_a_complete_message_and_late_failure_stops_the_fixture() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let git = tmp.path().join("git");
    fs::write(&git, b"")?;
    let row = Case::Checkout.execute(Inputs {
        checkout: tmp.path(),
        git: &git,
    });
    let expected = Outcome::LaunchFailed {
        message: format!(
            "System.ComponentModel.Win32Exception : An error occurred trying to start process '{}' with working directory '{}'. Permission denied",
            git.display(),
            tmp.path().display()
        ),
    };
    assert_eq!(row.outcome, expected);
    let mut calls = 0;
    let mut fixture = None;
    let row = Case::Staged.execute_with(tmp.path(), |root, args| {
        calls += 1;
        if args == ADD {
            fixture = Some(root.to_owned());
            Err(expected.clone())
        } else {
            output(i32::from(args == GREP), b"")
        }
    });
    assert_eq!(calls, 4);
    assert_eq!(row.outcome, expected);
    assert!(!fixture.unwrap().exists());
    assert!(matches!(
        policy::launch_failure(false, "invalid command".into()),
        Outcome::Error { .. }
    ));
    Ok(())
}

#[test]
fn timeout_is_a_skip_and_overflow_is_an_invalid_operation() -> io::Result<()> {
    let checkout = tempfile::tempdir()?;
    for outcome in [
        Outcome::Skipped {
            message: "infrastructure-hang-guard expired for git: git timed out after 300 seconds"
                .into(),
        },
        Outcome::Failed {
            kind: FailureKind::InvalidOperation,
            message: "process output exceeded 1048576 bytes".into(),
        },
    ] {
        let mut fixture = None;
        let row = Case::Staged.execute_with(checkout.path(), |root, args| {
            fixture = Some(root.to_owned());
            if args == GREP {
                Err(outcome.clone())
            } else {
                output(0, b"")
            }
        });
        assert_eq!(row.outcome, outcome);
        assert!(!fixture.unwrap().exists());
    }
    assert_eq!(TIMEOUT, Duration::from_secs(300));
    assert!(!policy::fits(usize::MAX, 1));
    Ok(())
}

#[test]
fn cleanup_retries_only_the_transient_io_failures() {
    for (failures, expected, pauses) in [(0, 1, 0), (2, 3, 2), (39, 40, 39), (40, 40, 39)] {
        let (mut calls, mut waits) = (0, 0);
        let result = cleanup(
            || {
                calls += 1;
                if calls <= failures {
                    Err(io::ErrorKind::DirectoryNotEmpty.into())
                } else {
                    Ok(())
                }
            },
            |delay| {
                assert_eq!(delay, Duration::from_millis(25));
                waits += 1;
            },
        );
        assert_eq!(result.is_ok(), failures < 40);
        assert_eq!((calls, waits), (expected, pauses));
    }
    assert!(cleanup(|| Err(io::ErrorKind::NotFound.into()), |_| panic!()).is_ok());
    assert!(cleanup(|| Err(io::ErrorKind::PermissionDenied.into()), |_| panic!()).is_err());
}

// Re-enter only this Rust test as the command double. The skipped name is
// an inert libtest argument and identifies the requested stream behavior.
fn child_mode(mode: &str) -> io::Result<()> {
    fs::write("child.pid", std::process::id().to_string())?;
    match mode {
        "closed" | "cancel-closed" => {
            let file = fs::File::create("sink")?;
            rustix::stdio::dup2_stdout(&file)?;
            rustix::stdio::dup2_stderr(&file)?;
        }
        "silent" | "cancel-silent" => {}
        "stdout" => io::stdout().write_all(&vec![b'a'; 1_048_577])?,
        "stderr" => io::stderr().write_all(&vec![b'b'; 1_048_577])?,
        "both" => {
            io::stderr().write_all(&vec![b'b'; 1_048_576])?;
            io::stdout().write_all(&vec![b'a'; 1_047_000])?;
            io::stdout().flush()?;
            std::process::exit(17);
        }
        _ => panic!("unknown mock mode"),
    }
    if mode.starts_with("cancel-") {
        UnixDatagram::unbound()?.send_to(&std::process::id().to_ne_bytes(), "ready")?;
    }
    // A full writer or a silent child must be reaped before this expires.
    std::thread::park_timeout(Duration::from_secs(30));
    Ok(())
}

fn mock_command(
    exe: &Path,
    root: &Path,
    mode: &str,
    budget: Duration,
    flag: Option<&AtomicUsize>,
) -> Result<Output, Outcome> {
    git::run(
        exe,
        root,
        &[
            "--exact",
            "tests::bounded_git_transport",
            "--nocapture",
            &format!("--skip=copy_mock_{mode}"),
        ],
        true,
        budget,
        flag,
    )
}

#[test]
fn bounded_git_transport() -> io::Result<()> {
    if let Some(mode) =
        std::env::args().find_map(|s| s.strip_prefix("--skip=copy_mock_").map(str::to_owned))
    {
        if mode == "driver" {
            return interrupt_mock();
        }
        return child_mode(&mode);
    }
    check_transport(None)
}

#[test]
fn supervised_git_preserves_deadline_and_stream_limits() -> io::Result<()> {
    check_transport(Some(&AtomicUsize::new(0)))
}

fn check_transport(cancelled: Option<&AtomicUsize>) -> io::Result<()> {
    use rustix::process::{Pid, WaitOptions, waitpid};
    let tmp = tempfile::tempdir()?;
    let exe = std::env::current_exe()?;
    for mode in ["both", "stdout", "stderr", "silent", "closed", "both"] {
        let budget = match mode {
            "closed" | "silent" => Duration::from_secs(1),
            _ => Duration::from_secs(10),
        };
        let result = mock_command(&exe, tmp.path(), mode, budget, cancelled);
        let file = tmp.path().join("child.pid");
        let pid = Pid::from_raw(fs::read_to_string(&file)?.parse().unwrap()).unwrap();
        assert!(matches!(
            waitpid(Some(pid), WaitOptions::NOHANG),
            Err(rustix::io::Errno::CHILD)
        ));
        fs::remove_file(file)?;
        match mode {
            "both" => {
                let actual = result.unwrap();
                assert_eq!(actual.exit, 17);
                assert!(actual.stdout.ends_with(&vec![b'a'; 1_047_000]));
            }
            "stdout" | "stderr" => assert_eq!(
                result.unwrap_err(),
                Outcome::Failed {
                    kind: FailureKind::InvalidOperation,
                    message: "process output exceeded 1048576 bytes".into()
                }
            ),
            _ => assert!(
                matches!(result, Err(Outcome::Skipped { .. })),
                "{mode}: {result:?}"
            ),
        }
    }
    Ok(())
}

#[test]
fn cancellation_before_launch_and_after_a_verdict() -> io::Result<()> {
    let checkout = tempfile::tempdir()?;
    let inputs = Inputs {
        git: &checkout.path().join("missing"),
        checkout: checkout.path(),
    };
    for case in CASES {
        let flag = AtomicUsize::new(2);
        let row = case.execute_cancellable(inputs, &flag);
        assert_eq!(row.outcome, policy::interrupted());
        assert_eq!(row.test_id, case.test_id());
        assert_eq!(flag.load(Ordering::SeqCst), 2);
        flag.store(0, Ordering::SeqCst);
        let retry = case.execute_cancellable(inputs, &flag);
        assert!(matches!(retry.outcome, Outcome::LaunchFailed { .. }));
        assert_eq!(policy::finish(retry.outcome.clone(), 15), retry.outcome);
    }
    assert_eq!(policy::finish(Outcome::Passed, 15), policy::interrupted());
    assert_eq!(policy::finish(Outcome::Passed, 0), Outcome::Passed);
    Ok(())
}

#[test]
fn cancellation_wakes_pipe_and_exit_waits_and_reaps_git() -> io::Result<()> {
    // Give the driver its own cwd so the socket name stays short even
    // when TMPDIR is longer than a Unix socket address.
    let tmp = tempfile::tempdir()?;
    let result = mock_command(
        &std::env::current_exe()?,
        tmp.path(),
        "driver",
        Duration::from_secs(20),
        None,
    )
    .unwrap();
    assert_eq!(
        result.exit,
        0,
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    Ok(())
}

fn interrupt_mock() -> io::Result<()> {
    use rustix::process::{Pid, WaitOptions, waitpid};
    let ready = UnixDatagram::bind("ready")?;
    let budget = Duration::from_secs(5);
    ready.set_read_timeout(Some(budget))?;
    let exe = std::env::current_exe()?;
    let flag = AtomicUsize::new(0);
    let run = |mode: &str| mock_command(&exe, Path::new("."), mode, budget, Some(&flag));
    for (mode, signal) in [("cancel-silent", 15), ("cancel-closed", 2)] {
        let pid = std::thread::scope(|scope| -> io::Result<_> {
            let child = scope.spawn(|| run(mode));
            let mut buf = [0; 4];
            loop {
                match ready.recv(&mut buf) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    n => {
                        assert_eq!(n?, buf.len());
                        break;
                    }
                }
            }
            // Give the reader time to reach the blocking wait after the child
            // has either kept both pipes open or redirected both streams.
            std::thread::sleep(Duration::from_millis(50));
            let started = std::time::Instant::now();
            flag.store(signal, Ordering::SeqCst);
            assert_eq!(child.join().unwrap().unwrap_err(), policy::interrupted());
            assert!(started.elapsed() < Duration::from_secs(2));
            Ok(Pid::from_raw(i32::from_ne_bytes(buf)).unwrap())
        })?;
        assert!(matches!(
            waitpid(Some(pid), WaitOptions::NOHANG),
            Err(rustix::io::Errno::CHILD)
        ));
        assert_eq!(flag.swap(0, Ordering::SeqCst), signal);
        assert_eq!(run("both").unwrap().exit, 17);
    }
    Ok(())
}

#[test]
fn stream_limits_are_independent_and_inclusive() -> io::Result<()> {
    const BOUND: usize = 1_048_576;
    for (stdout, stderr) in [
        (BOUND, BOUND),
        (0, BOUND),
        (BOUND, 0),
        (BOUND + 1, 0),
        (0, BOUND + 1),
    ] {
        let mut out = tempfile::tempfile()?;
        let mut err = tempfile::tempfile()?;
        out.write_all(&vec![0x80; stdout])?;
        err.write_all(&vec![b'x'; stderr])?;
        out.rewind()?;
        err.rewind()?;
        let content = git::collect(
            &mut out,
            &mut err,
            std::time::Instant::now() + TIMEOUT,
            TIMEOUT,
            None,
            None,
        );
        if stdout > BOUND || stderr > BOUND {
            assert_eq!(
                content.unwrap_err(),
                Outcome::Failed {
                    kind: FailureKind::InvalidOperation,
                    message: "process output exceeded 1048576 bytes".into(),
                }
            );
        } else {
            assert_eq!(content.unwrap(), vec![0x80; stdout]);
        }
    }
    Ok(())
}

// Keep this process's environment intact while probing inheritance in both
// directions. The child Rust test executable stands in for Git.
#[test]
fn git_environment_keeps_configuration_and_isolates_only_fixture_storage() -> io::Result<()> {
    const TEST: &str =
        "tests::git_environment_keeps_configuration_and_isolates_only_fixture_storage";
    const CONFIG: &[(&str, &str)] = &[
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_SYSTEM", "custom-system"),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "core.excludesFile"),
        ("GIT_CONFIG_VALUE_0", "rules with spaces"),
    ];
    const PARENT: &[&str] = &[
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_SHALLOW_FILE",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
        "GIT_QUARANTINE_PATH",
    ];
    let exe = std::env::current_exe()?;
    let marker =
        std::env::args().find_map(|s| s.strip_prefix("--skip=copy_env_").map(str::to_owned));
    if let Some(mode) = marker {
        if mode == "driver" {
            for fixture in [true, false] {
                let child = if fixture { "fixture" } else { "checkout" };
                let out = git::run(
                    &exe,
                    Path::new("."),
                    &[
                        "--exact",
                        TEST,
                        "--nocapture",
                        &format!("--skip=copy_env_{child}"),
                    ],
                    fixture,
                    Duration::from_secs(10),
                    None,
                )
                .unwrap();
                assert_eq!(
                    out.exit,
                    0,
                    "{child}: {}",
                    String::from_utf8_lossy(&out.stdout)
                );
                assert!(String::from_utf8_lossy(&out.stdout).contains("checked inheritance"));
            }
        } else {
            assert_eq!(
                std::env::var_os("GIT_CONFIG_GLOBAL"),
                std::env::var_os("EXPECTED_GLOBAL")
            );
            for &(key, value) in CONFIG {
                assert_eq!(std::env::var(key).as_deref(), Ok(value), "{key}");
            }
            for &key in PARENT {
                assert_eq!(
                    std::env::var_os(key),
                    (mode == "checkout").then(|| "parent".into()),
                    "{key}"
                );
            }
            println!("checked inheritance");
        }
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    for global in ["/dev/null", "explicit config"] {
        let mut child = std::process::Command::new(&exe);
        child
            .current_dir(dir.path())
            .args(["--exact", TEST, "--nocapture", "--skip=copy_env_driver"])
            .env("GIT_CONFIG_GLOBAL", global)
            .env("EXPECTED_GLOBAL", global);
        for &(key, value) in CONFIG {
            child.env(key, value);
        }
        for &key in PARENT {
            child.env(key, "parent");
        }
        let result = child.output()?;
        assert!(
            result.status.success(),
            "{} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    Ok(())
}
