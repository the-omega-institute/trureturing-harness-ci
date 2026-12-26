mod builds;
mod fixture;
mod policy;
mod process;
mod reader;

use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use unicode_general_category::{GeneralCategory, get_general_category};

const CASE: &str = "test_missing_git_identity_fails_before_producer";
const MARKER: &str = "producer entered";

#[derive(Clone, Copy)]
enum Case {
    Reader,
    Phases,
    Failed,
    Terminated,
    Cancelled,
    Unrelated,
    MissingIdentity,
    SkipLock,
    SkipPhases,
}

// The class loader discovers methods alphabetically. The managed caller's
// eight individual selections have a different order.
const NAMED: [(&str, Case); 9] = [
    (
        "test_cancelled_waiter_leaves_holder_and_next_waiter_intact",
        Case::Cancelled,
    ),
    (
        "test_failed_build_preserves_status_and_releases_waiter",
        Case::Failed,
    ),
    (
        "test_linked_reader_materializes_pinned_sources_with_offline_origin",
        Case::Reader,
    ),
    (
        "test_main_and_linked_worktrees_wait_across_all_build_phases",
        Case::Phases,
    ),
    (CASE, Case::MissingIdentity),
    (
        "test_skip_lock_does_not_block_other_builds_during_any_package_phase",
        Case::SkipPhases,
    ),
    (
        "test_skip_lock_runs_while_another_build_holds_lock_without_releasing_it",
        Case::SkipLock,
    ),
    ("test_terminated_build_releases_waiter", Case::Terminated),
    (
        "test_unrelated_repositories_build_independently",
        Case::Unrelated,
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

fn quoted(text: &str) -> String {
    quoted_os(OsStr::new(text))
}

fn quoted_os(text: &OsStr) -> String {
    let quote = if text.as_bytes().contains(&b'\'') && !text.as_bytes().contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut result = String::from(quote);
    render_os(text, &mut result, Some(quote));
    result.push(quote);
    result
}

fn displayed_os(text: &OsStr) -> String {
    let mut result = String::new();
    render_os(text, &mut result, None);
    result
}

// Unix path bytes survive surrogateescape decoding and stderr's
// backslashreplace encoding. Escape undecodable bytes exactly once.
fn render_os(value: &OsStr, result: &mut String, quote: Option<char>) {
    for chunk in value.as_bytes().utf8_chunks() {
        if let Some(quote) = quote {
            append_quoted(result, chunk.valid(), quote);
        } else {
            result.push_str(chunk.valid());
        }
        for byte in chunk.invalid() {
            result.push_str(&format!("\\udc{byte:02x}"));
        }
    }
}

fn append_quoted(result: &mut String, text: &str, quote: char) {
    for c in text.chars() {
        match c {
            '\n' => result.push_str("\\n"),
            '\t' => result.push_str("\\t"),
            '\r' => result.push_str("\\r"),
            '\\' => result.push_str("\\\\"),
            c if c == quote => result.extend(['\\', c]),
            ' ' => result.push(' '),
            c if get_general_category(c)
                .abbreviation()
                .starts_with(['C', 'Z']) =>
            {
                let n = c as u32;
                result.push_str(&match n {
                    0..=0xff => format!("\\x{n:02x}"),
                    0x100..=0xffff => format!("\\u{n:04x}"),
                    _ => format!("\\U{n:08x}"),
                });
            }
            c => result.push(c),
        }
    }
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
fn producer(mut input: impl BufRead, mut output: impl Write) -> io::Result<u8> {
    writeln!(output, "{MARKER}")?;
    output.flush()?;
    let mut line = String::new();
    input.read_line(&mut line)?;
    line.trim()
        .parse::<i32>()
        .map(|n| n as u8)
        .map_err(io::Error::other)
}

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
            writeln!(out, "OK")?;
        } else {
            let mut counts = Vec::new();
            if failed > 0 {
                counts.push(format!("failures={failed}"));
            }
            if errors > 0 {
                counts.push(format!("errors={errors}"));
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

fn run(
    args: impl IntoIterator<Item = OsString>,
    commands: &mut impl process::Commands,
    out: &mut impl Write,
) -> u8 {
    let outcome = try_run(args, commands, out).and_then(|code| {
        out.flush()?;
        Ok(code)
    });
    policy::reported_exit(outcome.ok())
}

fn try_run(
    args: impl IntoIterator<Item = OsString>,
    commands: &mut impl process::Commands,
    out: &mut impl Write,
) -> io::Result<u8> {
    let mut args = args.into_iter();
    let mut repo = None;
    let mut case = None;
    let mut suite = false;
    while let Some(arg) = args.next() {
        if arg == "build-lock" && !suite {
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
                "AttributeError: type object 'LeanBuildLockTests' has no attribute '{}'",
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
        let label = format!("{name} (lean_build_lock_contract.LeanBuildLockTests.{name})");
        write!(out, "{label} ... ")?;
        out.flush()?;
        let report = fixture::run(&repo, commands, selected);
        summary.record(out, &label, report)?;
    }
    summary.finish(out, start.elapsed())
}

fn main() -> ExitCode {
    let mut args = env::args_os();
    let name = args.next().unwrap_or_default();
    if Path::new(&name).file_name().is_some_and(|n| n == "dotnet") {
        return producer(io::stdin().lock(), io::stdout().lock())
            .unwrap_or(1)
            .into();
    }
    run(args, &mut process::System, &mut io::stderr().lock()).into()
}

#[cfg(test)]
#[path = "../tests/build_lock.rs"]
mod tests;
