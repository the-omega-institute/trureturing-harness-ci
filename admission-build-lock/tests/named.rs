//! Independent command and stream scripts. Only the advisory file lock is real.
use super::*;
use std::collections::VecDeque;
use std::fs::File;

const PHASES: &str = "test_main_and_linked_worktrees_wait_across_all_build_phases";
const FAILURE: &str = "test_failed_build_preserves_status_and_releases_waiter";
const TERM: &str = "test_terminated_build_releases_waiter";
const CANCEL: &str = "test_cancelled_waiter_leaves_holder_and_next_waiter_intact";
const OTHER: &str = "test_unrelated_repositories_build_independently";
const BYPASS: &str = "test_skip_lock_does_not_block_other_builds_during_any_package_phase";
const MAIN: &str = "main checkout";
const A: &str = "worktree one";
const B: &str = "worktree two";
const PROBE: &str = "LEAN_TARGETS=D5.Probe";
const FULL: &str = "LEAN_TARGETS=";
const ENTRY: &[u8] = b"producer entered\n";
const QUEUE: &[u8] = b"lean-cache-run: waiting for another Lean build to finish\n";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Event {
    Make(&'static str, &'static str),
    Bash,
    Skip,
    Line(usize, &'static [u8]),
    ReadError(usize, i32),
    Write(usize, &'static [u8]),
    Flush(usize),
    Wait(usize, i32),
    Terminate(usize, Result<(), i32>),
    Clean(usize),
    Acquire,
    Release,
}
use Event::*;

#[derive(Default)]
struct Script {
    events: VecDeque<Event>,
    lock: Option<File>,
    path: PathBuf,
}

impl Script {
    fn next(&mut self) -> Event {
        loop {
            match self.events.pop_front().expect("unexpected operation") {
                Acquire => {
                    assert!(self.lock.is_none());
                    let file = File::create(&self.path).unwrap();
                    file.try_lock().unwrap();
                    self.lock = Some(file);
                }
                Release => self.lock.take().unwrap().unlock().unwrap(),
                event => return event,
            }
        }
    }
}

#[derive(Clone)]
struct Child(usize, Rc<RefCell<Script>>);

impl Child {
    fn next(&self) -> Event {
        self.1.borrow_mut().next()
    }
}

impl Read for Child {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let (i, bytes) = match self.next() {
            Line(i, bytes) => (i, bytes),
            ReadError(i, errno) => {
                assert_eq!(i, self.0);
                return Err(io::Error::from_raw_os_error(errno));
            }
            event => panic!("unexpected read before {event:?}"),
        };
        assert_eq!(i, self.0);
        buf[..bytes.len()].copy_from_slice(bytes);
        Ok(bytes.len())
    }
}

impl io::Write for Child {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let next = self.next();
        let Write(i, expected) = next else {
            panic!("unexpected reply to child {} before {next:?}", self.0)
        };
        assert_eq!(i, self.0);
        assert_eq!(bytes, expected);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        assert_eq!(self.next(), Flush(self.0));
        Ok(())
    }
}

impl Leader for Child {
    fn wait(&mut self) -> io::Result<i32> {
        let Wait(i, status) = self.next() else {
            panic!("unexpected wait")
        };
        assert_eq!(i, self.0);
        Ok(status)
    }
    fn kill_group(&self, signal: i32) -> Result<(), i32> {
        match self.next() {
            Terminate(i, result) => {
                assert_eq!((i, signal), (self.0, libc::SIGTERM));
                result
            }
            Clean(i) => {
                assert_eq!((i, signal), (self.0, libc::SIGKILL));
                Err(libc::ESRCH)
            }
            other => panic!("unexpected group signal {signal} before {other:?}"),
        }
    }
}

#[derive(Default)]
struct CommandsMock {
    git: Double,
    script: Rc<RefCell<Script>>,
    starts: usize,
    separate: bool,
}

