use super::*;
use crate::fixture::{ADAPTER, PROFILE, WRAPPER};
use crate::process::{Commands, Leader, Session};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus};
use std::rc::Rc;

// Until exec closes inherited descriptors, a concurrent fork can hold a
// pipe reader open or leave an executable busy with a writable descriptor.
// Isolate only tests that fork or require the last pipe reader to close.
static FORK_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

type Trace = Rc<RefCell<Vec<&'static str>>>;

struct Group {
    trace: Trace,
    status: i32,
    kill: Result<(), i32>,
    wait_error: bool,
}

impl Leader for Group {
    fn wait(&mut self) -> io::Result<i32> {
        self.trace.borrow_mut().push("wait");
        if std::mem::take(&mut self.wait_error) {
            Err(io::Error::from_raw_os_error(libc::ECHILD))
        } else {
            Ok(self.status)
        }
    }

    fn kill_group(&self, signal: i32) -> Result<(), i32> {
        assert_eq!(signal, libc::SIGKILL);
        self.trace.borrow_mut().push("killpg");
        self.kill
    }
}

struct Input(Trace, Option<i32>);
impl Write for Input {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        assert_eq!(bytes, b"0\n");
        self.0.borrow_mut().push("write");
        match self.1 {
            Some(errno) => Err(io::Error::from_raw_os_error(errno)),
            None => Ok(bytes.len()),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.borrow_mut().push("flush");
        Ok(())
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        self.0.borrow_mut().push("stdin.close");
    }
}

struct Output(Trace, &'static [u8], bool);
impl Read for Output {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.2 {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        self.1.read(buf)
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.0.borrow_mut().push("stdout.close");
    }
}

struct Double {
    trace: Trace,
    status: i32,
    output: &'static [u8],
    kill: Result<(), i32>,
    write_error: Option<i32>,
    read_error: bool,
    wait_error: bool,
    setup_error: bool,
    git_signal: Option<i32>,
    missing_git: bool,
    spawn_error: bool,
    git: Vec<Vec<OsString>>,
    dir: PathBuf,
}

impl Default for Double {
    fn default() -> Self {
        Self {
            trace: Trace::default(),
            status: 128,
            output: b"fatal: not a git repository\n",
            kill: Err(libc::ESRCH),
            write_error: None,
            read_error: false,
            wait_error: false,
            setup_error: false,
            git_signal: None,
            missing_git: false,
            spawn_error: false,
            git: Vec::new(),
            dir: PathBuf::new(),
        }
    }
}

impl Double {
    fn session(&self) -> Session<Group, Input, Output> {
        Session::new(
            Group {
                trace: self.trace.clone(),
                status: self.status,
                kill: self.kill,
                wait_error: self.wait_error,
            },
            Input(self.trace.clone(), self.write_error),
            Output(self.trace.clone(), self.output, self.read_error),
        )
    }

    fn result(&self) -> Report {
        let mut report = Report::default();
        self.session().missing_identity(&mut report);
        report
    }
}

fn captured(raw: i32) -> std::process::Output {
    std::process::Output {
        status: ExitStatus::from_raw(raw),
        stdout: Vec::new(),
        stderr: Vec::new(),
    }
}

fn render(report: Report, out: &mut impl Write) -> io::Result<u8> {
    let mut summary = Summary::default();
    summary.record(out, CASE, report)?;
    summary.finish(out, Duration::ZERO)
}

impl Commands for Double {
    type Leader = Group;
    type Input = Input;
    type Output = Output;

    fn capture(&mut self, command: &mut Command) -> io::Result<std::process::Output> {
        assert_eq!(command.get_program(), "git");
        if self.missing_git {
            return Err(io::Error::from_raw_os_error(libc::ENOENT));
        }
        let args = command.get_args().collect::<Vec<_>>();
        assert_eq!(args[0], "-C");
        let main = Path::new(args[1]);
        assert_eq!(main.file_name().unwrap(), "main checkout");
        self.dir = main.parent().unwrap().to_owned();
        check_sources(main);
        self.git
            .push(args[2..].iter().map(OsString::from).collect());
        if let Some(signal) = self.git_signal {
            return Ok(captured(signal));
        }
        Ok(captured(if self.setup_error { 37 << 8 } else { 0 }))
    }

    fn start(&mut self, command: Command) -> io::Result<Session<Group, Input, Output>> {
        assert_eq!(self.git.len(), 5);
        assert_eq!(command.get_program(), "bash");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [WRAPPER, "--build", "D5.Probe"]
        );
        let cwd = command.get_current_dir().unwrap();
        assert_eq!(cwd, self.dir.join("not a repository"));
        check_sources(cwd);
        assert!(!cwd.join(".git").exists());
        let env = command.get_envs().collect::<HashMap<_, _>>();
        for name in [
            "MAKEFLAGS",
            "MFLAGS",
            "MAKELEVEL",
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "LEAN_SKIP_LOCK",
        ] {
            assert_eq!(env[OsStr::new(name)], None);
        }
        let setting = |name: &str| env[OsStr::new(name)].unwrap();
        assert_eq!(setting("FULL_BUILD"), "1");
        assert_eq!(setting("STRATALINT_LEAN_PRODUCER_DLL"), "");
        assert_eq!(setting("STRATALINT_LEAN_CACHE_DONOR_REPOSITORY"), "");
        let bin = env::split_paths(setting("PATH")).next().unwrap();
        assert_eq!(bin, self.dir.join("bin"));
        assert_eq!(fs::read_link(bin.join("dotnet"))?, env::current_exe()?);
        if self.dir.join("reg-interface").exists() {
            let path = Path::new(setting("TRURETURING_REG_CONFIG_DIR"));
            assert_eq!(fs::read(path.join("reg-interface.toml"))?, b"profile");
            assert_eq!(setting("MISE_QUIET"), "1");
            assert_eq!(setting("MISE_LOG_LEVEL"), "error");
            assert_eq!(
                env::split_paths(setting("MISE_TRUSTED_CONFIG_PATHS"))
                    .last()
                    .unwrap(),
                path
            );
        } else {
            assert!(!env.contains_key(OsStr::new("TRURETURING_REG_CONFIG_DIR")));
        }
        if self.spawn_error {
            return Err(io::Error::from_raw_os_error(libc::ENOENT));
        }
        Ok(self.session())
    }
}

