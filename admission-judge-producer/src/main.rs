//! Standalone judge-producer contract. The caller supplies the subject.
mod fixture;
mod policy;
mod process;

use policy::Case;
use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output};
use std::time::{Duration, Instant};
use unicode_general_category::{GeneralCategory, get_general_category};

const CASES: [(&str, Case); 6] = [
    (
        "test_absent_bundle_directory_reports_fallback_and_exits_zero",
        Case::Absent,
    ),
    (
        "test_exit_two_without_exact_diagnostic_keeps_fallback",
        Case::Diagnostic,
    ),
    (
        "test_invalid_selector_invocation_has_distinct_input_failure",
        Case::Invalid,
    ),
    (
        "test_missing_or_nonrunnable_bundle_keeps_the_standalone_fallback",
        Case::Fallback,
    ),
    (
        "test_probe_invokes_only_the_exact_producer_dll",
        Case::Arguments,
    ),
    (
        "test_runnable_cached_or_newly_built_bundle_supplies_absolute_producer",
        Case::Runnable,
    ),
];

const NAME: &str = "trureturing-cache-publish-contracts";
const DASH: &str = "----------------------------------------------------------------------";
const RULE: &str = "======================================================================";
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

#[derive(Default)]
struct Summary {
    ran: usize,
    errors: Vec<(String, String)>,
    failures: Vec<(String, String)>,
}

impl Summary {
    fn record(
        &mut self,
        label: &str,
        result: io::Result<Option<String>>,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let kind = match result {
            Err(e) => {
                self.errors.push((label.into(), diagnostic(&e)));
                "ERROR"
            }
            Ok(Some(reason)) => {
                self.failures.push((label.into(), reason));
                "FAIL"
            }
            Ok(None) => return Ok(()),
        };
        writeln!(out, "{kind}")?;
        out.flush()
    }

    fn finish(self, out: &mut impl Write, elapsed: Duration) -> io::Result<u8> {
        writeln!(out)?;
        for (label, error) in &self.errors {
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
    commands: &mut impl FnMut(&mut Command) -> io::Result<Output>,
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
    commands: &mut impl FnMut(&mut Command) -> io::Result<Output>,
    out: &mut impl Write,
) -> io::Result<u8> {
    let mut args = args.into_iter();
    let mut repo = None;
    let mut case = None;
    let mut suite = false;
    while let Some(arg) = args.next() {
        if arg == "judge-producer" && !suite {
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
    if case.is_some() {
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
    for (name, case) in CASES {
        let label = format!("{name} (judge_producer_contract.JudgeProducerContracts.{name})");
        write!(out, "{label} ... ")?;
        out.flush()?;
        summary.ran += 1;
        let before = summary.errors.len() + summary.failures.len();
        let mut fixtures = Vec::new();
        let result = fixture::run(&repo, case, commands, &mut fixtures, |sub, result| {
            if let Some(sub) = sub {
                write!(out, "\n  {label} {sub} ... ")?;
                summary.record(&format!("{label} {sub}"), result, out)
            } else {
                summary.record(&label, result, out)
            }
        });
        // All four subtest directories belong to one method. Even a
        // broken report stream must release them before dispatch stops.
        let mut cleanup = Vec::new();
        for fixture in fixtures.into_iter().rev() {
            if let Err(e) = fixture.close() {
                cleanup.push(e)
            }
        }
        result?;
        for e in cleanup {
            if summary.errors.len() + summary.failures.len() != before {
                write!(out, "{label} ... ")?;
            }
            summary.record(&label, Err(e), out)?;
        }
        if before == summary.errors.len() + summary.failures.len() {
            writeln!(out, "ok")?;
        }
        out.flush()?;
    }
    summary.finish(out, start.elapsed())
}

fn main() -> ExitCode {
    let mut args = env::args_os();
    let first = args.next().unwrap_or_default();
    if Path::new(&first).file_name() == Some(OsStr::new("dotnet")) {
        return fixture::dotnet(args).into();
    }
    run(args, &mut process::capture, &mut io::stderr().lock()).into()
}

#[cfg(test)]
#[path = "../tests/suite.rs"]
mod tests;
