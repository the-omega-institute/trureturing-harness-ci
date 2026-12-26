//! Exercise production code with Rust peers at the Command boundary.
#![forbid(unsafe_code)]
#[path = "../src/entry.rs"]
mod entry;
#[path = "../../repository-configuration-project/src/filter.rs"]
mod filter;
#[path = "../src/policy.rs"]
mod policy;
#[path = "../src/report.rs"]
mod report;
#[path = "../src/runner.rs"]
mod runner;
#[path = "../src/cases.rs"]
mod source_cases;
use sha2::{Digest, Sha256};
use std::{
    env,
    io::{Read, Write},
    os::unix::process::CommandExt,
    sync::Arc,
};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use trx_writer::{Observation, Outcome, Run};
use wait_timeout::ChildExt;
const PROJECT: &str = "tools/tests/StrataLint.Runtime.Tests/StrataLint.Runtime.Tests.csproj";
const SINGLE: &str = "FullyQualifiedName~SuccessfulProcessOutputIsReturnedWithoutReplacement";
const FULL_HASH: &str = "63bd17df9dee04e2b9d70ce5096c2459adab6145f483ba3f5dab49634b811a03";
const SINGLE_HASH: &str = "c77664d71302fc06095b6c63efa1dd21dd6d4e15dfd6975b4aab34ed34c2257a";
fn call(dir: &Path, filter: &str, code: i32, total: usize, failures: usize) -> String {
    let results = dir.join("retained results");
    let mut cmd = Command::new(env::current_exe().unwrap());
    cmd.current_dir(dir)
        .env_clear()
        .env("EMPTY_HEAD", if failures > 0 { "1" } else { "0" })
        .env("TMPDIR", dir)
        .env("TEST_RESULTS_DIRECTORY", &results)
        .args(["project-test", PROJECT])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if !filter.is_empty() {
        cmd.args(["--filter", filter]);
    }
    let before = fs::read_dir(&results)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    let mut child = cmd.spawn().unwrap();
    if child
        .wait_timeout(Duration::from_secs(30))
        .unwrap()
        .is_none()
    {
        let _ = child.kill();
        child.wait().unwrap();
        panic!("test command stalled for {filter}");
    }
    let out = child.wait_with_output().unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(code), "{filter} {error}");
    let next = fs::read_dir(&results)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| !before.contains(p))
        .collect::<Vec<_>>();
    assert_eq!(next.len(), 1);
    let xml = fs::read_to_string(next[0].join("canonical.trx")).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let mut rows = Vec::new();
    let mut methods = std::collections::BTreeSet::new();
    for r in doc
        .descendants()
        .filter(|n| n.tag_name().name() == "UnitTestResult")
    {
        let d = doc
            .descendants()
            .find(|n| {
                n.tag_name().name() == "UnitTest" && n.attribute("id") == r.attribute("testId")
            })
            .unwrap();
        let m = d
            .children()
            .find(|n| n.tag_name().name() == "TestMethod")
            .unwrap();
        methods.insert((
            m.attribute("className").unwrap(),
            m.attribute("name").unwrap(),
        ));
        let file = Path::new(m.attribute("codeBase").unwrap())
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        assert!(file.eq_ignore_ascii_case(d.attribute("storage").unwrap()));
        rows.push([
            file,
            r.attribute("testName").unwrap(),
            r.attribute("outcome").unwrap(),
        ]);
    }
    assert_eq!(rows.len(), total);
    assert_eq!(rows.iter().filter(|r| r[2] == "Failed").count(), failures);
    assert_eq!(
        rows.iter().filter(|r| r[2] == "Passed").count(),
        total - failures
    );
    if code == 0 {
        assert!(error.is_empty());
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!(
                "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly=StrataLint.Runtime.Tests evidence=trx executed={}\n",
                methods.len()
            )
        );
        rows.sort();
        let digest: String = Sha256::digest(serde_json::to_vec(&rows).unwrap())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if filter.is_empty() {
            assert_eq!(digest, FULL_HASH);
        }
        if filter == SINGLE {
            assert_eq!(digest, SINGLE_HASH);
        }
    } else {
        assert!(out.stdout.is_empty());
        assert!(!error.is_empty());
    }
    error
}