impl Commands for CommandsMock {
    type Leader = Child;
    type Input = Child;
    type Output = Child;
    fn capture(&mut self, cmd: &mut Command) -> io::Result<std::process::Output> {
        if self.git.git.len() < 5 {
            return self.git.capture(cmd);
        }
        assert_eq!(cmd.get_program(), "git");
        let root = self.git.dir.join("other repository");
        let args = cmd.get_args().collect::<Vec<_>>();
        assert_eq!(args[0], "-C");
        assert_eq!(args[1], root);
        assert_eq!(args[2..], ["init", "--quiet"]);
        check_sources(&root);
        assert!(!self.separate && self.starts == 0);
        self.separate = true;
        Ok(captured(0))
    }
    fn start(&mut self, cmd: Command) -> io::Result<Session<Child, Child, Child>> {
        assert_eq!(self.git.git.len(), 5);
        if self.starts == 0 {
            let git = self.git.dir.join("main checkout/.git");
            fs::create_dir(&git)?;
            self.script.borrow_mut().path = git.join("stratalint-lean-build.lock");
        }
        let event = self.script.borrow_mut().next();
        let cwd = cmd.get_current_dir().unwrap();
        let args = cmd.get_args().collect::<Vec<_>>();
        if event == Bash {
            assert_eq!(cmd.get_program(), "bash");
            assert_eq!(cwd, self.git.dir.join(A));
            assert_eq!(args, [WRAPPER, "--build"]);
        } else {
            let (root, target) = match event {
                Make(root, target) => (root, target),
                Skip => (MAIN, FULL),
                _ => panic!("unexpected start before {event:?}"),
            };
            assert_eq!(cmd.get_program(), "make");
            let mut expected = vec![
                "--no-print-directory",
                "-s",
                "-o",
                "install-tools",
                "lean",
                target,
            ];
            if event == Skip {
                expected.push("LEAN_SKIP_LOCK=1");
            }
            assert_eq!(args, expected);
            assert_eq!(cwd, self.git.dir.join(root));
        }
        let env = cmd.get_envs().collect::<HashMap<_, _>>();
        assert_eq!(env[OsStr::new("FULL_BUILD")].unwrap(), "1");
        assert_eq!(env[OsStr::new("LEAN_SKIP_LOCK")], None);
        assert_eq!(env[OsStr::new("GIT_DIR")], None);
        let child = Child(self.starts, self.script.clone());
        self.starts += 1;
        Ok(Session::new(child.clone(), child.clone(), child))
    }
}

fn check(name: &str, events: &[Event], verdict: &str) {
    let mut mock = CommandsMock::default();
    let count = events
        .iter()
        .filter(|e| matches!(e, Make(..) | Bash | Skip))
        .count();
    let cleanup = (0..count).rev().flat_map(|i| [Clean(i), Wait(i, 0)]);
    mock.script
        .borrow_mut()
        .events
        .extend(events.iter().copied().chain(cleanup));
    let mut err = Vec::new();
    let repo = checkout(true);
    let code = run(args(repo.path(), name), &mut mock, &mut err);
    let text = String::from_utf8(err).unwrap();
    assert_eq!(code, u8::from(verdict != "OK\n"), "{text}");
    assert!(text.contains(verdict), "{text}");
    assert!(text.starts_with(&format!(
        "{name} (lean_build_lock_contract.LeanBuildLockTests.{name}) ... "
    )));
    assert!(mock.script.borrow().events.is_empty(), "{text}");
    assert_eq!(mock.separate, name == OTHER);
    assert!(!mock.git.dir.exists());
}

fn finish(i: usize) -> [Event; 3] {
    [Write(i, b"0\n"), Flush(i), Wait(i, 0)]
}

#[test]
fn four_two_and_one_phases_handoff_in_order() {
    let mut script = vec![
        Make(MAIN, FULL),
        Acquire,
        Line(0, ENTRY),
        Make(A, "LEAN_TARGETS=D5.Probe Reg.Probe"),
        Line(1, QUEUE),
    ];
    for _ in 0..3 {
        script.extend([Write(0, b"0\n"), Flush(0), Line(0, ENTRY)]);
    }
    script.extend(finish(0));
    script.extend([
        Line(1, ENTRY),
        Make(B, PROBE),
        Line(2, QUEUE),
        Write(1, b"0\n"),
        Flush(1),
        Line(1, ENTRY),
    ]);
    script.extend(finish(1));
    script.push(Line(2, ENTRY));
    script.extend(finish(2));
    script.insert(script.len() - 1, Release);
    check(PHASES, &script, "OK\n");
    for (idx, event) in script.iter().enumerate() {
        if matches!(event, Line(_, ENTRY)) {
            let mut prefix = script[..idx].to_vec();
            if idx == 2 {
                prefix.pop();
            } else {
                prefix.push(Release);
            }
            prefix.push(*event);
            if idx == 2 {
                prefix.extend([Make(A, "LEAN_TARGETS=D5.Probe Reg.Probe"), Line(1, QUEUE)]);
            }
            if matches!(event, Line(1, _)) && script[idx + 1] == Make(B, PROBE) {
                prefix.extend([Make(B, PROBE), Line(2, QUEUE)]);
            }
            check(PHASES, &prefix, "BlockingIOError not raised");
        }
    }
}

