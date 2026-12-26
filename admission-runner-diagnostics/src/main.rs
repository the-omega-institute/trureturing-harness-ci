//! The supplied scripts are subjects. Each contract and helper is native.
mod api;
mod fixture;
#[cfg(target_os = "linux")]
mod linux;
mod policy;
mod process;
#[cfg(test)]
#[path = "../tests/suite.rs"]
mod suite;

use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};
use unicode_general_category::{GeneralCategory, get_general_category};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Disabled,
    Enabled,
    NonLinux,
    Start,
    Missing,
    Memory,
    Dispatch,
    Close,
    Stale,
    Partial,
    Console,
    Signal,
    Sudo,
}
const NAMED: [(&str, Case); 13] = [
    (
        "test_cleanup_failure_is_redacted_and_keeps_business_exit",
        Case::Close,
    ),
    (
        "test_console_failure_and_partial_writes_preserve_exit",
        Case::Console,
    ),
    (
        "test_disabled_exec_preserves_pid_argv_and_exit",
        Case::Disabled,
    ),
    (
        "test_dispatch_adds_diagnostics_only_for_literal_true",
        Case::Dispatch,
    ),
    (
        "test_linux_signal_sender_and_term_join_entire_business_tree",
        Case::Signal,
    ),
    (
        "test_linux_sudo_observer_detaches_without_signalling_worker",
        Case::Sudo,
    ),
    (
        "test_memory_uses_cgroup_current_limit_and_oom_events",
        Case::Memory,
    ),
    (
        "test_missing_tool_permissions_and_early_observer_exit_fail_open",
        Case::Missing,
    ),
    ("test_nonlinux_is_explicit_and_transparent", Case::NonLinux),
    (
        "test_observer_failure_preserves_exit_and_redacts_error",
        Case::Start,
    ),
    (
        "test_partial_tracer_start_failure_still_reaps_real_process",
        Case::Partial,
    ),
    (
        "test_stale_process_or_group_identity_cannot_receive_cleanup",
        Case::Stale,
    ),
    (
        "test_true_enables_observation_and_preserves_business_exit",
        Case::Enabled,
    ),
];
const NAME: &str = "trureturing-cache-publish-contracts";
const DASH: &str = "----------------------------------------------------------------------";
const RULE: &str = "======================================================================";

#[derive(Default)]
struct Report {
    failure: Option<String>,
    errors: Vec<io::Error>,
}

fn diagnostic(error: &io::Error) -> String {
    let Some(errno) = error.raw_os_error() else {
        return error.to_string();
    };
    let kind = match errno {
        libc::EEXIST => "FileExistsError",
        libc::EPERM | libc::EACCES => "PermissionError",
        libc::ENOENT => "FileNotFoundError",
        libc::ENOTDIR => "NotADirectoryError",
        libc::EISDIR => "IsADirectoryError",
        libc::ECHILD => "ChildProcessError",
        libc::EPIPE => "BrokenPipeError",
        libc::EAGAIN | libc::EINPROGRESS | libc::EALREADY => "BlockingIOError",
        libc::ESRCH => "ProcessLookupError",
        _ => "OSError",
    };
    let message = error.to_string();
    let description = message
        .strip_suffix(&format!(" (os error {errno})"))
        .unwrap_or(&message);
    format!("{kind}: [Errno {errno}] {description}")
}

// The producer in the private fixture only synchronizes over stdin/stdout.
const OPTIONS: [&str; 4] = ["--repository", "--case", "--fixture", "--help"];

// The option name ends at the first '=' even when its payload is not UTF-8.
fn split_option(bytes: &[u8]) -> (&[u8], Option<&OsStr>) {
    match bytes.iter().position(|&b| b == b'=') {
        None => (bytes, None),
        Some(i) => (&bytes[..i], Some(OsStr::from_bytes(&bytes[i + 1..]))),
    }
}

fn matching_option(prefix: &[u8]) -> Option<&'static str> {
    OPTIONS
        .into_iter()
        .find(|name| name.as_bytes().starts_with(prefix))
}

