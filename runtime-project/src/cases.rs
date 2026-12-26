//! The installed Runtime test methods. Each selected row performs its own observation.
use crate::{policy, runner::*};
use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub struct Case {
    pub class: &'static str,
    pub method: &'static str,
    pub arguments: String,
    pub check: Box<dyn Fn() -> Result<()>>,
}
const RUNNER: &str = "StrataLint.Runtime.Tests.BoundedProcessRunnerTests";
const CLASSIFIER: &str = "StrataLint.Runtime.Tests.TestProcessRunnerClassificationTests";
const BUDGET_CLASS: &str = "StrataLint.Runtime.Tests.BoundedProcessRunnerBudgetTests";
const SPIN: &str = "while :; do :; done";

macro_rules! ensure {
    ($ok:expr) => {
        if !($ok) {
            return Err(Fault::new(
                Kind::Assertion,
                concat!("assertion failed: ", stringify!($ok)),
            ));
        }
    };
}
fn expected<T>(result: Result<T>, kind: Kind) -> Result<Fault> {
    match result {
        Err(e) if e.kind == kind => Ok(e),
        Err(e) => Err(e),
        Ok(_) => Err(Fault::new(
            Kind::Assertion,
            format!("expected {kind:?}, operation succeeded"),
        )),
    }
}

pub fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    macro_rules! row {
        ($class:expr,$name:literal,$args:expr,$check:expr) => {
            cases.push(Case {
                class: $class,
                method: $name,
                arguments: $args,
                check: Box::new($check),
            })
        };
        ($name:literal,$check:expr) => {
            row!(RUNNER, $name, String::new(), $check)
        };
    }
    row!(
        BUDGET_CLASS,
        "HangDetectionBudgetIsFiniteAndPositive",
        String::new(),
        || {
            ensure!(!BUDGET.is_zero() && BUDGET != Duration::MAX);
            Ok(())
        }
    );
    row!(
        CLASSIFIER,
        "SuccessfulProcessOutputIsReturnedWithoutReplacement",
        String::new(),
        || {
            let original = Arc::new(Output {
                code: 17,
                stdout: vec![1u8, 2, 3],
                stderr: vec![4, 5],
            });
            let actual = classify(Ok(original.clone()), "synthetic-command")?;
            ensure!(Arc::ptr_eq(&original, &actual));
            Ok(())
        }
    );
    row!(
        CLASSIFIER,
        "NonTimeoutExceptionPropagatesWithoutReplacement",
        String::new(),
        || {
            let original = Fault::new(Kind::Reader, "synthetic failure");
            let actual = expected(
                classify::<()>(Err(original.clone()), "synthetic-command"),
                Kind::Reader,
            )?;
            ensure!(original.same(&actual));
            Ok(())
        }
    );
    row!(
        CLASSIFIER,
        "HangGuardExpirationIsClassifiedAsSkip",
        String::new(),
        || {
            let guard = expected(
                classify::<()>(
                    Err(Fault::new(Kind::Timeout, "synthetic timeout")),
                    "synthetic-command",
                ),
                Kind::Skip,
            )?;
            ensure!(
                guard.message.as_ref()
                    == "infrastructure-hang-guard expired for synthetic-command: synthetic timeout"
            );
            Ok(())
        }
    );
    row!(
        "InterruptionHookDrainsSettlementAndPreservesTheDeadlineFailure",
        settlement
    );
    row!(
        "StartupSeamPreservesArgumentsWorkingDirectoryAndExplicitEnvironment",
        startup
    );
    row!(
        "CallerCancellationBeforeStartNeverInvokesStartupSeam",
        before_start
    );
    row!(
        "ExpiredBudgetRemainsTimeoutWhileCallerCancellationRemainsCancellation",
        deadline
    );
    row!(
        "CompletionEvidenceKeepsOrderingUnknownsAndExceptionsWithoutInferringExit",
        completion
    );
    row!(
        "CallerCancellationWithoutInterruptionHookDrainsThroughEof",
        drain_eof
    );
    row!(
        "DrainWithoutInterruptionHookStillCancelsAnUnfinishedReader",
        drain_timeout
    );
    row!(
        "StreamingOutputDoesNotApplyStderrLimitToStdout",
        stream_count
    );
    row!("StreamingOutputPreservesChildExitAndStderr", stream_exit);
    row!(
        "StreamingParserFailureIsNotMaskedByBlockedProducer",
        blocked_reader
    );
    row!(
        "ChildExitIsNotMaskedByClosedStandardInputPipe",
        closed_input
    );
    for (flag, label) in [(false, "False"), (true, "True")] {
        row!(
            RUNNER,
            "BothEntryPointsTagFalseStartupResults",
            format!("(streaming: {label})"),
            move || start_failure(flag, None)
        );
        row!(
            RUNNER,
            "ArgumentPreparationFailuresAreOutsideStartupTagging",
            format!("(streaming: {label})"),
            move || arguments(flag)
        );
        row!(
            RUNNER,
            "ReaderFailuresAfterStartupRetainIdentityWithoutStartupTagging",
            format!("(synchronous: {label})"),
            move || reader_fault(flag)
        );
        row!(
            RUNNER,
            "OutputLimitFailureIsNotMaskedByBlockedProducer",
            format!("(stderr: {label})"),
            move || blocked_writer(flag)
        );
        for (memory, value) in [(false, "False"), (true, "True")] {
            row!(
                RUNNER,
                "StartupExceptionsRetainIdentityAndOutOfMemoryExclusion",
                format!("(streaming: {label}, outOfMemory: {value})"),
                move || start_failure(flag, Some(memory))
            );
        }
        for bytes in [16, 17] {
            let args = format!("(stderr: {label}, bytes: {bytes})");
            row!(
                RUNNER,
                "ForwardedStreamsRetainExactBytesAndExistingOutputBounds",
                args.clone(),
                move || bounds(flag, bytes, true)
            );
            row!(
                RUNNER,
                "BufferedStdoutAndStreamingStderrKeepTheirBounds",
                args,
                move || bounds(flag, bytes, false)
            );
        }
    }
    cases
}

