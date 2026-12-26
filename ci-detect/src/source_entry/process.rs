use super::Result;
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use std::{
    io::{self, BufReader, Read, Write},
    os::{
        fd::AsFd,
        unix::{
            net::UnixStream,
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::{Path, PathBuf},
    process::{ChildStdout, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
mod observations;
mod tree;
use observations::Observations;

pub(super) type Reader<'a> = Pipe<&'a mut ChildStdout>;
pub(super) fn strict(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|error| {
        let index = error.valid_up_to();
        let bad = &bytes[index..index+error.error_len().unwrap_or(bytes.len()-index)];
        let message: String = bad.iter().map(|b| format!("[{b:02X}]")).collect();
        format!("Unable to translate bytes {message} at index {index} from specified code page to Unicode.")
    })
}

// The reader and writer can still have open descriptors after the child exits.
// Closing the drain socket wakes every poll without closing a descriptor in use.
pub(super) struct Pipe<T> {
    stream: T,
    cancel: Arc<UnixStream>,
    observations: Observations,
    channel: &'static str,
}
impl<T: AsFd> Pipe<T> {
    fn ready(&self, flags: PollFlags) -> io::Result<()> {
        let mut fds = [
            PollFd::new(&self.stream, flags),
            PollFd::new(&*self.cancel, PollFlags::IN),
        ];
        loop {
            match poll(&mut fds, None) {
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
                Ok(_) if !fds[1].revents().is_empty() => return Err(io::ErrorKind::TimedOut.into()),
                Ok(_) => return Ok(()),
            }
        }
    }
}
impl<T: Read + AsFd> Read for Pipe<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.ready(PollFlags::IN)?;
        let n = self.stream.read(buf)?;
        self.observations.read(self.channel, n);
        Ok(n)
    }
}
impl<T: Write + AsFd> Pipe<T> {
    fn send(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        fcntl_setfl(&self.stream, fcntl_getfl(&self.stream)? | OFlags::NONBLOCK)?;
        let total = bytes.len();
        while !bytes.is_empty() {
            self.ready(PollFlags::OUT)?;
            match self.stream.write(bytes) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => bytes = &bytes[n..],
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(e) => return Err(e),
            }
        }
        self.observations
            .record("stdin.write", format!("completed(bytes={total})"));
        self.stream.flush()?;
        self.observations.record("stdin.flush", "completed");
        Ok(())
    }
}
pub(super) const GIT_LIMIT: usize = 64 * 1024 * 1024;
pub(super) const GIT_SECONDS: u64 = 120;

pub(super) struct Output<T> {
    pub code: i32,
    pub data: T,
    pub error: Vec<u8>,
}
impl<T> Output<T> {
    pub fn success(self, fallback: &str) -> Result<T> {
        self.success_with(fallback, std::convert::identity)
    }

    pub(super) fn fixture_success(
        self,
        fallback: &str,
    ) -> std::result::Result<T, super::FixtureInventoryError> {
        self.success_with(fallback, super::FixtureInventoryError::DecoderFallback)
    }

    fn success_with<E: From<String>>(
        self,
        fallback: &str,
        decode_failure: fn(String) -> E,
    ) -> std::result::Result<T, E> {
        if !crate::policy::git_stderr_required(self.code) {
            return Ok(self.data);
        }
        let decoded = strict(&self.error).map(str::trim);
        let msg = crate::policy::git_failure_text(decoded, fallback).map_err(decode_failure)?;
        Err(msg.to_owned().into())
    }
}
pub(super) fn bounded(input: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err(format!("process output exceeded {limit} bytes"));
    }
    Ok(bytes)
}
// Only a launch failure has a native error. Reader failures and child exit
// codes retain their own diagnostics.
pub(super) struct Failure {
    pub native_error: Option<i32>,
    pub timed_out: bool,
    pub detail: String,
}

impl Failure {
    fn other(detail: impl Into<String>) -> Self {
        Self {
            native_error: None,
            timed_out: false,
            detail: detail.into(),
        }
    }
}