fn check_sources(root: &Path) {
    for name in ["Makefile", WRAPPER, ADAPTER] {
        assert_eq!(fs::read(root.join(name)).unwrap(), name.as_bytes());
    }
    assert!(fs::read(root.join("Reg/lakefile.toml")).unwrap().is_empty());
}

fn checkout(profile: bool) -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    for name in ["Makefile", WRAPPER, ADAPTER, PROFILE] {
        let p = repo.path().join(name);
        if profile || name != PROFILE {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, if name == PROFILE { "profile" } else { name }).unwrap();
        }
    }
    repo
}

fn args(repo: &Path, test: &str) -> [OsString; 5] {
    [
        "build-lock".into(),
        "--repository".into(),
        repo.into(),
        "--case".into(),
        test.into(),
    ]
}

#[test]
fn named_case_reproduces_the_fixture_and_success_stream() {
    for profile in [true, false] {
        let repo = checkout(profile);
        let mut fake = Double::default();
        let mut err = Vec::new();
        assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut err), 0);
        assert_eq!(fake.git[0], ["init", "--quiet"]);
        assert_eq!(fake.git[1], ["add", "."]);
        assert_eq!(
            fake.git[2],
            [
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--quiet",
                "--no-gpg-sign",
                "-m",
                "fixture"
            ]
        );
        for (args, name) in fake.git[3..].iter().zip(["worktree one", "worktree two"]) {
            assert_eq!(args[..4], ["worktree", "add", "--quiet", "--detach"]);
            assert_eq!(args[4], fake.dir.join(name));
            assert_eq!(args[5..], ["HEAD"]);
        }
        assert!(!fake.dir.exists());
        let err = String::from_utf8(err).unwrap();
        assert!(err.starts_with("test_missing_git_identity_fails_before_producer (lean_build_lock_contract.LeanBuildLockTests.test_missing_git_identity_fails_before_producer) ... ok\n\n----------------------------------------------------------------------\nRan 1 test in "));
        assert!(err.ends_with("s\n\nOK\n"));
        assert_eq!(
            *fake.trace.borrow(),
            [
                "write",
                "flush",
                "stdin.close",
                "stdout.close",
                "wait",
                "killpg",
                "wait"
            ]
        );
    }
}

