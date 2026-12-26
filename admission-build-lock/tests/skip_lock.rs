//! Replace each Make process at its command boundary. File locks are real.
use super::*;
use std::fs::File;
use std::io::Cursor;

const SKIP: &str = "test_skip_lock_runs_while_another_build_holds_lock_without_releasing_it";
const ENTRY: &[u8] = b"producer entered\n";
const QUEUE: &[u8] =
    b"lean-cache-run: waiting for another Lean build to finish\nproducer entered\n";

type Events = Rc<RefCell<Vec<(usize, &'static str)>>>;
type Lock = Rc<RefCell<Option<File>>>;

struct Make {
    index: usize,
    status: i32,
    release: Option<usize>,
    lock: Lock,
    kill: Result<(), i32>,
    events: Events,
}

impl Leader for Make {
    fn wait(&mut self) -> io::Result<i32> {
        self.events.borrow_mut().push((self.index, "wait"));
        if self.release == Some(self.index)
            && let Some(file) = self.lock.borrow_mut().take()
        {
            // An unrelated test may have forked with a duplicate descriptor.
            file.unlock()?;
        }
        Ok(self.status)
    }

    fn kill_group(&self, signal: i32) -> Result<(), i32> {
        assert_eq!(signal, libc::SIGKILL);
        self.events.borrow_mut().push((self.index, "kill"));
        self.kill
    }
}

struct Reply(usize, Events, Option<io::PipeWriter>);
impl Write for Reply {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        assert_eq!(data, b"0\n");
        self.1.borrow_mut().push((self.0, "write"));
        if let Some(pipe) = &mut self.2 {
            return pipe.write(data);
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.1.borrow_mut().push((self.0, "flush"));
        Ok(())
    }
}

struct Builds {
    setup: Double,
    events: Events,
    lock: Lock,
    count: usize,
    release: Option<usize>,
    missing: Option<usize>,
    closed: Option<usize>,
    lines: [&'static [u8]; 3],
    statuses: [i32; 3],
    kills: [Result<(), i32>; 3],
}

impl Default for Builds {
    fn default() -> Self {
        Self {
            setup: Double::default(),
            events: Events::default(),
            lock: Lock::default(),
            count: 0,
            release: Some(0),
            missing: None,
            closed: None,
            lines: [ENTRY, ENTRY, QUEUE],
            statuses: [0; 3],
            kills: [Err(libc::ESRCH); 3],
        }
    }
}

impl Commands for Builds {
    type Leader = Make;
    type Input = Reply;
    type Output = Cursor<&'static [u8]>;

    fn capture(&mut self, command: &mut Command) -> io::Result<std::process::Output> {
        self.setup.capture(command)
    }

    fn start(&mut self, cmd: Command) -> io::Result<Session<Make, Reply, Self::Output>> {
        let i = self.count;
        assert_eq!(self.setup.git.len(), 5);
        assert_eq!(cmd.get_program(), "make");
        let mut expected = vec![
            "--no-print-directory",
            "-s",
            "-o",
            "install-tools",
            "lean",
            "LEAN_TARGETS=D5.Probe",
        ];
        if i != 0 {
            expected.push(if i == 1 {
                "LEAN_SKIP_LOCK=1"
            } else {
                "LEAN_SKIP_LOCK=0"
            });
        }
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), expected);
        assert_eq!(
            cmd.get_current_dir().unwrap(),
            self.setup
                .dir
                .join(["main checkout", "worktree one", "worktree two"][i])
        );
        let env = cmd.get_envs().collect::<HashMap<_, _>>();
        for key in [
            "MAKEFLAGS",
            "MFLAGS",
            "MAKELEVEL",
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "LEAN_SKIP_LOCK",
        ] {
            assert_eq!(env[OsStr::new(key)], None);
        }
        assert_eq!(env[OsStr::new("FULL_BUILD")].unwrap(), "1");
        assert_eq!(
            env[OsStr::new("TRURETURING_REG_CONFIG_DIR")].unwrap(),
            self.setup.dir.join("reg-interface")
        );
        if self.missing == Some(i) {
            return Err(io::Error::from_raw_os_error(libc::ENOENT));
        }
        if i == 0 {
            let git = self.setup.dir.join("main checkout/.git");
            fs::create_dir(&git)?;
            let file = File::create(git.join("stratalint-lean-build.lock"))?;
            file.try_lock().unwrap();
            self.lock.replace(Some(file));
        }
        self.count += 1;
        self.events.borrow_mut().push((i, "start"));
        let closed = if self.closed == Some(i) {
            let (reader, writer) = io::pipe()?;
            drop(reader);
            Some(writer)
        } else {
            None
        };
        Ok(Session::new(
            Make {
                index: i,
                status: self.statuses[i],
                release: self.release,
                lock: self.lock.clone(),
                kill: self.kills[i],
                events: self.events.clone(),
            },
            Reply(i, self.events.clone(), closed),
            Cursor::new(self.lines[i]),
        ))
    }
}