fn start_error(executable: &Path, path: &Path, error: io::Error) -> Failure {
    // Directory spelling comes from the caller. AppContext.BaseDirectory
    // includes its trailing separator, the repository root normally does not.
    let root = path.display();
    let raw = error.to_string();
    let message = raw.split(" (os error ").next().unwrap_or(&raw);
    Failure {
        native_error: error.raw_os_error(),
        timed_out: false,
        detail: format!(
            "An error occurred trying to start process '{}' with working directory '{root}'. {message}",
            executable.display()
        ),
    }
}

// The managed launcher refused an inaccessible regular file named git
// before searching PATH. Preserve that diagnostic for repository reads.
// This check never selects the file as a program or follows a Git symlink.
pub(super) fn check_repository_git(root: &Path) -> Result<()> {
    use rustix::io::Errno;
    let git = root.join("git");
    if git.symlink_metadata().is_ok_and(|m| m.is_file())
        && let Err(error @ (Errno::ACCESS | Errno::PERM)) =
            rustix::fs::access(&git, rustix::fs::Access::EXEC_OK)
    {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
        return Err(start_error(&root.join("git"), &root, error.into()).detail);
    }
    Ok(())
}

fn directory_id(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    path.metadata().map(|m| (m.dev(), m.ino()))
}

// A realpath alone loses intermediate links. Record every directory that
// supplies a name, including link targets, but not the parent step in "../bin".
fn git_parents(file: &Path) -> io::Result<Vec<(u64, u64)>> {
    use std::{collections::HashSet, path::Component};
    let mut pending = file.to_owned();
    let mut seen = HashSet::new();
    let mut parents = Vec::new();
    'resolve: while seen.insert(pending.clone()) {
        let mut prefix = PathBuf::new();
        let mut parts = pending.components();
        while let Some(part) = parts.next() {
            if let Component::Normal(_) = part {
                parents.push(directory_id(&prefix)?);
            }
            prefix.push(part);
            if prefix.symlink_metadata()?.is_symlink() {
                let target = prefix.read_link()?;
                prefix.pop();
                pending = prefix.join(target).join(parts.as_path());
                continue 'resolve;
            }
        }
        return Ok(parents);
    }
    Err(rustix::io::Errno::LOOP.into())
}

fn select_git(
    root: &Path,
    cwd: &Path,
    search: Option<&std::ffi::OsStr>,
) -> std::result::Result<PathBuf, Failure> {
    use crate::policy::dispatch::{GitOrigin, git_executable, git_origin};
    use rustix::fs::{Access, access};
    // Probe relative entries where execv would use them. Keep the absolute
    // spelling for both execv and launch errors, including external links.
    let file = search
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| cwd.join(dir).join("git"))
        .find(|p| git_executable(p.is_file(), access(p, Access::EXEC_OK).is_ok()))
        .ok_or_else(|| start_error(Path::new("git"), cwd, rustix::io::Errno::NOENT.into()))?;
    let failure = |error| start_error(&file, cwd, error);
    let absolute = std::path::absolute(&file).map_err(failure)?;
    let resolved = absolute.canonicalize().map_err(failure)?;
    let checkout = directory_id(root).map_err(failure)?;
    let work = if cwd == root {
        checkout
    } else {
        directory_id(cwd).map_err(failure)?
    };
    let mut parents = git_parents(&absolute).map_err(failure)?;
    if resolved != absolute {
        parents.extend(git_parents(&resolved).map_err(failure)?);
    }
    match git_origin(checkout, work, &parents) {
        GitOrigin::Repository => Err(failure(rustix::io::Errno::ACCESS.into())),
        GitOrigin::External => Ok(absolute),
    }
}