#[test]
fn status_precedes_exact_substring_check_and_signal_counts_as_nonzero() {
    for (status, text, failure) in [
        (0, "producer entered", Some("0 == 0")),
        (
            23,
            "xproducer entered",
            Some("'producer entered' unexpectedly found in 'xproducer entered'"),
        ),
        (
            -15,
            "producer entered\r\n",
            Some("'producer entered' unexpectedly found in 'producer entered\\n'"),
        ),
        (-9, "producer entere", None),
        (1, "Producer entered", None),
        (127, "", None),
        (
            127,
            "producer entered",
            Some("'producer entered' unexpectedly found in 'producer entered'"),
        ),
        (128, "", None),
    ] {
        let fake = Double {
            status,
            output: text.as_bytes(),
            ..Double::default()
        };
        let report = fake.result();
        assert_eq!(report.failure.as_deref(), failure);
        assert!(report.errors.is_empty());
        assert_eq!(
            render(report, &mut io::sink()).unwrap(),
            u8::from(failure.is_some())
        );
    }
}

#[test]
fn live_group_is_killed_then_waited_before_both_pipes_close() {
    for kill in [Ok(()), Err(libc::ESRCH)] {
        let fake = Double {
            kill,
            ..Double::default()
        };
        let mut session = fake.session();
        session.cleanup().unwrap();
        assert_eq!(
            *fake.trace.borrow(),
            ["killpg", "wait", "stdin.close", "stdout.close"]
        );
    }
}

#[test]
fn live_leader_refusal_or_unexpected_errno_aborts_cleanup_before_wait() {
    for errno in [libc::EPERM, libc::EACCES, libc::EINVAL] {
        let fake = Double {
            kill: Err(errno),
            ..Double::default()
        };
        let mut session = fake.session();
        assert_eq!(session.cleanup().unwrap_err().raw_os_error(), Some(errno));
        assert_eq!(*fake.trace.borrow(), ["killpg"]);
    }
}

#[test]
fn exited_leader_denial_is_still_an_error_without_a_group_probe() {
    // The separately recorded #295 result is 0 for a gone group and 1 for a
    // surviving group. #291 makes no probe, so the same refusal always fails.
    let fake = Double {
        kill: Err(libc::EPERM),
        ..Double::default()
    };
    let report = fake.result();
    assert!(report.failure.is_none());
    assert_eq!(report.errors[0].raw_os_error(), Some(libc::EPERM));
    assert_eq!(
        *fake.trace.borrow(),
        [
            "write",
            "flush",
            "stdin.close",
            "stdout.close",
            "wait",
            "killpg"
        ]
    );
    let mut err = Vec::new();
    assert_eq!(render(report, &mut err).unwrap(), 1);
    assert!(err.ends_with(b"FAILED (errors=1)\n"));
}

#[test]
fn cleanup_does_not_mask_the_first_assertion() {
    let report = Double {
        status: 0,
        kill: Err(libc::EPERM),
        ..Double::default()
    }
    .result();
    let mut err = Vec::new();
    assert_eq!(render(report, &mut err).unwrap(), 1);
    let err = String::from_utf8(err).unwrap();
    assert!(err.contains("AssertionError: 0 == 0"));
    assert!(err.ends_with("FAILED (failures=1, errors=1)\n"));
}

#[test]
fn broken_stdin_is_ignored_but_io_decode_and_wait_errors_still_run_cleanup() {
    let early = Double {
        write_error: Some(libc::EPIPE),
        ..Double::default()
    };
    assert!(early.result().errors.is_empty());
    for fake in [
        Double {
            write_error: Some(libc::EIO),
            ..Double::default()
        },
        Double {
            read_error: true,
            ..Double::default()
        },
        Double {
            output: &[0xff],
            ..Double::default()
        },
        Double {
            wait_error: true,
            ..Double::default()
        },
    ] {
        let report = fake.result();
        assert_eq!(report.errors.len(), 1);
        assert!(
            fake.trace
                .borrow()
                .windows(2)
                .any(|pair| pair == ["killpg", "wait"])
        );
    }
}

#[test]
fn setup_and_spawn_failures_remove_scratch_without_signalling() {
    let empty = tempfile::tempdir().unwrap();
    let mut fake = Double::default();
    assert_eq!(run(args(empty.path(), CASE), &mut fake, &mut io::sink()), 1);
    assert!(fake.git.is_empty());
    let repo = checkout(false);
    for setup_error in [true, false] {
        let mut fake = Double {
            setup_error,
            spawn_error: !setup_error,
            ..Double::default()
        };
        assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut io::sink()), 1);
        assert_eq!(fake.git.len(), if setup_error { 1 } else { 5 });
        assert!(fake.trace.borrow().is_empty());
        assert!(!fake.dir.exists());
    }
}

