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
    let terminated = line.ends_with('\n');
    let actual = if terminated {
        line.to_owned()
    } else {
        format!("{line}\n")
    };
    // With a missing terminator the comparison appends a newline to both
    // strings, leaving an extra blank line on the expected side.
    let mut diff = if actual == expected {
        format!("\n  {expected}")
    } else if let Some((minus, plus)) = line_marks(expected, &actual) {
        format!("\n- {expected}{minus}+ {actual}{plus}")
    } else if terminated {
        format!("\n- {expected}+ {actual}")
    } else {
        format!("\n+ {actual}- {expected}")
    };
    if !terminated {
        diff.push_str("- \n");
    }
    let size = diff.chars().count();
    if size > 640 {
        format!("{header}\nDiff is {size} characters long. Set self.maxDiff to None to see it.")
    } else {
        header + &diff
    }
}

// Both protocol messages are short ASCII lines. Skip alignment if even a
// complete match of the shorter line cannot reach 3/4 similarity.
fn line_marks(expected: &str, actual: &str) -> Option<(String, String)> {
    let a = expected.len();
    let b = actual.chars().count();
    if 8 * a.min(b) < 3 * (a + b) {
        return None;
    }
    let mut left = vec![' '; a];
    let mut right = vec![' '; b];
    let matched = mark_changes(
        &expected.chars().collect::<Vec<_>>(),
        &actual.chars().collect::<Vec<_>>(),
        &mut left,
        &mut right,
    );
    if 8 * matched < 3 * (a + b) {
        return None;
    }
    let render = |marks: Vec<char>| {
        let marks: String = marks.into_iter().collect();
        let marks = marks.trim_end();
        if marks.is_empty() {
            String::new()
        } else {
            format!("? {marks}\n")
        }
    };
    Some((render(left), render(right)))
}

// Anchor on the longest contiguous equal run, breaking ties by the first
// left then right position. Spaces may extend an anchor but cannot seed it.
// The gaps on either side can have their own matches and different widths.
fn mark_changes(a: &[char], b: &[char], left: &mut [char], right: &mut [char]) -> usize {
    let (mut x, mut y, mut len) = (0, 0, 0);
    for i in 0..a.len() {
        for j in 0..b.len() {
            let n = a[i..]
                .iter()
                .zip(&b[j..])
                .take_while(|(c, d)| c == d && !matches!(c, ' ' | '\t'))
                .count();
            if n > len {
                (x, y, len) = (i, j, n);
            }
        }
    }
    while x > 0 && y > 0 && a[x - 1] == ' ' && b[y - 1] == ' ' {
        x -= 1;
        y -= 1;
        len += 1;
    }
    while a.get(x + len) == Some(&' ') && b.get(y + len) == Some(&' ') {
        len += 1;
    }
    if len == 0 {
        left.fill(if b.is_empty() { '-' } else { '^' });
        right.fill(if a.is_empty() { '+' } else { '^' });
        return 0;
    }
    let before = mark_changes(&a[..x], &b[..y], &mut left[..x], &mut right[..y]);
    let after = mark_changes(
        &a[x + len..],
        &b[y + len..],
        &mut left[x + len..],
        &mut right[y + len..],
    );
    before + len + after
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