impl Builds {
    fn exercise(&mut self, expected: u8) -> String {
        let repo = checkout(true);
        let mut output = Vec::new();
        let code = run(args(repo.path(), SKIP), self, &mut output);
        let text = String::from_utf8(output).unwrap();
        assert_eq!(code, expected, "{text}");
        assert!(
            text.starts_with(&format!(
                "{SKIP} (lean_build_lock_contract.LeanBuildLockTests.{SKIP}) ... "
            )),
            "{text}"
        );
        let scratch = self.setup.dir.file_name().unwrap().to_str().unwrap();
        assert_eq!(scratch.strip_prefix("lean-build-lock-").unwrap().len(), 8);
        assert!(!self.setup.dir.exists());
        text
    }
}

#[test]
fn bypass_finishes_while_the_holder_keeps_the_common_lock() {
    let mut builds = Builds::default();
    builds.lines[1] = b"producer entered\r\n";
    assert!(builds.exercise(0).ends_with("\nOK\n"));
    assert_eq!(
        *builds.events.borrow(),
        [
            (0, "start"),
            (1, "start"),
            (2, "start"),
            (1, "write"),
            (1, "flush"),
            (1, "wait"),
            (0, "write"),
            (0, "flush"),
            (0, "wait"),
            (2, "write"),
            (2, "flush"),
            (2, "wait"),
            (2, "kill"),
            (2, "wait"),
            (1, "kill"),
            (1, "wait"),
            (0, "kill"),
            (0, "wait")
        ]
    );
}

#[test]
fn both_lock_probes_observe_the_actual_file() {
    let mut early = Builds {
        release: Some(1),
        ..Builds::default()
    };
    assert!(
        early
            .exercise(1)
            .contains("AssertionError: BlockingIOError not raised")
    );
    assert!(!early.events.borrow().contains(&(0, "write")));
    let mut late = Builds {
        release: None,
        ..Builds::default()
    };
    assert!(late.exercise(1).contains("BlockingIOError: [Errno "));
    assert!(late.events.borrow().contains(&(2, "write")));
}

#[test]
fn each_start_and_wait_failure_stops_the_body_and_cleans_up_in_reverse() {
    for i in 0..3 {
        let mut builds = Builds {
            missing: Some(i),
            ..Builds::default()
        };
        let result = builds.exercise(1);
        assert!(result.contains("FileNotFoundError: [Errno 2]"));
        assert!(result.contains(": 'make'\n"));
        assert_eq!(builds.count, i);
        assert_eq!(
            builds
                .events
                .borrow()
                .iter()
                .filter(|e| e.1 == "kill")
                .map(|e| e.0)
                .collect::<Vec<_>>(),
            (0..i).rev().collect::<Vec<_>>()
        );

        let mut builds = Builds::default();
        builds.statuses[i] = 23;
        assert!(builds.exercise(1).contains("AssertionError: 0 != 23"));
        let events = builds.events.borrow();
        assert_eq!(
            events.iter().filter(|e| e.1 == "write").count(),
            [2, 1, 3][i]
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| e.1 == "kill")
                .map(|e| e.0)
                .collect::<Vec<_>>(),
            [2, 1, 0]
        );
    }
}