#[test]
fn producer_flushes_the_original_marker_and_returns_phase_status() {
    let mut output = Vec::new();
    assert_eq!(producer(&b"23\n"[..], &mut output).unwrap(), 23);
    assert_eq!(output, b"producer entered\n");
}

#[test]
fn failed_initial_diagnostics_return_120_before_starting_the_fixture() {
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    let repo = checkout(false);
    for case in [CASE, "bad", "test_other"] {
        let mut fake = Double::default();
        assert_eq!(run(args(repo.path(), case), &mut fake, &mut Closed), 120);
        assert!(fake.git.is_empty());
    }
}

#[test]
fn a_broken_final_flush_overrides_the_verdict_after_cleanup() {
    #[derive(Default)]
    struct BrokenAfterStart(bool);
    impl Write for BrokenAfterStart {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            if std::mem::replace(&mut self.0, true) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        }
    }
    let repo = checkout(false);
    for kill in [Err(libc::ESRCH), Err(libc::EPERM)] {
        let mut fake = Double {
            kill,
            ..Double::default()
        };
        assert_eq!(
            run(
                args(repo.path(), CASE),
                &mut fake,
                &mut BrokenAfterStart::default()
            ),
            120
        );
        assert!(fake.trace.borrow().contains(&"killpg"));
        assert!(!fake.dir.exists());
    }
}

#[test]
fn missing_option_values_fail_before_a_later_override_can_hide_them() {
    let repo = checkout(false);
    for option in ["--case", "--repository"] {
        let input = args(repo.path(), CASE);
        for unexpected in [
            "--other",
            "--fixture",
            "--case",
            "--repository",
            "--repository=two words",
            "-x",
            "--",
        ] {
            let mut fake = Double::default();
            let mut err = Vec::new();
            let argv = ["build-lock".into(), option.into(), unexpected.into()]
                .into_iter()
                .chain(input[1..].iter().cloned());
            assert_eq!(run(argv, &mut fake, &mut err), 2);
            assert!(err.ends_with(
                format!(": error: argument {option}: expected one argument\n").as_bytes()
            ));
            assert!(fake.git.is_empty());
        }
        let mut fake = Double::default();
        let mut err = Vec::new();
        assert_eq!(
            run(
                input.into_iter().chain([option.into()]),
                &mut fake,
                &mut err
            ),
            2
        );
        assert!(
            err.ends_with(
                format!(": error: argument {option}: expected one argument\n").as_bytes()
            )
        );
        assert!(fake.git.is_empty());
    }
}

#[test]
fn command_errors_preserve_the_executable_or_the_failed_git_argv_and_status() {
    let repo = checkout(false);
    for (mut fake, detail) in [
        (
            Double {
                missing_git: true,
                ..Double::default()
            },
            ": 'git'\n",
        ),
        (
            Double {
                spawn_error: true,
                ..Double::default()
            },
            ": 'bash'\n",
        ),
        (
            Double {
                setup_error: true,
                ..Double::default()
            },
            "main checkout', 'init', '--quiet']' returned non-zero exit status 37.",
        ),
    ] {
        let mut err = Vec::new();
        assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut err), 1);
        let err = String::from_utf8(err).unwrap();
        if fake.setup_error {
            assert!(err.contains("subprocess.CalledProcessError: Command '['git', '-C', '"));
        } else {
            assert!(err.contains("FileNotFoundError: [Errno 2]"));
        }
        assert!(err.contains(detail), "{err}");
        assert!(fake.trace.borrow().is_empty());
    }
}