// Process.Start selects one executable. execvp can instead try a later PATH
// entry or pass an unrecognised image to a shell, losing the launch errno.
fn git_command(root: &Path, path: &Path, args: &[&str]) -> std::result::Result<Command, Failure> {
    use std::ffi::{CString, c_char};
    use std::os::unix::{ffi::OsStrExt, process::CommandExt};
    unsafe extern "C" {
        fn execv(file: *const c_char, argv: *const *const c_char) -> i32;
    }

    let executable = select_git(root, path, std::env::var_os("PATH").as_deref())?;
    let invalid = |_| {
        let error = io::Error::new(
            io::ErrorKind::InvalidInput,
            "nul byte found in provided data",
        );
        start_error(&executable, path, error)
    };
    let file = CString::new(executable.as_os_str().as_bytes()).map_err(invalid)?;
    let words = std::iter::once("git")
        .chain(args.iter().copied())
        .map(CString::new)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(invalid)?;
    let argv: Vec<_> = words
        .iter()
        .map(|s| s.as_ptr().expose_provenance())
        .chain([0])
        .collect();
    let mut command = Command::new(executable);
    // SAFETY: the Unix argv slots are pointer-sized and null-terminated. The
    // closure owns every C string backing those addresses. All allocation is
    // before fork. After Command sets up the cwd and pipes, the child calls
    // only async-signal-safe execv and captures errno on failure.
    unsafe {
        command.pre_exec(move || {
            let _keep_alive = &words;
            execv(file.as_ptr(), argv.as_ptr().cast());
            Err(io::Error::last_os_error())
        });
    }
    Ok(command)
}

