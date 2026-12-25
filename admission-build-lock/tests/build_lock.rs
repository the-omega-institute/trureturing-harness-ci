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

impl Commands for Double {
    type Leader = Group;
    type Input = Input;
    type Output = Output;

    fn git(&mut self, command: &mut Command) -> io::Result<ExitStatus> {
        assert_eq!(command.get_program(), "git");
        let args = command.get_args().collect::<Vec<_>>();
        assert_eq!(args[0], "-C");
        let main = Path::new(args[1]);
        assert_eq!(main.file_name().unwrap(), "main checkout");
        self.dir = main.parent().unwrap().to_owned();
        check_sources(main);
        self.git
            .push(args[2..].iter().map(OsString::from).collect());
        Ok(ExitStatus::from_raw(if self.setup_error {
            37 << 8
        } else {
            0
        }))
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
            report.finish(&mut io::sink(), CASE, Duration::ZERO),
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
    assert_eq!(report.finish(&mut err, CASE, Duration::ZERO), 1);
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
    assert_eq!(report.finish(&mut err, CASE, Duration::ZERO), 1);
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
fn broken_diagnostics_never_change_exit_codes_or_enable_unsupported_cases() {
    let mut fake = Double::default();
    let repo = checkout(false);
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    assert_eq!(run(args(repo.path(), "bad"), &mut fake, &mut Closed), 2);
    assert_eq!(
        run(args(repo.path(), "test_other"), &mut fake, &mut Closed),
        1
    );
    assert!(fake.git.is_empty());
    assert_eq!(run(args(repo.path(), CASE), &mut fake, &mut Closed), 0);
    let mut denied = Double {
        kill: Err(libc::EPERM),
        ..Double::default()
    };
    assert_eq!(run(args(repo.path(), CASE), &mut denied, &mut Closed), 1);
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
    assert!(message.contains(&format!(": '{}/Makefile'\n\n", repo.path().display())));
    assert!(message.ends_with("FAILED (errors=1)\n"));
    assert!(fake.git.is_empty());
    assert!(
        diagnostic(&io::Error::from_raw_os_error(libc::EPERM))
            .starts_with("PermissionError: [Errno 1]")
    );
}