#[test]
fn group_kill_reaches_remaining_workers_even_after_leader_exit() {
    use std::cell::Cell;
    // The OS double keeps the group alive until its last member dies.
    struct WithWorker {
        exited: bool,
        worker: Cell<bool>,
        waited: Cell<bool>,
    }
    impl Leader for &WithWorker {
        fn wait(&mut self) -> io::Result<i32> {
            assert!(self.exited || !self.worker.get());
            self.waited.set(true);
            Ok(if self.exited { 2 } else { -libc::SIGKILL })
        }

        fn kill_group(&self, signal: i32) -> Result<(), i32> {
            assert_eq!(signal, libc::SIGKILL);
            assert!(self.worker.replace(false));
            Ok(())
        }
    }
    for (exited, reaped) in [(false, false), (true, false), (true, true)] {
        let group = WithWorker {
            exited,
            worker: Cell::new(true),
            waited: Cell::new(false),
        };
        let mut leader = &group;
        if reaped {
            assert_eq!(leader.wait().unwrap(), 2);
        }
        let mut session = Session::new(leader, io::sink(), io::empty());
        session.cleanup().unwrap();
        assert!(group.waited.get());
        assert!(!group.worker.get());
    }
}

#[test]
fn an_unreaped_leader_does_not_turn_a_denied_kill_into_a_poll() {
    let fake = Double {
        read_error: true,
        kill: Err(libc::EPERM),
        ..Double::default()
    };
    let report = fake.result();
    assert_eq!(report.errors.len(), 2);
    assert_eq!(report.errors[0].raw_os_error(), Some(libc::EIO));
    assert_eq!(report.errors[1].raw_os_error(), Some(libc::EPERM));
    assert_eq!(
        *fake.trace.borrow(),
        ["write", "flush", "stdin.close", "killpg", "stdout.close"]
    );
}

#[test]
fn cleanup_wait_failure_precedes_explicit_stream_closure() {
    let fake = Double {
        wait_error: true,
        ..Double::default()
    };
    let mut session = fake.session();
    assert_eq!(
        session.cleanup().unwrap_err().raw_os_error(),
        Some(libc::ECHILD)
    );
    assert_eq!(*fake.trace.borrow(), ["killpg", "wait"]);
}

#[test]
fn missing_source_retains_exception_name_errno_and_file_before_summary() {
    let repo = tempfile::tempdir().unwrap();
    let mut err = Vec::new();
    let mut fake = Double::default();
    let input = [
        "build-lock".into(),
        format!("--repository={}", repo.path().display()).into(),
        format!("--case={CASE}").into(),
    ];
    assert_eq!(run(input, &mut fake, &mut err), 1);
    let message = String::from_utf8(err).unwrap();
    assert!(message.contains("FileNotFoundError: [Errno 2]"));
    assert!(message.contains(&format!(
        ": '{}/Makefile'\n\n",
        repo.path().canonicalize().unwrap().display()
    )));
    assert!(message.ends_with("FAILED (errors=1)\n"));
    assert!(fake.git.is_empty());
    assert!(
        diagnostic(&io::Error::from_raw_os_error(libc::EPERM))
            .starts_with("PermissionError: [Errno 1]")
    );
}

#[test]
fn real_pipe_without_a_reader_rejects_before_git() {
    let repo = checkout(false);
    let mut fake = Double::default();
    let _guard = FORK_GUARD.lock().unwrap();
    let (reader, mut writer) = io::pipe().unwrap();
    drop(reader);
    assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut writer), 120);
    assert!(fake.git.is_empty());
}

#[test]
fn decoding_and_nonprinting_characters_retain_the_original_failure_text() {
    for (output, expected) in [
        (
            &b"\xff\n"[..],
            "UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
        ),
        (
            b"a\xe2\x82\n",
            "UnicodeDecodeError: 'utf-8' codec can't decode bytes in position 1-2: invalid continuation byte",
        ),
        (
            b"b\xf0\x9f\x8d",
            "UnicodeDecodeError: 'utf-8' codec can't decode bytes in position 1-3: unexpected end of data",
        ),
        (
            "producer entered\u{a0}\u{200b}\u{e0001}\n".as_bytes(),
            r"AssertionError: 'producer entered' unexpectedly found in 'producer entered\xa0\u200b\U000e0001\n'",
        ),
    ] {
        let fake = Double {
            status: 23,
            output,
            ..Double::default()
        };
        let mut err = Vec::new();
        let report = fake.result();
        assert_eq!(render(report, &mut err).unwrap(), 1);
        assert!(
            String::from_utf8(err)
                .unwrap()
                .lines()
                .any(|line| line == expected)
        );
        assert!(fake.trace.borrow().ends_with(&["wait", "killpg", "wait"]));
    }
    assert_eq!(quoted("a\u{301} 'b'"), "\"a\u{301} 'b'\"");
}