fn is_value(arg: &OsStr) -> bool {
    let bytes = arg.as_bytes();
    let known_name = matching_option(split_option(bytes).0).is_some();
    // Only the first digit matters. Invalid bytes later in the argument do
    // not change recognition of a negative-number prefix.
    let digits = bytes
        .strip_prefix(b"-.")
        .or_else(|| bytes.strip_prefix(b"-"));
    let decimal = digits
        .and_then(|value| value.utf8_chunks().next())
        .and_then(|chunk| chunk.valid().chars().next())
        .is_some_and(|c| get_general_category(c) == GeneralCategory::DecimalNumber);
    policy::option_value(bytes, known_name, decimal)
}

// Print each status at completion, then group the details by category
// after the last case. A single test may have several cleanup errors.
#[derive(Default)]
struct Summary {
    ran: usize,
    skipped: usize,
    errors: Vec<(String, io::Error)>,
    failures: Vec<(String, String)>,
}

impl Summary {
    fn record(&mut self, out: &mut impl Write, label: &str, report: Report) -> io::Result<()> {
        self.ran += 1;
        let mut printed = false;
        if let Some(message) = report.failure {
            writeln!(out, "FAIL")?;
            self.failures.push((label.to_owned(), message));
            printed = true;
        }
        for error in report.errors {
            if printed {
                write!(out, "{label} ... ")?;
            }
            writeln!(out, "ERROR")?;
            self.errors.push((label.to_owned(), error));
            printed = true;
        }
        if !printed {
            writeln!(out, "ok")?;
        }
        out.flush()
    }

    fn finish(self, out: &mut impl Write, elapsed: Duration) -> io::Result<u8> {
        writeln!(out)?;
        for (label, error) in &self.errors {
            let error = diagnostic(error);
            writeln!(out, "{RULE}\nERROR: {label}\n{DASH}\n{error}\n")?;
        }
        for (label, message) in &self.failures {
            writeln!(
                out,
                "{RULE}\nFAIL: {label}\n{DASH}\nAssertionError: {message}\n"
            )?;
        }
        let plural = if self.ran == 1 { "" } else { "s" };
        writeln!(
            out,
            "{DASH}\nRan {} test{plural} in {:.3}s\n",
            self.ran,
            elapsed.as_secs_f64()
        )?;
        let failed = self.failures.len();
        let errors = self.errors.len();
        let code = policy::exit_code(failed, errors);
        if code == 0 {
            if self.skipped == 0 {
                writeln!(out, "OK")?;
            } else {
                writeln!(out, "OK (skipped={})", self.skipped)?;
            }
        } else {
            let mut counts = Vec::new();
            if failed > 0 {
                counts.push(format!("failures={failed}"));
            }
            if errors > 0 {
                counts.push(format!("errors={errors}"));
            }
            if self.skipped > 0 {
                counts.push(format!("skipped={}", self.skipped));
            }
            writeln!(out, "FAILED ({})", counts.join(", "))?;
        }
        Ok(code)
    }
}