fn run<T: Send>(
    path: &Path,
    program: &str,
    args: &[&str],
    input: &[u8],
    seconds: u64,
    limit: usize,
    read: impl FnOnce(BufReader<Reader<'_>>) -> Result<T> + Send,
) -> Result<Output<T>> {
    run_detailed(
        path,
        program,
        args,
        input,
        seconds,
        Capture::Bounded(limit),
        read,
    )
    .map_err(|e| e.detail)
}

// Selected history and the full snapshot both invoke cat-file --batch.
// Only the bounded reader observes stdout byte counts before cancellation.
pub(super) enum Capture {
    Bounded(usize),
    Streaming(usize),
}

pub(super) fn run_detailed<T: Send>(
    path: &Path,
    program: &str,
    args: &[&str],
    input: &[u8],
    seconds: u64,
    capture: Capture,
    read: impl FnOnce(BufReader<Reader<'_>>) -> Result<T> + Send,
) -> std::result::Result<Output<T>, Failure> {
    run_for(
        path,
        program,
        args,
        input,
        Duration::from_secs(seconds),
        capture,
        read,
    )
}

// Some callers derive a fractional TimeSpan from the size of captured data.
pub(super) fn run_for<T: Send>(
    path: &Path,
    program: &str,
    args: &[&str],
    input: &[u8],
    timeout: Duration,
    capture: Capture,
    read: impl FnOnce(BufReader<Reader<'_>>) -> Result<T> + Send,
) -> std::result::Result<Output<T>, Failure> {
    run_in((path, path), program, args, input, timeout, capture, read)
}

pub(super) fn run_in<T: Send>(
    (root, path): (&Path, &Path),
    program: &str,
    args: &[&str],
    input: &[u8],
    timeout: Duration,
    capture: Capture,
    read: impl FnOnce(BufReader<Reader<'_>>) -> Result<T> + Send,
) -> std::result::Result<Output<T>, Failure> {
    run_command(
        path,
        program,
        || {
            if program == "git" {
                git_command(root, path, args)
            } else {
                let mut command = Command::new(program);
                command.args(args);
                Ok(command)
            }
        },
        Invocation::Shared(input),
        timeout,
        capture,
        read,
    )
}

enum Invocation<'a> {
    Shared(&'a [u8]),
    Fixture(Option<&'a AtomicUsize>),
}

pub(super) fn run_fixture<T: Send>(
    path: &Path,
    command: impl FnOnce() -> Command,
    timeout: Duration,
    cancelled: Option<&AtomicUsize>,
    capture: Capture,
    read: impl FnOnce(BufReader<Reader<'_>>) -> Result<T> + Send,
) -> std::result::Result<Output<T>, Failure> {
    run_command(
        path,
        "git",
        || Ok(command()),
        Invocation::Fixture(cancelled),
        timeout,
        capture,
        read,
    )
}

fn run_command<T: Send>(
    path: &Path,
    program: &str,
    command: impl FnOnce() -> std::result::Result<Command, Failure>,
    invocation: Invocation<'_>,
    timeout: Duration,
    capture: Capture,
    read: impl FnOnce(BufReader<Reader<'_>>) -> Result<T> + Send,
) -> std::result::Result<Output<T>, Failure> {
    let (input, fixture, cancelled) = match invocation {
        Invocation::Shared(input) => (input, false, None),
        Invocation::Fixture(flag) => (&[][..], true, flag),
    };
    let check_signal = || {
        if cancelled.is_some_and(|flag| flag.load(Ordering::SeqCst) != 0) {
            Err("Git fixture interrupted")
        } else {
            Ok(())
        }
    };
    check_signal().map_err(Failure::other)?;
    let (cancel, drain) = UnixStream::pair().map_err(|e| Failure::other(e.to_string()))?;
    let cancel = Arc::new(cancel);
    let mut command = command()?;
    if fixture {
        command.process_group(0);
        check_signal().map_err(Failure::other)?;
    }
    let mut child = command
        .current_dir(path)
        .stdin(if input.is_empty() {
            Stdio::inherit()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| start_error(Path::new(command.get_program()), path, e))?;
    let deadline = Instant::now() + timeout;
    let (streaming, limit) = match capture {
        Capture::Bounded(limit) => (false, limit),
        Capture::Streaming(limit) => (true, limit),
    };
    let observations = Observations::new(streaming);
    let mut timed_out = false;
    let stdin = child.stdin.take();
    // The process owns both read ends until failure cleanup has finished.
    // Dropping a reader task must not break the writer's pipe before the
    // arbiter sees its error and settles the other stream.
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| Failure::other("process has no stdout"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| Failure::other("process has no stderr"))?;
    thread::scope(|scope| -> Result<Output<T>> {
        let (tx, rx) = mpsc::channel();
        let signal = tx.clone();
        let out_pipe = Pipe {
            stream: &mut stdout,
            cancel: cancel.clone(),
            observations: observations.clone(),
            channel: "stdout",
        };
        let out = scope.spawn(move || {
            let obs = out_pipe.observations.clone();
            let data = read(BufReader::new(out_pipe));
            if data.is_ok() {
                obs.record("stdout.complete", "completed");
            }
            let _ = signal.send(data.as_ref().err().cloned());
            data
        });
        let signal = tx.clone();
        let err_pipe = Pipe {
            stream: &mut stderr,
            cancel: cancel.clone(),
            observations: observations.clone(),
            channel: "stderr",
        };
        let err = scope.spawn(move || {
            let obs = err_pipe.observations.clone();
            let data = bounded(err_pipe, limit);
            if data.is_ok() {
                obs.record("stderr.complete", "completed");
            }
            let _ = signal.send(data.as_ref().err().cloned());
            data
        });
        // BoundedProcessRunner starts both readers before reporting inherited
        // stdin. A reader may already have observed bytes at this point.
        if input.is_empty() {
            observations.record("stdin", "not-redirected");
        }
        let obs = observations.clone();
        let writer = scope.spawn(move || {
            if let Some(stream) = stdin {
                let mut pipe = Pipe {
                    stream,
                    cancel,
                    observations: obs.clone(),
                    channel: "stdin",
                };
                // The child may intentionally close stdin. Its completed
                // output and exit code still control the result.
                let failed = pipe.send(input).is_err();
                if failed {
                    obs.record("stdin.write", "threw(System.IO.IOException)");
                }
                drop(pipe);
                obs.stdin_closed(failed);
            }
            // Keep the channel open for failure cleanup without making stdin
            // part of the timed wait for the readers and child exit.
            drop(tx);
        });
        let mut group = fixture.then(|| Pid::from_child(&child));
        let mut exited = false;
        let mut pending_readers = 2;
        let result = (|| {
            loop {
                check_signal()?;
                if !exited {
                    // Observe fixture exit without releasing the group ID.
                    // A helper can outlive both the leader and the pipes.
                    exited = if let Some(pid) = group {
                        match waitid(
                            WaitId::Pid(pid),
                            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG,
                        ) {
                            Ok(Some(status)) => {
                                // A signal can target just Git. Stop pipe holders
                                // immediately, then drain any already written bytes.
                                if status.terminating_signal().is_some()
                                    && kill_process_group(pid, Signal::KILL).is_ok()
                                {
                                    group = None;
                                }
                                true
                            }
                            Ok(None) => false,
                            Err(rustix::io::Errno::INTR) => continue,
                            Err(e) => {
                                if e == rustix::io::Errno::CHILD {
                                    group = None;
                                }
                                return Err(e.to_string());
                            }
                        }
                    } else {
                        child.try_wait().map_err(|e| e.to_string())?.is_some()
                    };
                    if exited {
                        observations.record("exit-wait.complete", "completed");
                    }
                }
                if exited && pending_readers == 0 {
                    return Ok(());
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    timed_out = true;
                    return Err(observations.timeout(
                        program,
                        // BoundedProcessRunner formats TotalSeconds with "0".
                        timeout.as_secs_f64().round() as u64,
                        exited,
                    ));
                }
                let wait = left.min(Duration::from_millis(1));
                if pending_readers == 0 {
                    thread::sleep(wait);
                    continue;
                }
                match rx.recv_timeout(wait) {
                    Ok(error) => {
                        pending_readers -= 1;
                        if let Some(error) = error {
                            return Err(error);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    Err(_) => return Err("process reader failed".into()),
                }
            }
        })();
        // Finish the private group before reaping, including on a successful
        // Git exit. Shared commands keep their original live-tree cleanup.
        if let Some(pid) = group {
            if kill_process_group(pid, Signal::KILL).is_err() && !exited {
                let _ = child.kill();
            }
        } else if !fixture && result.is_err() && !exited {
            tree::terminate(&mut child);
        }
        let status = child.wait();
        if result.is_err() {
            let end = Instant::now() + Duration::from_secs(5);
            // All three workers release their senders when done.
            while rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .is_ok()
            {}
            drop(drain);
        }
        result?;
        let status = status.map_err(|e| e.to_string())?;
        let data = out.join().map_err(|_| "process reader failed")??;
        let error = err.join().map_err(|_| "process error reader failed")??;
        // A descendant may still own the read end. Settle stdin after the
        // verdict without cancelling it at the execution deadline.
        writer.join().map_err(|_| "process writer failed")?;
        let code = status
            .code()
            .or_else(|| status.signal().map(|n| 128 + n))
            .ok_or("process terminated by signal")?;
        Ok(Output { code, data, error })
    })
    .map_err(|detail| Failure {
        timed_out,
        ..Failure::other(detail)
    })
}
pub(super) fn helper(
    root: &Path,
    name: &str,
    args: &[&str],
    input: &[u8],
    limit: usize,
) -> Result<Output<Vec<u8>>> {
    run(root, name, args, input, 300, limit, |r| bounded(r, limit))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_stderr_retains_decode_origin_only_on_failed_commands() {
        use super::super::{FixtureError, FixtureInventoryError};
        let output = |code, bytes: &[u8]| Output {
            code,
            data: 17,
            error: bytes.to_vec(),
        };
        let text = "Unable to translate bytes [FF] at index 3 from specified code page to Unicode.";
        for fallback in ["git ls-files --stage failed", "git command failed"] {
            for (bytes, detail) in [
                (&b"bad\xff"[..], text),
                (
                    b"bad\xe2\x82",
                    "Unable to translate bytes [E2][82] at index 3 from specified code page to Unicode.",
                ),
                (
                    b"\xff",
                    "Unable to translate bytes [FF] at index 0 from specified code page to Unicode.",
                ),
            ] {
                assert_eq!(output(0, bytes).fixture_success(fallback), Ok(17));
                assert_eq!(
                    output(88, bytes).fixture_success(fallback),
                    Err(FixtureInventoryError::DecoderFallback(detail.into()))
                );
                assert_eq!(output(88, bytes).success(fallback), Err(detail.into()));
            }
            for (bytes, detail) in [
                (text.as_bytes(), text),
                (b" \t\n", fallback),
                (b"  msg\r\n", "msg"),
            ] {
                assert_eq!(
                    output(88, bytes).fixture_success(fallback),
                    Err(FixtureInventoryError::Standard(FixtureError::Invalid(
                        detail.into()
                    )))
                );
                assert_eq!(output(88, bytes).success(fallback), Err(detail.into()));
            }
        }
    }

    #[test]
    fn git_selection_checks_link_origins_and_the_effective_directory() {
        use std::{
            env, fs,
            os::unix::fs::{PermissionsExt, symlink},
        };
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let repo = base.join("repo");
        let work = base.join("git metadata");
        let tools = base.join("repo tools");
        let links = base.join("links");
        let relay = base.join("relay");
        for dir in [&repo, &work, &tools, &links, &relay] {
            fs::create_dir(dir).unwrap();
        }
        let file = |dir: &Path| {
            let git = dir.join("git");
            fs::write(&git, b"fixture").unwrap();
            fs::set_permissions(git, fs::Permissions::from_mode(0o700)).unwrap();
        };
        file(&repo);
        file(&tools);
        file(&work);
        symlink("../repo tools/git", links.join("git")).unwrap();
        symlink(&tools, repo.join("outside")).unwrap();
        symlink("../repo/outside/git", relay.join("git")).unwrap();
        let alias = base.join("alias");
        symlink(&repo, &alias).unwrap();
        let select = |cwd: &Path, first: &Path| {
            let search = env::join_paths([first, &tools]).unwrap();
            select_git(&alias, cwd, Some(&search)).map_err(|e| e.native_error)
        };
        for dir in [
            &repo,
            &alias,
            &relay,
            &repo.join("outside"),
            &work,
            Path::new("."),
        ] {
            assert_eq!(select(&work, dir), Err(Some(libc::EACCES)), "{dir:?}");
        }
        assert_eq!(select(&repo, Path::new("outside")), Err(Some(libc::EACCES)));
        assert_eq!(select(&work, Path::new("../repo")), Err(Some(libc::EACCES)));
        assert_eq!(select(&work, &links).unwrap(), links.join("git"));
        assert_eq!(
            select(&repo, Path::new("../links")).unwrap(),
            repo.join("../links/git")
        );
        for dir in [Path::new(""), Path::new("absent"), &tools] {
            assert_eq!(select(&repo, dir).unwrap(), tools.join("git"));
        }
        assert_eq!(
            select_git(&repo, &repo, None).err().unwrap().native_error,
            Some(libc::ENOENT)
        );
    }

    #[test]
    fn external_git_timeout_and_retry_keep_the_selected_program_and_streams() {
        use std::{env, fs, os::unix::fs::symlink};
        let current = thread::current();
        let test = current.name().unwrap();
        match env::args().next_back().as_deref() {
            Some("git-stall") => {
                fs::write("started", []).unwrap();
                thread::sleep(Duration::from_secs(10));
                std::process::exit(1);
            }
            Some("git-success") => {
                assert_eq!(env::args().next().as_deref(), Some("git"));
                let mut bytes = Vec::new();
                io::stdin().read_to_end(&mut bytes).unwrap();
                assert_eq!(bytes, b"input");
                io::stdout().write_all(b"response").unwrap();
                io::stderr().write_all(b"diagnostic").unwrap();
                std::process::exit(0);
            }
            Some("git-driver") => {}
            _ => {
                let temp = tempfile::tempdir().unwrap();
                let base = temp.path().canonicalize().unwrap();
                let cwd = base.join("checkout");
                fs::create_dir(&cwd).unwrap();
                symlink(env::current_exe().unwrap(), base.join("git")).unwrap();
                let output = Command::new(env::current_exe().unwrap())
                    .args(["--exact", test, "git-driver"])
                    .current_dir(&base)
                    .env("PATH", "..")
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{output:?}");
                assert!(cwd.join("started").is_file());
                return;
            }
        }
        let invoke = |role: &str| {
            run(
                Path::new("checkout"),
                "git",
                &["--exact", test, "--nocapture", role],
                b"input",
                1,
                4096,
                |r| bounded(r, 4096),
            )
        };
        let error = invoke("git-stall").err().unwrap();
        assert!(
            error.starts_with("git timed out after 1 seconds"),
            "{error}"
        );
        let reply = invoke("git-success").unwrap();
        assert_eq!(reply.code, 0);
        assert!(reply.data.ends_with(b"response"));
        assert_eq!(reply.error, b"diagnostic");
    }

    #[test]
    fn bounded_limit() {
        assert_eq!(bounded(&b"abc"[..], 3).unwrap(), b"abc");
        assert!(bounded(&b"abc!"[..], 3).is_err());
    }

    // Re-enter this Rust test in an isolated directory. The extra exact filter
    // identifies the fixture role without changing the parent's environment.
    fn stdin_case(inherit: bool) -> Result<Output<Vec<u8>>> {
        use std::os::unix::process::CommandExt;
        let exe = std::env::current_exe().unwrap();
        let current = thread::current();
        let test = current.name().unwrap();
        match std::env::args().next_back().as_deref() {
            Some("fixture-hold") => {
                thread::sleep(Duration::from_secs(2));
                std::fs::write("released", []).unwrap();
                std::process::exit(0);
            }
            Some("fixture-child") => {
                let mut hold = Command::new(&exe);
                hold.args(["--exact", test, "fixture-hold"]);
                if !inherit {
                    // Close stdin while the direct child remains alive.
                    panic!("{}", hold.stdin(Stdio::null()).exec());
                }
                hold.stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                eprint!("marker");
                std::process::exit(7);
            }
            _ => {}
        }
        let cwd = tempfile::tempdir().unwrap();
        let result = run(
            cwd.path(),
            exe.to_str().unwrap(),
            &["--exact", test, "--nocapture", "fixture-child"],
            &vec![0; 1024 * 1024],
            1,
            1024,
            |r| bounded(r, 1024),
        );
        if inherit {
            assert!(cwd.path().join("released").exists());
        }
        result
    }

    #[test]
    fn inherited_stdin_outlives_the_child_verdict() {
        let result = stdin_case(true).unwrap();
        assert_eq!(result.code, 7);
        assert_eq!(result.error, b"marker");
    }

    #[test]
    fn timeout_preserves_the_stdin_write_failure_after_close() {
        let error = stdin_case(false).err().unwrap();
        assert!(error.contains("stdin.write=threw(System.IO.IOException)"));
        assert!(error.contains("stdin.close=completed"));
        assert!(error.ends_with("stdin=Faulted, exit-wait=Canceled]"));
    }

    #[test]
    fn child_verdict_survives_closed_stdin_and_signals() {
        let cwd = tempfile::tempdir().unwrap();
        let result = helper(
            cwd.path(),
            "/bin/sh",
            &["-c", "exec 0<&-; printf ok; printf marker >&2; exit 7"],
            &vec![0; 1024 * 1024],
            64,
        )
        .unwrap();
        assert_eq!(
            (result.code, &result.data[..], &result.error[..]),
            (7, &b"ok"[..], &b"marker"[..])
        );
        let result = helper(
            cwd.path(),
            "/bin/sh",
            &["-c", "printf marker >&2; kill -TERM $$"],
            &[],
            64,
        )
        .unwrap();
        assert_eq!(result.code, 143);
        assert_eq!(result.success("failed").unwrap_err(), "marker");
        assert_eq!(
            strict(b"bad\xff").unwrap_err(),
            "Unable to translate bytes [FF] at index 3 from specified code page to Unicode."
        );
    }

    #[test]
    fn overflow_does_not_close_stdout_before_error_notification() {
        use std::fs::File;
        use std::io::BufRead;
        let current = thread::current();
        let test = current.name().unwrap();
        // Serialize the second write behind the failed read, without clocks.
        if std::env::args().next_back().as_deref() == Some("fixture-overflow") {
            let done = File::open("done").unwrap();
            done.lock().unwrap();
            let mut stdout = io::stdout().lock();
            stdout.write_all(b"@ab").unwrap();
            stdout.flush().unwrap();
            let gate = File::open("gate").unwrap();
            gate.lock().unwrap();
            if stdout.write_all(b"c").and_then(|_| stdout.flush()).is_ok() {
                File::create("wrote").unwrap();
            }
            std::process::exit(0);
        }

        let cwd = tempfile::tempdir().unwrap();
        let gate = File::create(cwd.path().join("gate")).unwrap();
        let done = File::create(cwd.path().join("done")).unwrap();
        gate.lock().unwrap();
        let exe = std::env::current_exe().unwrap();
        let result = run(
            cwd.path(),
            exe.to_str().unwrap(),
            &["--exact", test, "--nocapture", "fixture-overflow"],
            &[],
            10,
            1024,
            |mut reader| {
                reader.skip_until(b'@').unwrap();
                let error = bounded(reader, 1);
                gate.unlock().unwrap();
                done.lock().unwrap();
                error
            },
        );
        assert_eq!(
            result.err().as_deref(),
            Some("process output exceeded 1 bytes")
        );
        assert!(cwd.path().join("wrote").exists());
    }

    #[test]
    fn reader_failure_stops_a_live_process_tree() {
        let cwd = tempfile::tempdir().unwrap();
        let result = run(
            cwd.path(),
            "/bin/sh",
            &["-c", "sleep 8 & printf x; wait"],
            &[],
            10,
            64,
            |mut reader| {
                let mut start = [0u8; 1];
                reader.read_exact(&mut start).unwrap();
                Err::<(), _>("bad frame".into())
            },
        );
        assert_eq!(result.err().as_deref(), Some("bad frame"));
    }

    #[test]
    fn streaming_timeout_records_inherited_input_and_recovers() {
        let current = thread::current();
        let name = current.name().unwrap();
        match std::env::args().next_back().as_deref() {
            Some("fixture-stall") => {
                eprintln!("pending response");
                thread::sleep(Duration::from_secs(8));
                std::process::exit(1);
            }
            Some("fixture-recover") => std::process::exit(0),
            _ => {}
        }

        let cwd = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let invoke = |role: &str| {
            run_detailed(
                cwd.path(),
                exe.to_str().unwrap(),
                &["--exact", name, "--nocapture", role],
                &[],
                1,
                Capture::Streaming(1024),
                |r| bounded(r, 1024),
            )
        };
        let message = invoke("fixture-stall").err().unwrap().detail;
        assert!(message.contains("timed out after 1 seconds"));
        assert!(message.contains("stdin=not-redirected#"));
        assert!(message.contains("stdin.write=unknown"));
        assert!(message.contains("stdout.bytes=unknown"));
        assert!(message.contains("stderr.bytes.before-cancel=17#"));
        assert!(message.contains("has-exited.before-cleanup=false("));
        assert!(message.contains("exit-wait.complete=unknown;"));
        let recovered = invoke("fixture-recover")
            .map_err(|failure| failure.detail)
            .unwrap();
        assert_eq!(recovered.code, 0);
        assert!(recovered.error.is_empty());
    }

    #[test]
    fn timeout_observes_the_child_before_cleanup() {
        let cwd = tempfile::tempdir().unwrap();
        let result = run(
            cwd.path(),
            "/bin/sh",
            &["-c", "printf marker >&2; sleep 8"],
            &[],
            1,
            64,
            |r| bounded(r, 64),
        );
        let error = result.err().unwrap();
        assert!(error.starts_with("/bin/sh timed out after 1 seconds; completion observations ["));
        assert!(error.contains("stderr.bytes.before-cancel=6#"));
        assert!(error.contains("has-exited.before-cleanup=false("));
        assert!(error.contains("stdin=not-redirected#"));
        assert!(error.ends_with("exit-wait=Canceled]"));
    }
}