#[test]
fn failed_wrapper_requires_23_and_no_unread_output_before_the_waiter() {
    let mut script = vec![
        Bash,
        Line(0, ENTRY),
        Make(MAIN, PROBE),
        Line(1, QUEUE),
        Write(0, b"23\n"),
        Flush(0),
    ];
    for status in [0, 1, -23] {
        let mut bad = script.clone();
        bad.push(Wait(0, status));
        check(FAILURE, &bad, &format!("23 != {status}"));
    }
    script.push(Wait(0, 23));
    let mut bad = script.clone();
    bad.extend([Line(0, b"bad\nmore"), Line(0, b"")]);
    check(FAILURE, &bad, "'' != 'bad\\nmore'\n+ bad\n+ more\n");
    let mut ahead = script.clone();
    ahead[1] = Line(0, b"producer entered\nextra\n");
    ahead.push(Line(0, b""));
    check(FAILURE, &ahead, "'' != 'extra\\n'\n+ extra\n");
    let mut invalid = script.clone();
    invalid.extend([Line(0, b"\xff"), Line(0, b"")]);
    check(
        FAILURE,
        &invalid,
        "UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 0",
    );
    let mut partial = script.clone();
    partial[1] = Line(0, b"producer entered\r\n\xc3");
    partial.extend([Line(0, b"\xa9\r\nend"), Line(0, b"")]);
    check(FAILURE, &partial, "'' != 'é\\nend'\n+ é\n+ end\n");
    script.extend([Line(0, b""), Line(1, ENTRY)]);
    script.extend(finish(1));
    check(FAILURE, &script, "OK\n");
}

#[test]
fn termination_targets_the_named_group_and_never_accepts_a_zero_wait() {
    for (case, i) in [(TERM, 0), (CANCEL, 1)] {
        let start = [
            Make(MAIN, PROBE),
            Acquire,
            Line(0, ENTRY),
            Make(A, PROBE),
            Line(1, QUEUE),
        ];
        for errno in [libc::ESRCH, libc::EPERM] {
            let mut denied = start.to_vec();
            denied.push(Terminate(i, Err(errno)));
            check(case, &denied, &format!("[Errno {errno}]"));
        }
        let mut zero = start.to_vec();
        zero.extend([Terminate(i, Ok(())), Wait(i, 0)]);
        check(case, &zero, "0 == 0");
        for status in [-libc::SIGTERM, 143, 1] {
            let mut script = start.to_vec();
            script.extend([Terminate(i, Ok(())), Wait(i, status)]);
            if i == 1 {
                let mut released = script.clone();
                released.insert(released.len() - 1, Release);
                check(case, &released, "BlockingIOError not raised");
                script.extend([Make(B, PROBE), Line(2, QUEUE)]);
                script.extend(finish(0));
            }
            script.push(Line(i + 1, ENTRY));
            script.extend(finish(i + 1));
            check(case, &script, "BlockingIOError: [Errno ");
            script.insert(script.len() - 1, Release);
            check(case, &script, "OK\n");
        }
    }
}

#[test]
fn unrelated_git_checkout_enters_before_either_reply() {
    let mut script = vec![
        Make(MAIN, PROBE),
        Line(0, ENTRY),
        Make("other repository", PROBE),
        Line(1, ENTRY),
    ];
    script.extend(finish(0));
    script.extend(finish(1));
    check(OTHER, &script, "OK\n");
    script.truncate(3);
    script.push(Line(1, QUEUE));
    check(OTHER, &script, "AssertionError:");
}