fn settlement() -> Result<()> {
    let interrupted = AtomicBool::new(false);
    let mut r = Request::new(
        "/bin/sh",
        &[
            "-c",
            "trap 'printf settled; printf retained >&2; exit 0' TERM; printf ready; while :; do :; done",
        ],
    );
    r.limit = 4096;
    r.budget = Duration::from_secs(1);
    r.interrupt = Some(&interrupted);
    let (out, err) = (Sink::default(), Sink::default());
    r.out = Some(out.clone());
    r.err = Some(err.clone());
    let fault = expected(r.buffered(&mut launch), Kind::Timeout)?;
    ensure!(interrupted.load(Ordering::Acquire) && fault.cause == Some(Kind::Cancelled));
    for item in [
        "timed out after 1 seconds",
        "snapshot=non-atomic-before-cleanup",
        "stdout.eof=unknown",
        "stderr.eof=unknown",
        "has-exited.before-cleanup=false(cancel-before=true)",
    ] {
        ensure!(fault.message.contains(item));
    }
    ensure!(
        out.lock().unwrap().as_slice() == b"readysettled"
            && err.lock().unwrap().as_slice() == b"retained"
    );
    Ok(())
}

fn startup() -> Result<()> {
    let mut r = Request::new("fixture", &["argument with spaces", "$literal"]);
    r.input = &[1];
    r.env = Some(("ONLY", "value"));
    r.budget = Duration::ZERO;
    let mut observed = false;
    let fault = expected(
        r.buffered(&mut |cmd| {
            observed = cmd.get_program() == "fixture"
                && cmd.get_args().eq(["argument with spaces", "$literal"])
                && cmd.get_current_dir() == Some(std::env::temp_dir().as_path())
                && cmd
                    .get_envs()
                    .eq([("ONLY".as_ref(), Some("value".as_ref()))]);
            Ok(None)
        }),
        Kind::Startup,
    )?;
    ensure!(observed && fault.message.as_ref() == "could not start fixture");
    // Rust does not expose Command's configured pipe flags. Exercise all
    // three against the real peer using the same setup and environment.
    let mut probe = Request::new(
        "/bin/sh",
        &[
            "-c",
            r#"read -r a; printf '%s' "$a"; printf '%s' "$ONLY" >&2"#,
        ],
    );
    probe.input = b"input\n";
    probe.env = r.env;
    let o = probe.buffered(&mut launch)?;
    ensure!(o.code == 0 && o.stdout == b"input" && o.stderr == b"value");
    Ok(())
}
fn before_start() -> Result<()> {
    let mut r = Request::new("fixture", &[]);
    r.budget = Duration::ZERO;
    r.caller.cancel();
    let mut started = false;
    expected(
        r.buffered(&mut |_| {
            started = true;
            Ok(None)
        }),
        Kind::Cancelled,
    )?;
    ensure!(!started);
    Ok(())
}
fn deadline() -> Result<()> {
    let mut r = Request::new("/bin/sh", &["-c", SPIN]);
    r.budget = Duration::ZERO;
    let timeout = expected(r.buffered(&mut launch), Kind::Timeout)?;
    ensure!(timeout.cause == Some(Kind::Cancelled));
    for item in [
        "record-order-only; unknown=not-observed",
        "stdin=not-redirected#",
        "task-status-sampled-before-cleanup:",
        "exception-site=",
        "exit-wait.complete=",
    ] {
        ensure!(timeout.message.contains(item));
    }
    let guard = expected(classify::<()>(Err(timeout.clone()), r.command), Kind::Skip)?;
    ensure!(
        guard.message.as_ref()
            == format!(
                "infrastructure-hang-guard expired for /bin/sh: {}",
                timeout.message
            )
    );
    r.budget = Duration::from_secs(10);
    expected(
        r.stream(
            &mut launch,
            Ok(|_, _: &Evidence| {
                r.caller.cancel();
                Err::<(), _>(Fault::new(Kind::Cancelled, "caller cancellation"))
            }),
        ),
        Kind::Cancelled,
    )?;
    Ok(())
}
fn completion() -> Result<()> {
    let e = Evidence::default();
    e.record("stdin.write", "completed(bytes=26)");
    e.record("stdout.bytes", 26);
    e.observe("stdout.complete", Ok(()))?;
    e.cancelled.cancel();
    e.record("stdout.bytes", 27);
    let original = Fault::new(Kind::Io, "original reader failure");
    let failure = expected(
        e.observe::<()>("stderr.complete", Err(original.clone())),
        Kind::Io,
    )?;
    ensure!(failure.same(&original));
    let snapshot = e.snapshot(None, "original cancellation");
    e.record("stdout.eof", "observed");
    for item in [
        "stdin.write=completed(bytes=26)#1(cancel-requested=false)",
        "stdout.complete=completed#3(cancel-requested=false)",
        "stdout.bytes=27#4(cancel-requested=true)",
        "stdout.bytes.before-cancel=26#2(cancel-requested=false)",
        "stdout.eof=unknown",
        "stderr.complete=threw(Io)",
        "stdin.close=unknown",
        "has-exited.before-cleanup=unknown",
        "exception-message=original cancellation; token=shared-linked",
        "exit-wait=not-created",
    ] {
        ensure!(snapshot.contains(item));
    }
    Ok(())
}