#[test]
fn unexpected_lines_and_premature_eof_do_not_advance_the_protocol() {
    for (i, line, starts, writes) in [
        (
            0,
            b"make: *** [Makefile:328: lean] Error 1\n" as &[u8],
            1,
            0,
        ),
        (1, b"producer entered", 2, 0),
        (2, ENTRY, 3, 0),
        (
            2,
            b"lean-cache-run: waiting for another Lean build to finish\n",
            3,
            2,
        ),
    ] {
        let mut b = Builds::default();
        b.lines[i] = line;
        let text = b.exercise(1);
        assert!(text.contains("AssertionError: "));
        if i == 0 {
            assert!(
                text.contains("- producer entered\n+ make: *** [Makefile:328: lean] Error 1\n")
            );
        }
        assert_eq!(b.count, starts);
        assert_eq!(
            b.events.borrow().iter().filter(|e| e.1 == "write").count(),
            writes
        );
    }
}

#[test]
fn each_broken_phase_pipe_reports_the_flush_and_the_chained_close_in_order() {
    let _guard = FORK_GUARD.lock().unwrap();
    for i in 0..3 {
        let mut builds = Builds {
            closed: Some(i),
            ..Builds::default()
        };
        let text = builds.exercise(1);
        let broken = "BrokenPipeError: [Errno 32] Broken pipe";
        assert_eq!(text.matches(broken).count(), 3, "{text}");
        assert!(text.contains(&format!(
            "{broken}\n\nDuring handling of the above exception, another exception occurred:\n\n{broken}\n"
        )));
        assert_eq!(text.matches("\nERROR: ").count(), 2);
        assert!(text.ends_with("FAILED (errors=2)\n"));
        let events = builds.events.borrow();
        let steps: Vec<_> = events.iter().filter(|e| e.0 == i).map(|e| e.1).collect();
        assert_eq!(steps, ["start", "write", "kill", "wait", "write", "write"]);
        assert_eq!(
            events
                .iter()
                .filter(|e| e.1 == "kill")
                .map(|e| e.0)
                .collect::<Vec<_>>(),
            [2, 1, 0]
        );
        assert_eq!(
            events.iter().filter(|e| e.1 == "flush").count(),
            [1, 0, 2][i]
        );
    }
}

#[test]
fn a_denied_kill_prevents_the_close_attempt_for_that_session() {
    let _guard = FORK_GUARD.lock().unwrap();
    let mut builds = Builds {
        closed: Some(1),
        ..Builds::default()
    };
    builds.kills[1] = Err(libc::EPERM);
    let text = builds.exercise(1);
    assert!(text.ends_with("FAILED (errors=2)\n"));
    assert_eq!(text.matches("BrokenPipeError:").count(), 1);
    assert!(text.find("BrokenPipeError:").unwrap() < text.find("PermissionError:").unwrap());
    assert_eq!(
        builds
            .events
            .borrow()
            .iter()
            .filter(|e| **e == (1, "write"))
            .count(),
        1
    );
}