#[test]
fn pending_bytes_after_an_entry_do_not_prevent_the_other_checkout_from_starting() {
    for first in [
        &b"producer entered\n\xed\xa0"[..],
        b"producer entered\n\xed\xbf",
        b"producer entered\n\xed\x9f",
        b"producer entered\n\xf0\x9f\x92",
    ] {
        let mut script = vec![
            Make(MAIN, PROBE),
            Line(0, first),
            Make("other repository", PROBE),
            Line(1, ENTRY),
        ];
        script.extend(finish(0));
        script.extend(finish(1));
        check(OTHER, &script, "OK\n");
    }
}

#[test]
fn status_precedes_final_decoding_of_the_failed_builds_pending_tail() {
    let mut script = vec![
        Bash,
        Line(0, b"producer entered\n\xed\xa0"),
        Make(MAIN, PROBE),
        Line(1, QUEUE),
        Write(0, b"23\n"),
        Flush(0),
        Wait(0, 1),
    ];
    check(FAILURE, &script, "AssertionError: 23 != 1");
    *script.last_mut().unwrap() = Wait(0, 23);
    for last in [&b""[..], b"\x80", b"X"] {
        let mut tail = script.clone();
        if !last.is_empty() {
            tail.push(Line(0, last));
        }
        tail.push(Line(0, b""));
        check(
            FAILURE,
            &tail,
            "byte 0xed in position 0: invalid continuation byte",
        );
    }
    script.push(ReadError(0, libc::EIO));
    check(FAILURE, &script, "OSError: [Errno 5]");
}

#[test]
fn the_first_bad_byte_or_read_failure_stops_before_a_second_launch() {
    for (line, detail) in [
        (
            &b"producer entered\n\xed\xa0\x80"[..],
            "byte 0xed in position 17: invalid continuation byte",
        ),
        (
            b"producer entered\n\xed\xbf!",
            "byte 0xed in position 17: invalid continuation byte",
        ),
        (
            b"producer entered\n\xed\xc0",
            "byte 0xed in position 17: invalid continuation byte",
        ),
        (
            b"producer entered\n\xff\xed\xa0",
            "byte 0xff in position 17: invalid start byte",
        ),
        (
            b"producer entered\n\xe0\x80",
            "byte 0xe0 in position 17: invalid continuation byte",
        ),
        (
            b"producer entered\n\xf4\x90",
            "byte 0xf4 in position 17: invalid continuation byte",
        ),
    ] {
        check(FAILURE, &[Bash, Line(0, line)], detail);
        check(OTHER, &[Make(MAIN, PROBE), Line(0, line)], detail);
    }
    check(
        OTHER,
        &[Make(MAIN, PROBE), ReadError(0, libc::EIO)],
        "OSError: [Errno 5]",
    );
    check(
        FAILURE,
        &[
            Bash,
            Line(0, b"producer entered\xed"),
            Line(0, b"\xa0"),
            ReadError(0, libc::EIO),
        ],
        "OSError: [Errno 5]",
    );
}

#[test]
fn all_ed_second_bytes_have_the_original_incremental_and_final_boundaries() {
    for second in 0..=u8::MAX {
        let data = [ENTRY, &[0xed, second]].concat();
        let group = Group {
            trace: Trace::default(),
            status: 0,
            kill: Ok(()),
            wait_error: false,
        };
        let mut session = Session::new(group, io::sink(), data.as_slice());
        if (0x80..=0xbf).contains(&second) {
            assert_eq!(session.line().unwrap().as_bytes(), ENTRY);
            let error = session.line().unwrap_err().to_string();
            let detail = if second < 0xa0 {
                "bytes in position 0-1: unexpected end of data"
            } else {
                "byte 0xed in position 0: invalid continuation byte"
            };
            assert!(error.ends_with(detail), "{second:02x} {error}");
        } else {
            let error = session.line().unwrap_err().to_string();
            assert!(
                error.ends_with("byte 0xed in position 17: invalid continuation byte"),
                "{second:02x} {error}"
            );
        }
    }
}