fn read_all(mut stream: Stdout, _: &Evidence) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    stream.read_to_end(&mut data)?;
    Ok(data)
}
fn entry(r: &Request<'_>, streaming: bool, start: Start<'_>) -> Result<Output<Vec<u8>>> {
    if streaming {
        r.stream(start, Ok(read_all))
    } else {
        r.buffered(start)
    }
}
fn start_failure(streaming: bool, memory: Option<bool>) -> Result<()> {
    let mut r = Request::new("fixture", &[]);
    r.budget = Duration::ZERO;
    if let Some(memory) = memory {
        let original = if memory {
            Fault::new(Kind::Memory, "startup memory failure")
        } else {
            Fault::new(Kind::Startup, "startup failure")
        };
        let failure = expected(
            entry(&r, streaming, &mut |_| Err(original.clone())),
            original.kind,
        )?;
        ensure!(failure.same(&original) && failure.startup() != memory && failure.cause.is_none());
    } else {
        let failure = expected(entry(&r, streaming, &mut |_| Ok(None)), Kind::Startup)?;
        ensure!(failure.message.as_ref() == "could not start fixture" && failure.startup());
    }
    Ok(())
}
fn arguments(streaming: bool) -> Result<()> {
    let mut r = Request::new("fixture", &["first"]);
    let original = Fault::new(Kind::Io, "argument enumeration failed");
    r.args.push(Err(original.clone()));
    r.budget = Duration::ZERO;
    let mut started = false;
    let fault = expected(
        entry(&r, streaming, &mut |_| {
            started = true;
            Ok(None)
        }),
        Kind::Io,
    )?;
    ensure!(!started && !fault.startup() && fault.same(&original));
    Ok(())
}
fn reader_fault(synchronous: bool) -> Result<()> {
    let r = Request::new("/bin/sh", &["-c", SPIN]);
    let original = Fault::new(Kind::Reader, "reader failure after startup");
    let reader = if synchronous {
        Err(original.clone())
    } else {
        Ok(|_, _: &Evidence| Err::<(), _>(original.clone()))
    };
    let fault = expected(r.stream(&mut launch, reader), Kind::Reader)?;
    ensure!(fault.same(&original) && !fault.startup());
    Ok(())
}
fn drain_eof() -> Result<()> {
    let r = Request::new("/bin/sh", &["-c", "printf ready; while :; do :; done"]);
    let mut data = [0; 5];
    let mut eof = false;
    let mut drain = None;
    let fault = expected(
        r.stream(
            &mut launch,
            Ok(|mut pipe: Stdout, _: &Evidence| {
                drain = Some(pipe.drain.clone());
                pipe.read_exact(&mut data)?;
                r.caller.cancel();
                eof = pipe.read(&mut [0])? == 0;
                Ok(())
            }),
        ),
        Kind::Cancelled,
    )?;
    ensure!(&data == b"ready" && eof && !drain.unwrap().expired() && !fault.startup());
    Ok(())
}
fn drain_timeout() -> Result<()> {
    let r = Request::new("/bin/sh", &["-c", SPIN]);
    let mut drain = None;
    let fault = expected(
        r.stream(
            &mut launch,
            Ok(|pipe: Stdout, _: &Evidence| {
                drain = Some(pipe.drain.clone());
                r.caller.cancel();
                while !pipe.drain.expired() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err::<(), _>(Fault::new(Kind::Cancelled, "I/O cancellation"))
            }),
        ),
        Kind::Cancelled,
    )?;
    ensure!(drain.unwrap().expired() && !fault.startup());
    Ok(())
}