struct ReaderLeaves(io::PipeWriter, Option<io::PipeReader>);
impl Write for ReaderLeaves {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()?;
        self.1.take();
        Ok(())
    }
}

#[test]
fn a_real_reader_closing_after_the_start_line_fails_the_final_report() {
    let _guard = FORK_GUARD.lock().unwrap();
    let (reader, writer) = io::pipe().unwrap();
    let mut out = ReaderLeaves(writer, Some(reader));
    let mut fake = Double::default();
    let repo = checkout(true);
    assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut out), 120);
    assert!(fake.trace.borrow().ends_with(&["wait", "killpg", "wait"]));
    assert!(!fake.dir.exists());
}

#[test]
fn a_supplied_value_can_still_be_replaced() {
    let repo = checkout(false);
    for first in ["-", "-1", "-.4", "-two words", "test_other"] {
        let mut fake = Double::default();
        let argv = ["build-lock".into(), "--case".into(), first.into()]
            .into_iter()
            .chain(args(repo.path(), CASE).into_iter().skip(1));
        assert_eq!(run(argv, &mut fake, &mut io::sink()), 0);
        assert_eq!(fake.git.len(), 5);
    }
}

#[test]
fn option_prefixes_take_priority_over_spaces_and_unrelated_bytes() {
    let repo = checkout(false);
    for option in ["--case", "--repository"] {
        for token in [
            &b"-h=two words"[..],
            b"-h two",
            b"-h\xff x",
            b"--=x y",
            b"-=x y",
            b"--case=\xff A",
            b"--c=two\xff words",
            b"--he=\xff A",
            b"--r=x y",
        ] {
            let mut fake = Double::default();
            let mut err = Vec::new();
            let argv = [
                "build-lock".into(),
                option.into(),
                OsStr::from_bytes(token).to_owned(),
            ]
            .into_iter()
            .chain(args(repo.path(), CASE).into_iter().skip(1));
            assert_eq!(run(argv, &mut fake, &mut err), 2, "{token:?}");
            assert!(err.ends_with(
                format!(": error: argument {option}: expected one argument\n").as_bytes()
            ));
            assert!(fake.git.is_empty());
        }
        for token in [
            &b"-two words"[..],
            b"-9\xff",
            b"-\xd9\xa2\xff",
            b"-\xff y",
            b"--c\xff=two words",
            b"--case two",
            b"--other=x y",
        ] {
            let mut fake = Double::default();
            let argv = [
                "build-lock".into(),
                option.into(),
                OsStr::from_bytes(token).to_owned(),
            ]
            .into_iter()
            .chain(args(repo.path(), CASE).into_iter().skip(1));
            assert_eq!(run(argv, &mut fake, &mut io::sink()), 0, "{token:?}");
            assert_eq!(fake.git.len(), 5);
        }
    }
}

#[test]
fn unambiguous_long_option_prefixes_select_the_named_case() {
    let repo = checkout(false);
    for (path, name) in [
        ("--repo", "--case"),
        ("--repository", "--c"),
        ("--r", "--ca"),
    ] {
        let mut fake = Double::default();
        let mut argv = args(repo.path(), CASE);
        argv[1] = path.into();
        argv[3] = name.into();
        assert_eq!(run(argv, &mut fake, &mut io::sink()), 0);
    }
}

#[test]
fn invalid_repository_is_reported_before_the_case_and_never_starts_git() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("file");
    fs::write(&file, b"").unwrap();
    for (repo, kind) in [
        (file, "NotADirectoryError"),
        (root.path().join("absent"), "FileNotFoundError"),
    ] {
        let mut fake = Double::default();
        let mut err = Vec::new();
        assert_eq!(run(args(&repo, CASE), &mut fake, &mut err), 1);
        let message = String::from_utf8(err).unwrap();
        assert!(message.starts_with(kind), "{message}");
        assert!(message.ends_with(&format!(": '{}'\n", repo.display())));
        assert!(!message.contains(CASE));
        assert!(fake.git.is_empty());
    }
}

#[test]
fn a_directory_input_retains_the_path_and_os_error() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("Makefile")).unwrap();
    let mut fake = Double::default();
    let mut err = Vec::new();
    assert_eq!(run(args(root.path(), CASE), &mut fake, &mut err), 1);
    let text = String::from_utf8(err).unwrap();
    assert!(text.contains("IsADirectoryError: [Errno 21]"));
    assert!(text.contains(&format!(
        ": '{}/Makefile'\n",
        root.path().canonicalize().unwrap().display()
    )));
    assert!(fake.git.is_empty());
}