#[test]
fn split_reads_preserve_complete_lines_and_reject_the_pending_pair_at_the_next_byte() {
    for suffix in [&b"\x80"[..], b"", b"X"] {
        let group = Group {
            trace: Trace::default(),
            status: 0,
            kill: Ok(()),
            wait_error: false,
        };
        let input = (&b"first\nsecond\n\xed"[..])
            .chain(&b"\xa0"[..])
            .chain(suffix);
        let mut session = Session::new(group, io::sink(), input);
        assert_eq!(session.line().unwrap(), "first\n");
        assert_eq!(session.line().unwrap(), "second\n");
        assert!(
            session
                .line()
                .unwrap_err()
                .to_string()
                .ends_with("byte 0xed in position 0: invalid continuation byte")
        );
    }
    let group = Group {
        trace: Trace::default(),
        status: 0,
        kill: Ok(()),
        wait_error: false,
    };
    let input = (&b"first\n\xed"[..])
        .chain(&b"\x9f"[..])
        .chain(&b"\xbf\n"[..]);
    let mut session = Session::new(group, io::sink(), input);
    assert_eq!(session.line().unwrap(), "first\n");
    assert_eq!(session.line().unwrap(), "\u{d7ff}\n");
}

#[test]
fn bypass_leaves_the_lock_free_before_every_package_phase() {
    // A concurrent fork can keep the successful free probe's descriptor
    // alive until exec, across the next acquisition in this same test.
    let _guard = FORK_GUARD.lock().unwrap();
    check(
        BYPASS,
        &[Skip, Acquire, Line(0, ENTRY)],
        "BlockingIOError: [Errno ",
    );
    check(
        BYPASS,
        &[Skip, Line(0, ENTRY), Make(A, PROBE), Line(1, ENTRY)],
        "BlockingIOError not raised",
    );
    let mut script = vec![
        Skip,
        Line(0, ENTRY),
        Make(A, PROBE),
        Acquire,
        Line(1, ENTRY),
    ];
    script.extend(finish(1));
    check(BYPASS, &script, "BlockingIOError: [Errno ");
    script.insert(script.len() - 1, Release);
    for _ in 0..3 {
        script.extend([Write(0, b"0\n"), Flush(0), Line(0, ENTRY)]);
        let mut locked = script.clone();
        locked.insert(locked.len() - 1, Acquire);
        check(BYPASS, &locked, "BlockingIOError: [Errno ");
    }
    script.extend(finish(0));
    check(BYPASS, &script, "OK\n");
}

#[test]
fn reader_and_suite_fail_each_selected_setup_once_without_starting_builds() {
    let repo = checkout(true);
    let argv = args(
        repo.path(),
        "test_linked_reader_materializes_pinned_sources_with_offline_origin",
    );
    for (n, count) in [(5, 1), (3, 9)] {
        let mut mock = Double {
            setup_error: true,
            ..Double::default()
        };
        let mut out = Vec::new();
        assert_eq!(run(argv[..n].to_vec(), &mut mock, &mut out), 1);
        assert_eq!(mock.git.len(), count);
        assert!(mock.trace.borrow().is_empty());
        let text = String::from_utf8(out).unwrap();
        assert_eq!(
            text.matches("subprocess.CalledProcessError:").count(),
            count
        );
        assert!(text.ends_with(&format!("FAILED (errors={count})\n")));
    }
}

#[test]
fn a_short_phase_or_bad_status_never_consumes_the_next_entry() {
    let mut start = vec![
        Make(MAIN, FULL),
        Acquire,
        Line(0, ENTRY),
        Make(A, "LEAN_TARGETS=D5.Probe Reg.Probe"),
        Line(1, QUEUE),
    ];
    for _ in 0..3 {
        start.extend([Write(0, b"0\n"), Flush(0)]);
        for line in [b"" as &[u8], b"producer entered", QUEUE] {
            let mut short = start.clone();
            short.push(Line(0, line));
            if !line.is_empty() && !line.ends_with(b"\n") {
                short.push(Line(0, b""));
            }
            check(PHASES, &short, "AssertionError:");
        }
        start.push(Line(0, ENTRY));
    }
    start.extend([Write(0, b"0\n"), Flush(0), Wait(0, 23)]);
    check(PHASES, &start, "AssertionError: 0 != 23");
}
