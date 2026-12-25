//! Exercise a holder, a bypass build and a waiter on the same Git lock.
use crate::fixture::path_error;
use crate::policy::{self, Probe};
use crate::process::{Commands, Leader, Session};
use crate::{MARKER, Report, quoted};
use std::fs::{File, TryLockError};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::Command;

const WAITING: &str = "lean-cache-run: waiting for another Lean build to finish";

enum Problem {
    Failure(String),
    Error(io::Error),
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::Error(error)
    }
}

type Check = Result<(), Problem>;

fn expect(line: &str, message: &str) -> Check {
    let expected = format!("{message}\n");
    if policy::exact_line(expected.as_bytes(), line.as_bytes()) {
        return Ok(());
    }
    Err(Problem::Failure(line_difference(&expected, line)))
}

// Both expected messages are single ASCII lines. Keep the short repr in
// the header separate from the full line difference in the assertion.
fn line_difference(expected: &str, line: &str) -> String {
    let left = quoted(expected);
    let mut right = quoted(line);
    let len = right.chars().count();
    if len > 80 {
        let common = left
            .chars()
            .zip(right.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let start = common + 41;
        if len > start + 5 + 12 {
            let head: String = right.chars().take(start).collect();
            let tail: String = right.chars().skip(len - 5).collect();
            right = format!("{head}[{} chars]{tail}", len - start - 5);
        }
    }
    let header = format!("{left} != {right}");
    if line.chars().count() > 65536 {
        return header;
    }
    if line.is_empty() {
        return format!("{header}\n- {expected}");
    }
    if !line.ends_with('\n') {
        return if expected.strip_suffix('\n') == Some(line) {
            format!("{header}\n  {expected}- \n")
        } else {
            format!("{header}\n- {expected}- \n+ {line}\n")
        };
    }

    let a = expected.chars().count();
    let b = line.chars().count();
    let diff = if a + b + 5 > 640 {
        format!(
            "\nDiff is {} characters long. Set self.maxDiff to None to see it.",
            a + b + 5
        )
    } else {
        let prefix = expected
            .chars()
            .zip(line.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = expected
            .chars()
            .rev()
            .zip(line.chars().rev())
            .take(a.min(b) - prefix)
            .take_while(|(a, b)| a == b)
            .count();
        let same = prefix + suffix;
        let mut diff = format!("\n- {expected}");
        if 8 * same >= 3 * (a + b) && a > same {
            let mark = if b == same { "-" } else { "^" };
            diff.push_str(&format!(
                "? {}{}\n",
                " ".repeat(prefix),
                mark.repeat(a - same)
            ));
        }
        diff.push_str(&format!("+ {line}"));
        if 8 * same >= 3 * (a + b) && b > same {
            let mark = if a == same { "+" } else { "^" };
            diff.push_str(&format!(
                "? {}{}\n",
                " ".repeat(prefix),
                mark.repeat(b - same)
            ));
        }
        diff
    };
    header + &diff
}

fn probe(lock: &Path, expect_held: bool) -> Check {
    let file = File::options()
        .create(true)
        .append(true)
        .open(lock)
        .map_err(|error| path_error(error, lock))?;
    let errno = match file.try_lock() {
        Ok(()) => None,
        Err(TryLockError::WouldBlock) => Some(libc::EWOULDBLOCK),
        Err(TryLockError::Error(error)) => match error.raw_os_error() {
            Some(errno) => Some(errno),
            None => return Err(error.into()),
        },
    };
    match policy::probe(
        expect_held,
        errno,
        libc::EAGAIN,
        libc::EALREADY,
        libc::EINPROGRESS,
    ) {
        Probe::Passed => Ok(()),
        Probe::UnexpectedlyFree => Err(Problem::Failure("BlockingIOError not raised".into())),
        Probe::Error => Err(io::Error::from_raw_os_error(errno.expect("failed flock")).into()),
    }
}

fn finish<L: Leader, I: Write, O: Read>(process: &mut Session<L, I, O>) -> Check {
    let status = process.finish_phase()?;
    if status == 0 {
        Ok(())
    } else {
        Err(Problem::Failure(format!("0 != {status}")))
    }
}

pub fn run(dir: &Path, template: &Command, commands: &mut impl Commands, report: &mut Report) {
    let lock = dir.join("main checkout/.git/stratalint-lean-build.lock");
    let mut processes = Vec::new();
    let result = (|| -> Check {
        for (checkout, option, message) in [
            ("main checkout", None, MARKER),
            ("worktree one", Some("LEAN_SKIP_LOCK=1"), MARKER),
            ("worktree two", Some("LEAN_SKIP_LOCK=0"), WAITING),
        ] {
            let mut cmd = Command::new(template.get_program());
            for (key, value) in template.get_envs() {
                if let Some(value) = value {
                    cmd.env(key, value);
                } else {
                    cmd.env_remove(key);
                }
            }
            cmd.current_dir(dir.join(checkout))
                .args([
                    "--no-print-directory",
                    "-s",
                    "-o",
                    "install-tools",
                    "lean",
                    "LEAN_TARGETS=D5.Probe",
                ])
                .args(option);
            let process = commands
                .start(cmd)
                .map_err(|e| path_error(e, Path::new("make")))?;
            // Register cleanup immediately, including for a bad first line.
            processes.push(process);
            expect(&processes.last_mut().unwrap().line()?, message)?;
        }
        let [holder, bypass, waiter] = processes.as_mut_slice() else {
            unreachable!()
        };
        finish(bypass)?;
        probe(&lock, true)?;
        finish(holder)?;
        expect(&waiter.line()?, MARKER)?;
        finish(waiter)?;
        probe(&lock, false)
    })();
    match result {
        Ok(()) => (),
        Err(Problem::Failure(message)) => report.failure = Some(message),
        Err(Problem::Error(error)) => report.errors.push(error),
    }
    for process in processes.iter_mut().rev() {
        if let Err(error) = process.cleanup() {
            report.errors.push(error);
        }
    }
}