fn bounds(stderr: bool, bytes: usize, forward: bool) -> Result<()> {
    let sink = Sink::default();
    let count = bytes.to_string();
    let mut r = if forward || stderr {
        let command = if stderr {
            r#"head -c "$1" /dev/zero >&2"#
        } else {
            r#"head -c "$1" /dev/zero"#
        };
        Request::new(
            "/bin/sh",
            &[
                "-c",
                command,
                if forward {
                    "forwarded-probe"
                } else {
                    "stderr-probe"
                },
                &count,
            ],
        )
    } else {
        Request::new("/usr/bin/head", &["-c", &count, "/dev/zero"])
    };
    if forward {
        if stderr {
            r.err = Some(sink.clone());
        } else {
            r.out = Some(sink.clone());
        }
    }
    let result = classify(entry(&r, stderr && !forward, &mut launch), r.command);
    let forwarded = sink.lock().unwrap();
    let (exact, exceeded) = match result {
        Ok(o) => {
            let (data, empty) = if stderr {
                (o.stderr, o.stdout)
            } else {
                (o.stdout, o.stderr)
            };
            (
                o.code == 0
                    && data == vec![0; bytes]
                    && empty.is_empty()
                    && (!forward || *forwarded == data),
                false,
            )
        }
        Err(e) if e.kind == Kind::Limit => (
            false,
            e.message.contains("process output exceeded 16 bytes"),
        ),
        Err(e) => return Err(e),
    };
    ensure!(policy::bounded_result(
        bytes,
        16,
        exceeded,
        exact,
        forwarded.len()
    ));
    Ok(())
}
fn stream_count() -> Result<()> {
    let r = Request::new("/usr/bin/head", &["-c", "4096", "/dev/zero"]);
    let result = classify(
        r.stream(
            &mut launch,
            Ok(|mut pipe: Stdout, _: &Evidence| {
                let mut buffer = [0; 257];
                let mut total = 0;
                loop {
                    let n = pipe.read(&mut buffer)?;
                    if n == 0 {
                        return Ok(total);
                    }
                    total += n;
                }
            }),
        ),
        r.command,
    )?;
    ensure!(result.code == 0 && result.stdout == 4096 && result.stderr.is_empty());
    Ok(())
}
fn stream_exit() -> Result<()> {
    let r = Request::new("/bin/sh", &["-c", "printf out; printf err >&2; exit 7"]);
    let result = classify(r.stream(&mut launch, Ok(read_all)), r.command)?;
    ensure!(result.code == 7 && result.stdout == b"out" && result.stderr == b"err");
    Ok(())
}
fn blocked_writer(stderr: bool) -> Result<()> {
    let cmd = if stderr {
        "head -c 1048576 /dev/zero >&2"
    } else {
        "head -c 1048576 /dev/zero"
    };
    let r = Request::new("/bin/sh", &["-c", cmd]);
    let fault = expected(classify(r.buffered(&mut launch), r.command), Kind::Limit)?;
    ensure!(fault.message.as_ref() == "process output exceeded 16 bytes");
    Ok(())
}
fn blocked_reader() -> Result<()> {
    let r = Request::new("/usr/bin/head", &["-c", "1048576", "/dev/zero"]);
    let fault = expected(
        classify(
            r.stream(
                &mut launch,
                Ok(|mut pipe: Stdout, _: &Evidence| {
                    pipe.read_exact(&mut [0])?;
                    Err::<(), _>(Fault::new(Kind::Reader, "invalid history record"))
                }),
            ),
            r.command,
        ),
        Kind::Reader,
    )?;
    ensure!(fault.message.as_ref() == "invalid history record");
    Ok(())
}
fn closed_input() -> Result<()> {
    let mut r = Request::new("/usr/bin/true", &[]);
    let data = vec![0; 4 * 1024 * 1024];
    r.input = &data;
    r.budget = Duration::from_secs(10);
    r.limit = 1024;
    let o = r.buffered(&mut launch)?;
    ensure!(o.code == 0 && o.stdout.is_empty() && o.stderr.is_empty());
    Ok(())
}