fn usage(out: &mut impl Write, message: &str) -> io::Result<u8> {
    writeln!(out, "usage: {NAME} [-h] --repository REPOSITORY
                                           [--case CASE] [--fixture FIXTURE]
                                           {{runner-diagnostics,build-lock,build-work,material,judge-producer,partition,pr,snapshot,release,prepare-release-report}}
{NAME}: error: {message}")?;
    Ok(2)
}

fn run(args: impl IntoIterator<Item = OsString>, out: &mut impl Write) -> u8 {
    let outcome = try_run(args, out).and_then(|code| {
        out.flush()?;
        Ok(code)
    });
    policy::reported_exit(outcome.ok())
}

fn try_run(args: impl IntoIterator<Item = OsString>, out: &mut impl Write) -> io::Result<u8> {
    let mut args = args.into_iter();
    let mut repo = None;
    let mut case = None;
    let mut suite = false;
    while let Some(arg) = args.next() {
        if arg == "runner-diagnostics" && !suite {
            suite = true;
            continue;
        }
        let (prefix, inline) = split_option(arg.as_bytes());
        let name =
            matching_option(prefix).filter(|_| prefix.starts_with(b"--") && prefix.len() > 2);
        match name {
            Some(name @ ("--repository" | "--case" | "--fixture")) => {
                let value = match inline {
                    Some(value) => value.to_owned(),
                    None => {
                        let Some(value) = args.next().filter(|value| is_value(value)) else {
                            return usage(out, &format!("argument {name}: expected one argument"));
                        };
                        value
                    }
                };
                match name {
                    "--repository" => repo = Some(PathBuf::from(value)),
                    "--case" => case = Some(value),
                    _ => {
                        return usage(
                            out,
                            "--fixture is required for prepare-release-report and applies only to that command",
                        );
                    }
                }
            }
            _ => {
                return usage(
                    out,
                    &format!("unrecognized arguments: {}", displayed_os(&arg)),
                );
            }
        }
    }
    let Some(repo) = repo else {
        return usage(out, "the following arguments are required: --repository");
    };
    if !suite {
        return usage(out, "the following arguments are required: suite");
    }
    let case = case.as_deref().filter(|s| !s.is_empty());
    if case.is_some_and(|s| !s.as_bytes().starts_with(b"test_")) {
        return usage(
            out,
            "--case requires a named build-lock or runner-diagnostics test",
        );
    }
    let repo = match fixture::repository(&repo) {
        Ok(path) => path,
        Err(error) => {
            writeln!(out, "{error}")?;
            return Ok(1);
        }
    };
    let start = Instant::now();
    let mut summary = Summary::default();
    let cases = if let Some(case) = case {
        let Some(entry) = NAMED.iter().find(|(name, _)| case == *name) else {
            // The loader reports a missing method as one failed lookup.
            let name = displayed_os(case);
            let part = name.split('.').next().expect("method name");
            let label = format!("{part} (unittest.loader._FailedTest.{part})");
            write!(out, "{label} ... ")?;
            out.flush()?;
            let mut report = Report::default();
            report.errors.push(io::Error::other(format!(
                "AttributeError: type object 'RunnerDiagnosticsTests' has no attribute '{}'",
                part
            )));
            summary.record(out, &label, report)?;
            return summary.finish(out, start.elapsed());
        };
        std::slice::from_ref(entry)
    } else {
        &NAMED[..]
    };
    for &(name, selected) in cases {
        let label = format!("{name} (runner_diagnostics_contract.RunnerDiagnosticsTests.{name})");
        write!(out, "{label} ... ")?;
        out.flush()?;
        if let Some(why) = fixture::skip(
            selected,
            cfg!(target_os = "linux"),
            unsafe { libc::geteuid() } == 0,
        ) {
            summary.ran += 1;
            summary.skipped += 1;
            writeln!(out, "skipped '{why}'")?;
            out.flush()?;
            continue;
        }
        let report = fixture::run(&repo, selected);
        summary.record(out, &label, report)?;
    }
    summary.finish(out, start.elapsed())
}
fn displayed_os(arg: &OsStr) -> String {
    arg.to_string_lossy().into_owned()
}

fn main() -> ExitCode {
    // SAFETY: refuse privilege gain on all Linux execs in this process tree.
    // No process outside this invocation changes its execution policy.
    #[cfg(target_os = "linux")]
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        return ExitCode::FAILURE;
    }
    let mut args = env::args_os();
    let name = args.next().unwrap_or_default();
    if Path::new(&name).file_name() == Some(OsStr::new("strace")) {
        return process::tracer_double().into();
    }
    let mut args = args.peekable();
    if args.peek().cloned().as_deref() == Some(OsStr::new("--fixture-process")) {
        return process::helper(args.skip(1).collect())
            .unwrap_or(125)
            .into();
    }
    run(args, &mut io::stderr().lock()).into()
}
