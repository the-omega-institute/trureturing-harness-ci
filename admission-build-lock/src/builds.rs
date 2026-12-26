//! Named build protocols on real Git worktrees, with reverse group cleanup.
use crate::fixture::{WRAPPER, path_error};
use crate::policy::{self, Completion, Probe, Targets};
use crate::process::{Commands, Session};
use crate::{Case, MARKER, Report, quoted};
use std::fs::{File, TryLockError};
use std::io;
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

// Each expected value is one ASCII line. The reader may also see added
// lines before or after the pinned source.
pub(crate) fn line_difference(expected: &str, line: &str) -> String {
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
    let lines = actual.split_inclusive([
        '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ]);
    // Prefer an exact line. The original differ otherwise searches a
    // ten-line window on either side of the expected line.
    let equal = lines.clone().position(|part| part == expected);
    let mut matched = false;
    let mut diff = String::from("\n");
    for (i, part) in lines.enumerate() {
        if equal == Some(i) {
            diff.push_str(&format!("  {expected}"));
            matched = true;
        } else if equal.is_none()
            && !matched
            && i <= 10
            && let Some((minus, plus)) = line_marks(expected, part)
        {
            diff.push_str(&format!("- {expected}{minus}+ {part}{plus}"));
            matched = true;
        } else {
            diff.push_str("+ ");
            diff.push_str(part);
        }
    }
    // With a missing terminator the comparison appends a newline to both
    // strings, leaving an extra blank line on the expected side.
    if !matched {
        let shorter = !terminated && actual.lines().count() == 1;
        diff.insert_str(
            if shorter { diff.len() } else { 1 },
            &format!("- {expected}"),
        );
    }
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

fn status(actual: i32, expected: Completion) -> Check {
    if policy::accepts_status(expected, actual) {
        return Ok(());
    }
    Err(Problem::Failure(match expected {
        Completion::Success => format!("0 != {actual}"),
        Completion::FailedBuild => format!("23 != {actual}"),
        Completion::Terminated => "0 == 0".into(),
    }))
}

fn empty_tail(text: &str) -> Check {
    if text.is_empty() {
        return Ok(());
    }
    let mut right = quoted(text);
    let n = right.chars().count();
    if n > 80 {
        let start = if right.starts_with('\'') { 42 } else { 41 };
        let head: String = right.chars().take(start).collect();
        let tail: String = right.chars().skip(n - 5).collect();
        right = format!("{head}[{} chars]{tail}", n - start - 5);
    }
    let mut message = format!("'' != {right}");
    if text.chars().count() <= 65536 {
        let mut diff = String::from("\n");
        let terminated;
        let lines = if text.ends_with('\n') {
            text
        } else {
            terminated = format!("{text}\n");
            &terminated
        };
        for line in lines.split_inclusive([
            '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ]) {
            diff.push_str("+ ");
            diff.push_str(line);
        }
        let size = diff.chars().count();
        if size > 640 {
            message.push_str(&format!(
                "\nDiff is {size} characters long. Set self.maxDiff to None to see it."
            ));
        } else {
            message.push_str(&diff);
        }
    }
    Err(Problem::Failure(message))
}

const MAIN: &str = "main checkout";
const FIRST: &str = "worktree one";
const SECOND: &str = "worktree two";

fn make(targets: Targets) -> Command {
    let mut cmd = Command::new("make");
    cmd.args(["--no-print-directory", "-s", "-o", "install-tools", "lean"])
        .arg(match targets {
            Targets::All => "LEAN_TARGETS=",
            Targets::RootAndReg => "LEAN_TARGETS=D5.Probe Reg.Probe",
            Targets::Root => "LEAN_TARGETS=D5.Probe",
        });
    cmd
}

type Build<C> = Session<<C as Commands>::Leader, <C as Commands>::Input, <C as Commands>::Output>;

struct Builds<'a, C: Commands> {
    dir: &'a Path,
    lock: &'a Path,
    template: &'a Command,
    commands: &'a mut C,
    sessions: Vec<Build<C>>,
}

impl<C: Commands> Builds<'_, C> {
    fn start(&mut self, checkout: &str, mut cmd: Command, message: &str) -> Result<usize, Problem> {
        crate::fixture::copy_environment(self.template, &mut cmd);
        cmd.current_dir(self.dir.join(checkout));
        let program = cmd.get_program().to_owned();
        let child = self
            .commands
            .start(cmd)
            .map_err(|e| path_error(e, Path::new(&program)))?;
        let index = self.sessions.len();
        self.sessions.push(child);
        expect(&self.sessions[index].line()?, message)?;
        Ok(index)
    }

    fn finish(&mut self, index: usize) -> Check {
        status(self.sessions[index].finish_phase()?, Completion::Success)
    }

    fn phases(&mut self, index: usize, targets: Targets, held: bool) -> Check {
        let child = &mut self.sessions[index];
        let count = policy::phases(targets);
        for phase in 0..count {
            probe(self.lock, held)?;
            child.reply(b"0\n")?;
            if phase + 1 < count {
                expect(&child.line()?, MARKER)?;
            }
        }
        status(child.wait()?, Completion::Success)
    }

    fn exercise(&mut self, selected: Case) -> Check {
        use Targets::{All, Root, RootAndReg};
        match selected {
            Case::Phases => {
                let first = self.start(MAIN, make(All), MARKER)?;
                let second = self.start(FIRST, make(RootAndReg), WAITING)?;
                self.phases(first, All, true)?;
                expect(&self.sessions[second].line()?, MARKER)?;
                let third = self.start(SECOND, make(Root), WAITING)?;
                self.phases(second, RootAndReg, true)?;
                expect(&self.sessions[third].line()?, MARKER)?;
                self.phases(third, Root, true)?;
            }
            Case::Failed => {
                let mut wrapper = Command::new("bash");
                wrapper.args([WRAPPER, "--build"]);
                let first = self.start(FIRST, wrapper, MARKER)?;
                let second = self.start(MAIN, make(Root), WAITING)?;
                let child = &mut self.sessions[first];
                child.reply(b"23\n")?;
                status(child.wait()?, Completion::FailedBuild)?;
                empty_tail(&child.remaining()?)?;
                expect(&self.sessions[second].line()?, MARKER)?;
                self.finish(second)?;
            }
            Case::Terminated | Case::Cancelled => {
                let holder = self.start(MAIN, make(Root), MARKER)?;
                let queued = self.start(FIRST, make(Root), WAITING)?;
                let next = if matches!(selected, Case::Cancelled) {
                    status(self.sessions[queued].terminate()?, Completion::Terminated)?;
                    probe(self.lock, true)?;
                    let third = self.start(SECOND, make(Root), WAITING)?;
                    self.finish(holder)?;
                    third
                } else {
                    status(self.sessions[holder].terminate()?, Completion::Terminated)?;
                    queued
                };
                expect(&self.sessions[next].line()?, MARKER)?;
                self.finish(next)?;
            }
            Case::Unrelated => {
                let first = self.start(MAIN, make(Root), MARKER)?;
                let other = self.start("other repository", make(Root), MARKER)?;
                self.finish(first)?;
                return self.finish(other);
            }
            Case::SkipLock => {
                let holder = self.start(MAIN, make(Root), MARKER)?;
                let mut bypass = make(Root);
                bypass.arg("LEAN_SKIP_LOCK=1");
                let bypass = self.start(FIRST, bypass, MARKER)?;
                let mut waiter = make(Root);
                waiter.arg("LEAN_SKIP_LOCK=0");
                let waiter = self.start(SECOND, waiter, WAITING)?;
                self.finish(bypass)?;
                probe(self.lock, true)?;
                self.finish(holder)?;
                expect(&self.sessions[waiter].line()?, MARKER)?;
                self.finish(waiter)?;
            }
            Case::SkipPhases => {
                let mut bypass = make(All);
                bypass.arg("LEAN_SKIP_LOCK=1");
                let bypass = self.start(MAIN, bypass, MARKER)?;
                probe(self.lock, false)?;
                let normal = self.start(FIRST, make(Root), MARKER)?;
                probe(self.lock, true)?;
                self.finish(normal)?;
                return self.phases(bypass, All, false);
            }
            Case::MissingIdentity | Case::Reader => unreachable!("noninteractive case"),
        }
        probe(self.lock, false)
    }
}

pub fn run(
    dir: &Path,
    template: &Command,
    commands: &mut impl Commands,
    report: &mut Report,
    selected: Case,
) {
    let lock = dir.join("main checkout/.git/stratalint-lean-build.lock");
    let mut builds = Builds {
        dir,
        lock: &lock,
        template,
        commands,
        sessions: Vec::new(),
    };
    match builds.exercise(selected) {
        Ok(()) => (),
        Err(Problem::Failure(message)) => report.failure = Some(message),
        Err(Problem::Error(error)) => report.errors.push(error),
    }
    for child in builds.sessions.iter_mut().rev() {
        if let Err(error) = child.cleanup() {
            report.errors.push(error);
        }
    }
}