fn check_cancellation() {
    use runner::{Evidence, Kind, Request};
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
    let mut req = Request::new("/bin/sh", &["-c", "while :; do :; done"]);
    req.budget = Duration::from_secs(3);
    let mut pid = None;
    let result = req.stream(
        &mut |cmd| {
            let child = cmd.spawn()?;
            pid = Some(Pid::from_child(&child));
            Ok(Some(child))
        },
        Ok(|_, _: &Evidence| {
            req.caller.cancel();
            Ok(())
        }),
    );
    assert_eq!(result.unwrap_err().kind, Kind::Cancelled);
    assert_eq!(
        waitid(
            WaitId::Pid(pid.unwrap()),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG
        )
        .unwrap_err(),
        rustix::io::Errno::CHILD
    );
}

// Exercise the same selection, report and CLI exit as the installed command.
// A zero deadline in this test-only case keeps the combination test bounded.
mod cases {
    use crate::{runner, source_cases};
    pub fn cases() -> Vec<source_cases::Case> {
        let mut rows = source_cases::cases();
        if std::env::var_os("GUARD_CASE").is_some() {
            rows.insert(
                0,
                source_cases::Case {
                    class: "StrataLint.Runtime.Tests.GuardFixture",
                    method: "TimedOut",
                    arguments: String::new(),
                    check: Box::new(|| {
                        let mut request =
                            runner::Request::new("/bin/sh", &["-c", "while :; do :; done"]);
                        request.budget = std::time::Duration::ZERO;
                        runner::classify(
                            request.buffered(&mut runner::launch).map(|_| ()),
                            request.command,
                        )
                    }),
                },
            );
        }
        rows
    }
}

fn closed_sink() -> Stdio {
    let (writer, reader) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    std::os::fd::OwnedFd::from(writer).into()
}

fn exit_combinations(dir: &Path) {
    const NORMAL: &str = "HangDetectionBudgetIsFiniteAndPositive";
    const GUARD: &str = "TimedOut";
    const FAILED: &str = "ForwardedStreams";
    for (filter, broken, code, counts) in [
        (format!("{NORMAL}|{GUARD}"), "", 2, [1, 0, 1]),
        (
            format!("{NORMAL}|{GUARD}|({FAILED}&DisplayName~stderr: True&DisplayName~bytes: 17)"),
            "",
            1,
            [1, 1, 1],
        ),
        (format!("{NORMAL}|{GUARD}|{FAILED}"), "", 1, [1, 4, 1]),
        (format!("{GUARD}|{FAILED}"), "err", 1, [0, 4, 1]),
        (GUARD.into(), "err", 2, [0, 0, 1]),
        (FAILED.into(), "err", 1, [0, 4, 0]),
        (NORMAL.into(), "read-only", 2, [1, 0, 0]),
        (NORMAL.into(), "out", 2, [1, 0, 0]),
        (NORMAL.into(), "both", 2, [1, 0, 0]),
        (NORMAL.into(), "", 0, [1, 0, 0]),
    ] {
        let results = tempfile::tempdir_in(dir).unwrap();
        let mut cmd = Command::new(env::current_exe().unwrap());
        cmd.current_dir(dir)
            .env_clear()
            .env("GUARD_CASE", "1")
            .env("EMPTY_HEAD", "1")
            .env("TMPDIR", dir)
            .env("TEST_RESULTS_DIRECTORY", results.path())
            .args(["project-test", PROJECT, "--filter", &filter])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if matches!(broken, "err" | "both") {
            cmd.stderr(closed_sink());
        }
        if broken == "read-only" {
            cmd.stdout(fs::File::open(env::current_exe().unwrap()).unwrap());
        }
        if matches!(broken, "out" | "both") {
            cmd.stdout(closed_sink());
        }
        let mut child = cmd.spawn().unwrap();
        if child
            .wait_timeout(Duration::from_secs(10))
            .unwrap()
            .is_none()
        {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("guard case stalled");
        }
        let out = child.wait_with_output().unwrap();
        let errors = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(code), "{filter} {broken}: {errors}");
        assert_eq!(out.stdout.is_empty(), code != 0);
        if !matches!(broken, "err" | "both") {
            assert_eq!(
                errors.contains("INFRASTRUCTURE_UNRESOLVED"),
                code == 2 && counts[2] > 0
            );
            assert_eq!(errors.matches("Failed StrataLint.").count(), counts[1]);
            assert_eq!(errors.is_empty(), code == 0);
        }
        let mut dirs = fs::read_dir(results.path()).unwrap();
        let report = dirs.next().unwrap().unwrap().path().join("canonical.trx");
        assert!(dirs.next().is_none());
        let text = fs::read_to_string(report).unwrap();
        let doc = roxmltree::Document::parse(&text).unwrap();
        let element = |name: &str| doc.descendants().find(|n| n.has_tag_name(name)).unwrap();
        let counters = element("Counters");
        let [passed, failed, skipped] = counts;
        for (key, count) in [
            ("total", passed + failed + skipped),
            ("executed", passed + failed),
            ("passed", passed),
            ("failed", failed),
            ("notExecuted", skipped),
        ] {
            assert_eq!(
                counters.attribute(key).unwrap().parse::<usize>().unwrap(),
                count
            );
        }
        for (outcome, count) in [
            ("Passed", passed),
            ("Failed", failed),
            ("NotExecuted", skipped),
        ] {
            assert_eq!(
                doc.descendants()
                    .filter(|n| n.has_tag_name("UnitTestResult")
                        && n.attribute("outcome") == Some(outcome))
                    .count(),
                count
            );
        }
        for row in doc.descendants().filter(|n| {
            n.has_tag_name("UnitTestResult") && n.attribute("outcome") == Some("Failed")
        }) {
            assert!(row.descendants().any(|n| n.has_tag_name("Message")
                && n.text().is_some_and(|s| s.contains("assertion failed:"))));
        }
        if failed > 0 {
            assert_eq!(
                element("ResultSummary").attribute("outcome"),
                Some("Failed")
            );
        }
        if skipped > 0 {
            assert!(text.contains("infrastructure-hang-guard expired for /bin/sh"));
        }
    }
}

