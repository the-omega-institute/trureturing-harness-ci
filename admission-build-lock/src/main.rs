mod fixture;
mod policy;
mod process;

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
const NAME: &str = "trureturing-cache-publish-contracts";
const DASH: &str = "----------------------------------------------------------------------";
const RULE: &str = "======================================================================";

#[derive(Default)]
struct Report {
    failure: Option<String>,
    errors: Vec<io::Error>,
}

fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut result = String::from(quote);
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
    result.push(quote);
    result
}

fn diagnostic(error: &io::Error) -> String {
    let Some(errno) = error.raw_os_error() else {
        return error.to_string();
    };
    let kind = match errno {
        libc::EPERM | libc::EACCES => "PermissionError",
        libc::ENOENT => "FileNotFoundError",
        libc::ENOTDIR => "NotADirectoryError",
        libc::EISDIR => "IsADirectoryError",
        libc::ECHILD => "ChildProcessError",
        libc::EPIPE => "BrokenPipeError",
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

// A bare dash, negative number prefix or embedded space can be a value.
// A following option must never satisfy an earlier option's arity.
fn is_value(arg: &OsStr) -> bool {
    let bytes = arg.as_bytes();
    let Some(rest) = bytes.strip_prefix(b"-") else {
        return true;
    };
    // Recognized assignments remain options even if the value has spaces.
    if let Some((name, _)) = arg.to_str().and_then(|s| s.split_once('='))
        && name.starts_with("--")
        && name.len() > 2
        && ["--repository", "--case", "--fixture", "--help"]
            .iter()
            .any(|s| s.starts_with(name))
    {
        return false;
    }
    if rest.is_empty() || bytes.contains(&b' ') {
        return true;
    }
    let digits = rest.strip_prefix(b".").unwrap_or(rest);
    str::from_utf8(digits)
        .ok()
        .and_then(|s| s.chars().next())
        .is_some_and(|c| get_general_category(c) == GeneralCategory::DecimalNumber)
}

impl Report {
    fn finish(&self, out: &mut impl Write, label: &str, elapsed: Duration) -> io::Result<u8> {
        let mut counts = Vec::new();
        if self.failure.is_some() {
            writeln!(out, "FAIL")?;
            counts.push("failures=1".to_owned());
        }
        for (i, _) in self.errors.iter().enumerate() {
            if i > 0 || self.failure.is_some() {
                write!(out, "{label} ... ")?;
            }
            writeln!(out, "ERROR")?;
        }
        if !self.errors.is_empty() {
            counts.push(format!("errors={}", self.errors.len()));
        }
        if counts.is_empty() {
            writeln!(out, "ok")?;
        }
        writeln!(out)?;
        for error in &self.errors {
            let error = diagnostic(error);
            writeln!(out, "{RULE}\nERROR: {label}\n{DASH}\n{error}\n")?;
        }
        if let Some(message) = &self.failure {
            writeln!(
                out,
                "{RULE}\nFAIL: {label}\n{DASH}\nAssertionError: {message}\n"
            )?;
        }
        writeln!(out, "{DASH}\nRan 1 test in {:.3}s\n", elapsed.as_secs_f64())?;
        let code = policy::exit_code(self.failure.is_some(), self.errors.len());
        if code == 0 {
            writeln!(out, "OK")?;
        } else {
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
        } else if let Some(value) = arg.as_bytes().strip_prefix(b"--repository=") {
            repo = Some(PathBuf::from(OsStr::from_bytes(value)));
        } else if let Some(value) = arg.as_bytes().strip_prefix(b"--case=") {
            case = Some(OsStr::from_bytes(value).to_owned());
        } else if arg == "--repository" || arg == "--case" || arg == "--fixture" {
            let Some(value) = args.next().filter(|value| is_value(value)) else {
                return usage(
                    out,
                    &format!("argument {}: expected one argument", arg.to_string_lossy()),
                );
            };
            if arg == "--repository" {
                repo = Some(PathBuf::from(value));
            } else if arg == "--case" {
                case = Some(value);
            } else {
                return usage(
                    out,
                    "--fixture is required for prepare-release-report and applies only to that command",
                );
            }
        } else {
            return usage(
                out,
                &format!("unrecognized arguments: {}", arg.to_string_lossy()),
            );
        }
    }
    let Some(repo) = repo else {
        return usage(out, "the following arguments are required: --repository");
    };
    if !suite || case.is_none() {
        return usage(
            out,
            "this native slice requires build-lock and one named --case",
        );
    }
    let case = case.unwrap();
    if !case.as_encoded_bytes().starts_with(b"test_") {
        return usage(
            out,
            "--case requires a named build-lock or runner-diagnostics test",
        );
    }
    if case != CASE {
        writeln!(
            out,
            "{NAME}: unimplemented build-lock case: {}",
            case.to_string_lossy()
        )?;
        return Ok(1);
    }
    let label = format!("{CASE} (lean_build_lock_contract.LeanBuildLockTests.{CASE})");
    let start = Instant::now();
    write!(out, "{label} ... ")?;
    out.flush()?;
    let report = fixture::run(&repo, commands);
    report.finish(out, &label, start.elapsed())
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
