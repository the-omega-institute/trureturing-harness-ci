//! Run the installed queue against the same native command doubles as the Cargo binary.
use rustix::process::{Flock, FlockOffsetType, FlockType, Pid, Signal, fcntl_getlk, kill_process};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::{fs::symlink, net::UnixStream, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::time::Duration;
use std::{env, process};
use wait_timeout::ChildExt;

const ENTRY: &str = "lane quality 01 123";
const TIMEOUT: Duration = Duration::from_secs(15);

fn mock_broker(brief: &str, out: &str) {
    // Keep a process-owned record lock until this double exits. Even if it
    // stalls before the handshake the test can identify its current owner.
    let witness = File::open(env::var_os("TEST_BROKER_WITNESS").unwrap()).unwrap();
    rustix::fs::fcntl_lock(&witness, rustix::fs::FlockOperation::NonBlockingLockShared).unwrap();
    let scratch = PathBuf::from(env::var_os("OP_SCRATCH").unwrap());
    let queue = PathBuf::from(env::var_os("OP_GPTPRO_QUEUE").unwrap());
    assert!(scratch.join("state/gptpro.lock").is_dir());
    assert!(scratch.join("gptpro-queue.lock").is_dir());
    let append = |path: &Path, text: &str| {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        writeln!(file, "{text}").unwrap();
    };
    append(&scratch.join("requests"), out);
    match env::var("TEST_MODE").unwrap().as_str() {
        "hold" | "stall" => {
            let mut wire = UnixStream::from(io::stdin().as_fd().try_clone_to_owned().unwrap());
            wire.set_read_timeout(Some(TIMEOUT)).unwrap();
            if env::var("TEST_MODE").unwrap() == "stall" {
                wire.write_all(&process::id().to_be_bytes()).unwrap();
            } else {
                wire.write_all(b"H").unwrap();
            }
            let mut release = [0];
            wire.read_exact(&mut release).unwrap();
            assert_eq!(release, *b"G");
        }
        "fail" => {
            println!("review failed");
            process::exit(1);
        }
        "append" => {
            if !scratch.join("added").exists() {
                append(&queue, "lane tests 2 456");
                fs::write(scratch.join("added"), []).unwrap();
            }
        }
        "replace" => fs::write(queue, b"lane tests 2 456\n").unwrap(),
        "ok" => {}
        other => panic!("unexpected mode {other}"),
    }
    fs::copy(brief, out).unwrap();
    println!("review finished");
}

fn mock(name: &str) {
    let repo = env::var("TEST_REPO").unwrap();
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match (name, args.as_slice()) {
        ("git", ["-C", path, "worktree", "list", "--porcelain", "-z"]) if *path == repo => {
            print!("worktree {repo}\0\0");
        }
        ("git", ["-C", path, "rev-parse", "--is-bare-repository"]) if *path == repo => {
            println!("false");
        }
        ("ps", ["-axww", "-o", "pid=,ppid=,command="]) => println!("1 0 init"),
        (
            "mise",
            [
                "--quiet",
                "-C",
                path,
                "install-into",
                "http:trureturing-nyx-broker",
                dir,
            ],
        ) if *path == repo => {
            fs::create_dir(dir).unwrap();
            symlink(
                env::current_exe().unwrap(),
                Path::new(dir).join("trureturing-nyx-broker"),
            )
            .unwrap();
        }
        ("trureturing-nyx-broker", ["ask", brief, out]) => mock_broker(brief, out),
        _ => panic!("unexpected {name} {args:?}"),
    }
}

fn put(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

struct Fixture {
    root: tempfile::TempDir,
    repo: PathBuf,
    scratch: PathBuf,
    queue: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let top = root.path().canonicalize().unwrap();
        let repo = top.join("research tree");
        let scratch = top.join("scratch");
        let queue = scratch.join("reviews.txt");
        put(
            &repo.join(".config/mise/conf.d/nyx-broker.toml"),
            "# installed broker\n",
        );
        put(
            &scratch.join("briefs/review-lane-quality.md"),
            "quality review",
        );
        put(&scratch.join("briefs/review-lane-tests.md"), "tests review");
        let bin = top.join("bin");
        fs::create_dir(&bin).unwrap();
        for name in ["ps", "git", "mise"] {
            symlink(env::current_exe().unwrap(), bin.join(name)).unwrap();
        }
        Self {
            root,
            repo,
            scratch,
            queue,
        }
    }
    fn command(&self, mode: &str) -> Command {
        let binary = env::var_os("REVIEW_QUEUE_UNDER_TEST")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_trureturing-review-queue").into());
        let mut cmd = Command::new(fs::canonicalize(binary).unwrap());
        cmd.current_dir(self.root.path())
            .arg("--repo")
            .arg(&self.repo)
            .env_clear()
            .env("OP_SCRATCH", &self.scratch)
            .env("OP_STATE", self.scratch.join("state"))
            .env("OP_GPTPRO_QUEUE", &self.queue)
            .env("OP_LOCK_ROUNDS", "1")
            .env("OP_POLL_SECONDS", "0")
            .env("TEST_MODE", mode)
            .env("TEST_REPO", &self.repo)
            .env("PATH", self.repo.parent().unwrap().join("bin"));
        cmd
    }
    fn run(&self, mode: &str) -> Output {
        Consumer::start(&mut self.command(mode))
            .finish(TIMEOUT)
            .unwrap()
    }
}
fn acknowledge_only_the_successful_record_and_keep_appended_rows() {
    let f = Fixture::new();
    put(&f.queue, &format!("{ENTRY}\n"));
    let failed = f.run("fail");
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&f.queue).unwrap(), format!("{ENTRY}\n"));
    let resumed = f.run("append");
    assert!(resumed.status.success(), "{resumed:?}");
    assert_eq!(fs::read(&f.queue).unwrap(), b"");
    assert_eq!(
        fs::read(f.scratch.join("results/review-lane-quality-r01.out")).unwrap(),
        b"quality review"
    );
    assert_eq!(
        fs::read(f.scratch.join("results/review-lane-tests-r2.out")).unwrap(),
        b"tests review"
    );
    let text = String::from_utf8(resumed.stdout).unwrap();
    assert_eq!(text.matches("NYX_SEAT_OK").count(), 2);
    assert!(text.ends_with("QUEUE_EMPTY\n"));
}
fn a_replaced_head_after_delivery_is_preserved() {
    let f = Fixture::new();
    put(&f.queue, ENTRY);
    let result = f.run("replace");
    assert_eq!(result.status.code(), Some(16));
    assert_eq!(fs::read(&f.queue).unwrap(), b"lane tests 2 456\n");
    assert!(!f.scratch.join("gptpro-queue.lock").exists());
    assert!(!f.scratch.join("state/gptpro.lock").exists());
}
fn both_queue_and_broker_contention_preserve_the_head() {
    let f = Fixture::new();
    put(&f.queue, ENTRY);
    for lock in [
        f.scratch.join("gptpro-queue.lock"),
        f.scratch.join("state/gptpro.lock"),
    ] {
        fs::create_dir_all(&lock).unwrap();
        let result = f.run("ok");
        assert_eq!(result.status.code(), Some(15));
        assert_eq!(fs::read(&f.queue).unwrap(), ENTRY.as_bytes());
        assert!(lock.exists());
        assert!(!f.scratch.join("requests").exists());
        fs::remove_dir(lock).unwrap();
    }
}