#[test]
fn git_signal_preserves_the_signal_name_and_number() {
    let repo = checkout(false);
    let mut fake = Double {
        git_signal: Some(libc::SIGABRT),
        ..Double::default()
    };
    let mut err = Vec::new();
    assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut err), 1);
    let text = String::from_utf8(err).unwrap();
    assert!(text.contains("subprocess.CalledProcessError: Command '['git'"));
    assert!(text.contains("died with <Signals.SIGABRT: 6>."));
    assert_eq!(fake.git.len(), 1);
    assert!(fake.trace.borrow().is_empty());
}

fn invalid_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::write(path, b"invalid\0").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn exec_failure_is_not_a_child_status_and_path_order_preserves_errno() {
    let _guard = FORK_GUARD.lock().unwrap();
    let root = tempfile::tempdir().unwrap();
    let bad = root.path().join("bad format");
    let denied = root.path().join("denied");
    let absent = root.path().join("missing");
    let file = bad.join("bash");
    fs::create_dir(&bad).unwrap();
    fs::create_dir(&denied).unwrap();
    invalid_executable(&file);
    fs::write(denied.join("bash"), b"").unwrap();
    for (paths, expected) in [
        (vec![&bad], libc::ENOEXEC),
        (vec![&absent, &bad, &denied], libc::ENOEXEC),
        (vec![&denied, &bad, &absent], libc::EACCES),
        (vec![&absent, &file], libc::ENOTDIR),
        (vec![&file, &absent], libc::ENOENT),
    ] {
        let mut command = Command::new("bash");
        command.env("PATH", env::join_paths(paths).unwrap());
        match process::System.start(command) {
            Ok(mut session) => {
                session.cleanup().unwrap();
                panic!("unexpected exec after a failed PATH search");
            }
            Err(error) => assert_eq!(error.raw_os_error(), Some(expected)),
        }
    }
}

#[test]
fn git_setup_also_reports_format_errors_at_exec() {
    let _guard = FORK_GUARD.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let git = dir.path().join("git");
    invalid_executable(&git);
    let mut command = Command::new("git");
    command.env("PATH", dir.path());
    let error = process::System.capture(&mut command).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::ENOEXEC));
}

// The test binary itself acts as the executable on the second PATH entry.
#[test]
fn a_later_rust_launcher_can_really_exit_127() {
    use std::os::unix::fs::symlink;

    const CHILD: &str = "BUILD_LOCK_TEST_CHILD";
    if env::var_os(CHILD).is_some() {
        assert_eq!(env::args_os().next().as_deref(), Some(OsStr::new("bash")));
        assert_eq!(env::var("FULL_BUILD").unwrap(), "1");
        assert!(env::var_os("PATH").unwrap().as_bytes().starts_with(b"bad:"));
        writeln!(io::stdout(), "Rust launcher started").unwrap();
        std::process::exit(127);
    }
    let _guard = FORK_GUARD.lock().unwrap();
    let root = tempfile::tempdir().unwrap();
    let bad = root.path().join("bad");
    fs::create_dir(&bad).unwrap();
    invalid_executable(&bad.join("bash"));
    symlink(env::current_exe().unwrap(), root.path().join("bash")).unwrap();
    let mut command = Command::new("bash");
    command
        .current_dir(root.path())
        .env(CHILD, "1")
        .env("PATH", "bad:")
        .env("FULL_BUILD", "1")
        .args([
            "--exact",
            "tests::a_later_rust_launcher_can_really_exit_127",
        ]);
    let mut session = process::System.start(command).unwrap();
    let (status, output) = session.communicate().unwrap();
    assert_eq!(status, 127);
    assert!(output.contains("Rust launcher started"), "{output}");
    assert_eq!(
        policy::judge(status, output.as_bytes(), MARKER.as_bytes()),
        policy::Assertion::Passed
    );
}