fn suite() {
    check_cancellation();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    exit_combinations(dir);
    let kept = dir.join("retained results");
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("old.trx"), "untouched").unwrap();
    call(dir, "", 0, 35, 0);
    call(dir, SINGLE, 0, 1, 0);
    call(dir, "FullyQualifiedName~StartupExceptions", 0, 4, 0);
    call(
        dir,
        "DisplayName~outOfMemory: True&DisplayName~streaming: False",
        0,
        1,
        0,
    );
    call(dir, "NonTimeoutException|HangDetectionBudget", 0, 2, 0);
    let message = call(dir, "FullyQualifiedName~MissingCase", 2, 0, 0);
    assert_eq!(
        message.trim(),
        "TEST_EVIDENCE_FAILED dotnet test executed zero tests"
    );

    let bounds = "FullyQualifiedName~ForwardedStreams";
    assert!(call(dir, bounds, 1, 4, 4).contains("ForwardedStreams"));
    call(dir, bounds, 0, 4, 0);
    assert_eq!(fs::read(kept.join("old.trx")).unwrap(), b"untouched");
    for args in [
        vec!["project-test", "another.csproj"],
        vec!["project-test", PROJECT, "--filter", "   "],
        vec!["project-test", PROJECT, "--filter", "("],
        vec!["other", PROJECT],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_trureturing-admission"))
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
    let result = Command::new(env!("CARGO_BIN_EXE_trureturing-admission"))
        .current_dir(dir)
        .env("TEST_RESULTS_DIRECTORY", kept.join("old.trx"))
        .args(["project-test", PROJECT, "--filter", SINGLE])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    call(dir, SINGLE, 0, 1, 0);
}

fn mixed_guard_retains_executed_rows() {
    let directory = tempfile::tempdir().unwrap();
    let reason: Arc<str> = "infrastructure-hang-guard expired for sh: <&>".into();
    let mut run = Run::start(2).unwrap();
    let first = "088f93d5-1c63-47f0-8452-059d9e6d0ded";
    let second = "6f6720da-c294-4c5a-aade-c3e3c4b1b852";
    for (id, name, outcome) in [
        (first, "First", Outcome::Passed),
        (
            second,
            "Second",
            Outcome::Error {
                message: reason.to_string(),
            },
        ),
    ] {
        run.execute(|| Observation {
            assembly: "StrataLint.Runtime.Tests",
            class_name: "Example.Tests",
            method_name: name,
            display_name: format!("Example.Tests.{name}"),
            test_id: id,
            outcome,
            output: Default::default(),
        })
        .unwrap();
    }
    report::interrupted(run, directory.path(), &[(second, "Second", reason.clone())]).unwrap();
    let data = std::fs::read_to_string(directory.path().join("canonical.trx")).unwrap();
    let doc = roxmltree::Document::parse(&data).unwrap();
    let row = |id| {
        doc.descendants()
            .find(|n| n.has_tag_name("UnitTestResult") && n.attribute("testId") == Some(id))
            .unwrap()
    };
    assert_eq!(row(first).attribute("outcome"), Some("Passed"));
    assert_eq!(row(second).attribute("outcome"), Some("NotExecuted"));
    assert!(
        row(second)
            .descendants()
            .any(|n| n.has_tag_name("Message") && n.text().unwrap().contains(reason.as_ref()))
    );
    let counts = doc
        .descendants()
        .find(|n| n.has_tag_name("Counters"))
        .unwrap();
    for (key, value) in [
        ("total", "2"),
        ("executed", "1"),
        ("notExecuted", "1"),
        ("passed", "1"),
        ("error", "0"),
    ] {
        assert_eq!(counts.attribute(key), Some(value));
    }
}
fn child_command(file: &str) -> Command {
    match file {
        "/bin/sh" | "/usr/bin/true" | "/usr/bin/head" => {
            let mut cmd = Command::new(env::current_exe().unwrap());
            cmd.arg0(format!("peer:{file}"));
            cmd
        }
        "fixture" => Command::new(file),
        _ => panic!("unexpected command {file}"),
    }
}