#[test]
fn close_only_retries_unsent_bytes_and_can_succeed() {
    struct Partial(usize);
    impl Write for Partial {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 => {
                    assert_eq!(bytes, b"0\n");
                    Ok(1)
                }
                2 => {
                    assert_eq!(bytes, b"\n");
                    Err(io::Error::from_raw_os_error(libc::EPIPE))
                }
                3 => {
                    assert_eq!(bytes, b"\n");
                    Ok(1)
                }
                _ => panic!("replayed a completed reply"),
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Partial(0);
    let group = Group {
        trace: Trace::default(),
        status: 0,
        kill: Ok(()),
        wait_error: false,
    };
    let mut session = Session::new(group, &mut writer, io::empty());
    assert_eq!(
        session.finish_phase().unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    session.cleanup().unwrap();
    drop(session);
    assert_eq!(writer.0, 3);
}

#[test]
fn interactive_broken_pipes_are_errors_and_cleanup_continues_after_denial() {
    let _guard = FORK_GUARD.lock().unwrap();
    let mut b = Builds {
        closed: Some(1),
        ..Builds::default()
    };
    b.kills[2] = Err(libc::EPERM);
    let text = b.exercise(1);
    assert!(text.ends_with("FAILED (errors=3)\n"));
    let denied = text.find("PermissionError:").unwrap();
    assert!(text.find("BrokenPipeError:").unwrap() < denied);
    assert!(text.rfind("BrokenPipeError:").unwrap() > denied);
    assert!(b.events.borrow().ends_with(&[
        (2, "kill"),
        (1, "kill"),
        (1, "wait"),
        (1, "write"),
        (1, "write"),
        (0, "kill"),
        (0, "wait")
    ]));
    let mut b = Builds::default();
    b.kills[1] = Err(libc::EPERM);
    b.lines[2] = b"\xff\n";
    let text = b.exercise(1);
    assert!(text.contains("UnicodeDecodeError:"));
    assert!(text.contains("PermissionError:"));
    assert!(text.contains("FAILED (errors=2)"));
}

#[test]
fn decoding_checks_the_whole_chunk_before_returning_a_line() {
    let mut builds = Builds::default();
    builds.lines[0] = b"producer entered\n\xff";
    let text = builds.exercise(1);
    assert!(text.contains("UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 17: invalid start byte"));
    assert_eq!(builds.count, 1);
}

#[test]
fn a_malformed_or_short_acknowledgement_retains_the_line_difference() {
    for (line, difference) in [
        (b"producer entered" as &[u8], "\n  producer entered\n- \n"),
        (
            b"Producer entereD\n",
            "\n- producer entered\n? ^              ^\n+ Producer entereD\n? ^              ^\n",
        ),
        (
            b"Producer entereD",
            "\n- producer entered\n? ^              ^\n+ Producer entereD\n? ^              ^\n- \n",
        ),
        (b"bad", "\n+ bad\n- producer entered\n- \n"),
        (
            b"prod!ucer entred\n",
            "\n- producer entered\n?             -\n+ prod!ucer entred\n?     +\n",
        ),
        (
            b"prod\tucer enteRed\n",
            "\n- producer entered\n?              ^\n+ prod\tucer enteRed\n?     +         ^\n",
        ),
        (
            b"pRoduceR enTereD\n",
            "\n- producer entered\n?  ^     ^   ^   ^\n+ pRoduceR enTereD\n?  ^     ^   ^   ^\n",
        ),
        (
            b"pRoducER enTereD\n",
            "\n- producer entered\n+ pRoducER enTereD\n",
        ),
        (
            b"producer entereD\n",
            "\n- producer entered\n?                ^\n+ producer entereD\n?                ^\n",
        ),
        (
            b"producer entered late\n",
            "\n- producer entered\n+ producer entered late\n?                 +++++\n",
        ),
    ] {
        let mut builds = Builds::default();
        builds.lines[0] = line;
        let text = builds.exercise(1);
        assert!(text.contains(difference), "{text}");
    }
}

#[test]
fn the_waiting_line_marks_separate_changes_around_matching_words() {
    let mut builds = Builds::default();
    builds.lines[2] = b"lean-cache-run: Waiting for another Lean buIld to finisH\n";
    let text = builds.exercise(1);
    assert_eq!(
        text.matches("\n?                 ^                          ^           ^\n")
            .count(),
        2,
        "{text}"
    );
}

#[test]
fn a_probe_error_is_never_evidence_that_another_build_holds_the_lock() {
    use crate::policy::{Probe, probe};
    for held in [true, false] {
        for errno in [libc::EACCES, libc::EPERM, libc::EIO] {
            assert_eq!(
                probe(
                    held,
                    Some(errno),
                    libc::EAGAIN,
                    libc::EALREADY,
                    libc::EINPROGRESS
                ),
                Probe::Error
            );
        }
    }
}

#[test]
fn the_waiter_keeps_read_ahead_across_split_utf8_and_newlines() {
    let fake = Double::default();
    let output = (&b"first\r"[..])
        .chain(&b"\nsecond\rthird\n\xc3"[..])
        .chain(&b"\xa9"[..]);
    let leader = Group {
        trace: fake.trace.clone(),
        status: 0,
        kill: Err(libc::ESRCH),
        wait_error: false,
    };
    let mut session = Session::new(leader, io::sink(), output);
    for expected in ["first\n", "second\n", "third\n", "é", ""] {
        assert_eq!(session.line().unwrap(), expected);
    }
}

#[test]
fn group_refusal_still_fails_after_all_protocol_checks_pass() {
    let mut b = Builds::default();
    b.kills[2] = Err(libc::EPERM);
    let text = b.exercise(1);
    assert!(text.contains("PermissionError: [Errno "));
    assert!(text.contains("FAILED (errors=1)"));
    assert!(b.events.borrow().ends_with(&[
        (2, "kill"),
        (1, "kill"),
        (1, "wait"),
        (0, "kill"),
        (0, "wait")
    ]));
}