#[test]
fn required_named_pipes_fail_before_git_even_without_a_writer() {
    use nix::sys::stat::Mode;
    use nix::unistd::mkfifo;
    use std::os::unix::fs::symlink;
    use std::sync::mpsc;

    for name in ["Makefile", WRAPPER, ADAPTER] {
        for linked in [false, true] {
            let repo = checkout(false);
            let source = repo.path().join(name);
            fs::remove_file(&source).unwrap();
            let pipe = if linked {
                let target = repo.path().join("pipe");
                symlink(&target, &source).unwrap();
                target
            } else {
                source
            };
            mkfifo(&pipe, Mode::S_IRUSR | Mode::S_IWUSR).unwrap();
            let dir = repo.path().canonicalize().unwrap();
            let expected = format!(
                "shutil.SpecialFileError: `{}/{name}` is a named pipe\n",
                dir.display()
            );
            let (tx, rx) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let mut fake = Double::default();
                let mut err = Vec::new();
                let status = run(args(&dir, CASE), &mut fake, &mut err);
                tx.send((status, err, fake.git.len())).unwrap();
            });
            let (status, err, git) = rx
                .recv_timeout(Duration::from_secs(5))
                .expect("FIFO blocked");
            worker.join().unwrap();
            assert_eq!((status, git), (1, 0));
            let text = String::from_utf8(err).unwrap();
            assert!(text.contains(&expected), "{text}");
        }
    }
}

#[test]
fn optional_profile_must_resolve_to_a_regular_file() {
    use nix::sys::stat::Mode;
    use nix::unistd::mkfifo;

    let repo = checkout(true);
    let profile = repo.path().join(PROFILE);
    fs::remove_file(&profile).unwrap();
    mkfifo(&profile, Mode::S_IRUSR).unwrap();
    let mut fake = Double::default();
    assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut Vec::new()), 0);
    assert_eq!(fake.git.len(), 5);
    assert!(!fake.dir.exists());
}

#[test]
fn distinct_undecodable_path_bytes_retain_their_surrogate_escapes() {
    let root = tempfile::tempdir().unwrap();
    for (byte, escape) in [(0xff, "\\udcff"), (0xfe, "\\udcfe")] {
        let missing = root.path().join(OsStr::from_bytes(&[b'x', byte]));
        let mut fake = Double::default();
        let mut err = Vec::new();
        assert_eq!(run(args(&missing, CASE), &mut fake, &mut err), 1);
        let message = String::from_utf8(err).unwrap();
        assert!(message.ends_with(&format!("/x{escape}'\n")), "{message}");
        assert!(fake.git.is_empty());
    }
}

#[test]
fn a_readable_non_fifo_is_copied_before_git() {
    use std::os::unix::fs::symlink;

    let repo = checkout(false);
    let source = repo.path().join("Makefile");
    fs::remove_file(&source).unwrap();
    symlink("/dev/null", &source).unwrap();
    let mut fake = Double {
        missing_git: true,
        ..Double::default()
    };
    let mut err = Vec::new();
    assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut err), 1);
    let text = String::from_utf8(err).unwrap();
    assert!(text.contains("FileNotFoundError: [Errno 2]"), "{text}");
    assert!(text.contains(": 'git'\n"), "{text}");
}

#[test]
fn missing_path_is_reported_after_git_setup_before_launch() {
    if env::var_os("PATH").is_some() {
        // Isolate the absent variable from the concurrent tests.
        let _guard = FORK_GUARD.lock().unwrap();
        let child = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::missing_path_is_reported_after_git_setup_before_launch",
            ])
            .env_remove("PATH")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success(), "{stdout}");
        assert!(stdout.contains("KeyError: 'PATH'"), "{stdout}");

        let repo = checkout(false);
        let mut restored = Double::default();
        assert_eq!(
            run(args(repo.path(), CASE), &mut restored, &mut io::sink()),
            0
        );
        assert_eq!(restored.git.len(), 5);
        assert!(!restored.dir.exists());
        return;
    }
    let repo = checkout(false);
    let mut fake = Double::default();
    let mut err = Vec::new();
    assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut err), 1);
    assert_eq!(fake.git.len(), 5);
    assert!(fake.trace.borrow().is_empty());
    assert!(!fake.dir.exists());
    let text = String::from_utf8(err).unwrap();
    assert!(text.contains("\nKeyError: 'PATH'\n"), "{text}");
    io::stdout().write_all(text.as_bytes()).unwrap();
}

#[path = "skip_lock.rs"]
mod skip_lock_tests;

#[path = "named.rs"]
mod named_tests;

#[path = "suite.rs"]
mod suite;