fn zeros(stderr: bool, count: usize) {
    let bytes = vec![0; count];
    if stderr {
        let _ = std::io::stderr().write_all(&bytes);
    } else {
        let _ = std::io::stdout().write_all(&bytes);
    }
}

fn peer(name: &str) {
    let args: Vec<_> = env::args().skip(1).collect();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    if name == "/usr/bin/true" {
        assert!(args.is_empty());
        return;
    }
    if name == "/usr/bin/head" {
        let ["-c", count, "/dev/zero"] = args[..] else {
            panic!("unexpected head {args:?}")
        };
        zeros(false, count.parse().unwrap());
        return;
    }
    assert_eq!(name, "/bin/sh");
    let spin = "while :; do :; done";
    match args[..] {
        ["-c", script, "forwarded-probe" | "stderr-probe", count] => {
            assert!(matches!(
                script,
                r#"head -c "$1" /dev/zero"# | r#"head -c "$1" /dev/zero >&2"#
            ));
            if env::var("EMPTY_HEAD").unwrap() != "1" {
                zeros(script.ends_with(">&2"), count.parse().unwrap());
            }
        }
        [
            "-c",
            script @ ("head -c 1048576 /dev/zero" | "head -c 1048576 /dev/zero >&2"),
        ] => zeros(script.ends_with(">&2"), 1048576),
        ["-c", "printf out; printf err >&2; exit 7"] => {
            std::io::stdout().write_all(b"out").unwrap();
            eprint!("err");
            std::process::exit(7);
        }
        [
            "-c",
            r#"read -r a; printf '%s' "$a"; printf '%s' "$ONLY" >&2"#,
        ] => {
            assert_eq!(env::var("ONLY").unwrap(), "value");
            assert!(env::var_os("EMPTY_HEAD").is_none());
            let mut input = Vec::new();
            std::io::stdin().read_to_end(&mut input).unwrap();
            assert_eq!(input, b"input\n");
            print!("input");
            eprint!("value");
        }
        ["-c", script] if script == spin || script == "printf ready; while :; do :; done" => {
            if script != spin {
                std::io::stdout().write_all(b"ready").unwrap();
                std::io::stdout().flush().unwrap();
            }
            std::thread::sleep(Duration::from_secs(15));
        }
        [
            "-c",
            "trap 'printf settled; printf retained >&2; exit 0' TERM; printf ready; while :; do :; done",
        ] => {
            use std::sync::atomic::{AtomicBool, Ordering};
            let stop = Arc::new(AtomicBool::new(false));
            signal_hook::flag::register(signal_hook::consts::SIGTERM, stop.clone()).unwrap();
            print!("ready");
            std::io::stdout().flush().unwrap();
            let bound = std::time::Instant::now();
            while !stop.load(Ordering::Acquire) {
                assert!(bound.elapsed() < Duration::from_secs(15));
                std::thread::sleep(Duration::from_millis(1));
            }
            print!("settled");
            eprint!("retained");
        }
        _ => panic!("unexpected shell {args:?}"),
    }
}

fn main() -> std::process::ExitCode {
    let program = env::args().next().unwrap();
    if let Some(name) = program.strip_prefix("peer:") {
        peer(name);
    } else if env::args().len() > 1 {
        return entry::run();
    } else {
        assert!(policy::fits(15, 1, 16));
        assert!(!policy::fits(usize::MAX, 1, usize::MAX));
        assert_eq!(policy::interruption(true, true), policy::Stop::Caller);
        mixed_guard_retains_executed_rows();
        suite();
    }
    std::process::ExitCode::SUCCESS
}