// Capture in anonymous files. A full pipe or an inherited writer must not
// prevent collecting the child's status and its failure diagnostics.
struct Consumer {
    child: Child,
    witness: tempfile::NamedTempFile,
    stdout: File,
    stderr: File,
}
impl Consumer {
    fn start(cmd: &mut Command) -> Self {
        let stdout = tempfile::tempfile().unwrap();
        let stderr = tempfile::tempfile().unwrap();
        let witness = tempfile::NamedTempFile::new().unwrap();
        cmd.env(
            "TEST_BROKER_WITNESS",
            witness.path().canonicalize().unwrap(),
        );
        // SAFETY: only async-signal-safe operations on a private signal set.
        // A CI launcher can block or ignore TERM. Reset it in this child only.
        unsafe {
            cmd.pre_exec(|| {
                let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
                if libc::sigemptyset(set.as_mut_ptr()) != 0
                    || libc::sigaddset(set.as_mut_ptr(), libc::SIGTERM) != 0
                    || libc::signal(libc::SIGTERM, libc::SIG_DFL) == libc::SIG_ERR
                    || libc::sigprocmask(libc::SIG_UNBLOCK, set.as_ptr(), std::ptr::null_mut()) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd
            .stdout(stdout.try_clone().unwrap())
            .stderr(stderr.try_clone().unwrap())
            .spawn()
            .unwrap();
        Self {
            child,
            witness,
            stdout,
            stderr,
        }
    }

    fn broker(&self) -> io::Result<Option<Pid>> {
        let query = Flock {
            start: 0,
            length: 0,
            pid: None,
            typ: FlockType::WriteLock,
            offset_type: FlockOffsetType::Set,
        };
        Ok(fcntl_getlk(&self.witness, &query)?.and_then(|lock| lock.pid))
    }

    fn terminate(&mut self) -> io::Result<()> {
        if self.child.try_wait()?.is_some() {
            return Ok(());
        }
        // The queue starts its broker in a separate process group. Let the
        // queue forward TERM, reap the broker and release both locks first.
        let _ = kill_process(Pid::from_child(&self.child), Signal::TERM);
        let _ = kill_process(Pid::from_child(&self.child), Signal::CONT);
        if self
            .child
            .wait_timeout(Duration::from_millis(250))?
            .is_some()
        {
            return Ok(());
        }
        // A stopped broker cannot handle the forwarded signal. Only resume
        // the holder of this consumer's private witness, never a stored PID.
        if let Ok(Some(pid)) = self.broker() {
            let _ = kill_process(pid, Signal::CONT);
        }
        if self.child.wait_timeout(Duration::from_secs(3))?.is_none() {
            self.child.kill()?;
            self.child.wait()?;
        }
        Ok(())
    }

    fn finish(&mut self, timeout: Duration) -> io::Result<Output> {
        let Some(status) = self.child.wait_timeout(timeout)? else {
            self.terminate()?;
            return Err(io::ErrorKind::TimedOut.into());
        };
        let mut output = Output {
            status,
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        self.stdout.rewind()?;
        self.stderr.rewind()?;
        self.stdout.read_to_end(&mut output.stdout)?;
        self.stderr.read_to_end(&mut output.stderr)?;
        Ok(output)
    }
}
impl Drop for Consumer {
    fn drop(&mut self) {
        let _ = self.terminate();
    }
}

// The broker inherits its endpoint through stdin. Drop the command after
// spawning so a queue exit before broker startup gives the parent EOF.
fn connect(mut cmd: Command) -> (Consumer, UnixStream) {
    let (parent, child) = UnixStream::pair().unwrap();
    parent.set_read_timeout(Some(TIMEOUT)).unwrap();
    let owner = Consumer::start(cmd.stdin(OwnedFd::from(child)));
    (owner, parent)
}

fn ready(wire: &mut UnixStream) -> io::Result<()> {
    let mut hello = [0];
    wire.read_exact(&mut hello)?;
    if hello != *b"H" {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn concurrent_queue_consumers_deliver_the_same_row_once() {
    let f = Fixture::new();
    put(&f.queue, ENTRY);
    let (mut owner, mut held) = connect(f.command("hold"));
    if let Err(e) = ready(&mut held) {
        drop(held);
        panic!(
            "broker handshake failed ({e}), owner {:?}",
            owner.finish(TIMEOUT)
        );
    }
    let mut second = Consumer::start(
        f.command("ok")
            .env("OP_LOCK_ROUNDS", "2")
            .env("OP_POLL_SECONDS", "3"),
    );
    held.write_all(b"G").unwrap();
    drop(held);
    let first = owner.finish(TIMEOUT).unwrap();
    assert!(first.status.success(), "{first:?}");
    let out = second.finish(TIMEOUT).unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"QUEUE_EMPTY\n");
    assert_eq!(
        fs::read_to_string(f.scratch.join("requests"))
            .unwrap()
            .lines()
            .count(),
        1
    );
}

fn owner_failure_before_handshake() {
    let f = Fixture::new();
    put(&f.queue, ENTRY);
    let mut cmd = f.command("hold");
    cmd.env("OP_SCRATCH", &f.queue);
    let (mut owner, mut wire) = connect(cmd);
    assert_eq!(
        ready(&mut wire).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
    let output = owner.finish(TIMEOUT).unwrap();
    assert_eq!(output.status.code(), Some(16), "{output:?}");
    assert!(output.stderr.starts_with(b"PIPELINE_IO_ERROR OP_SCRATCH"));
    assert_eq!(fs::read_to_string(&f.queue).unwrap(), ENTRY);
    assert!(!f.scratch.join("requests").exists());
    assert!(f.run("ok").status.success());
}

fn silent_child_times_out_and_is_reaped() {
    let mut cmd = Command::new(env::current_exe().unwrap());
    cmd.arg0("silent-queue-child");
    let (mut child, mut wire) = connect(cmd);
    let budget = Duration::from_millis(100);
    wire.set_read_timeout(Some(budget)).unwrap();
    assert!(matches!(
        ready(&mut wire).unwrap_err().kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    ));
    assert_eq!(
        child.finish(budget).unwrap_err().kind(),
        io::ErrorKind::TimedOut
    );
    assert!(child.child.try_wait().unwrap().is_some());
}

fn stalled_broker_is_reaped_on_timeout_and_drop() {
    use rustix::process::{Pid, test_kill_process};

    for (timeout, stopped) in [(true, false), (false, false), (true, true), (false, true)] {
        let f = Fixture::new();
        put(&f.queue, ENTRY);
        let (mut owner, mut wire) = connect(f.command("stall"));
        let mut bytes = [0; 4];
        wire.read_exact(&mut bytes).unwrap();
        let broker = Pid::from_raw(i32::from_be_bytes(bytes)).unwrap();
        assert_eq!(owner.broker().unwrap(), Some(broker));
        if stopped {
            kill_process(broker, Signal::STOP).unwrap();
        }
        if timeout {
            assert_eq!(
                owner.finish(Duration::from_millis(50)).unwrap_err().kind(),
                io::ErrorKind::TimedOut
            );
            assert_eq!(owner.child.try_wait().unwrap().unwrap().code(), Some(143));
        }
        drop(owner);
        // Keep the socket open until the queue has reaped its own broker.
        assert_eq!(test_kill_process(broker), Err(rustix::io::Errno::SRCH));
        assert_eq!(wire.read(&mut [0]).unwrap(), 0);
        assert_eq!(fs::read_to_string(&f.queue).unwrap(), ENTRY);
        assert!(!f.scratch.join("gptpro-queue.lock").exists());
        assert!(!f.scratch.join("state/gptpro.lock").exists());
        assert!(f.run("ok").status.success());
    }
}

fn main() {
    let exe = env::args_os().next().unwrap();
    let name = Path::new(&exe).file_name().unwrap().to_str().unwrap();
    if name == "silent-queue-child" {
        io::stdin().read_exact(&mut [0]).unwrap();
        return;
    }
    if matches!(name, "git" | "ps" | "mise" | "trureturing-nyx-broker") {
        return mock(name);
    }
    owner_failure_before_handshake();
    silent_child_times_out_and_is_reaped();
    stalled_broker_is_reaped_on_timeout_and_drop();
    acknowledge_only_the_successful_record_and_keep_appended_rows();
    a_replaced_head_after_delivery_is_preserved();
    both_queue_and_broker_contention_preserve_the_head();
    concurrent_queue_consumers_deliver_the_same_row_once();
    println!("Review queue delivery, contention, early exit, timeout and recovery passed");
}
