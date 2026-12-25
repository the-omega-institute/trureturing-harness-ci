use super::Result;
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
};
use std::{
    io::{self, BufReader, Read, Write},
    os::{
        fd::AsFd,
        unix::{net::UnixStream, process::ExitStatusExt},
    },
    path::Path,
    process::{ChildStdout, Command, Stdio},
    sync::{Arc, mpsc},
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
        if self.code == 0 {
            return Ok(self.data);
        }
        let msg = strict(&self.error)?.trim();
        Err(if msg.is_empty() { fallback } else { msg }.to_owned())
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
pub(super) struct Failure {
    pub detail: String,
}

impl Failure {
    fn other(detail: impl Into<String>) -> Self {
        Self {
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

// Process.Start selects one executable. execvp can instead try a later PATH
// entry or pass an unrecognised image to a shell, losing the launch errno.
fn git_command(path: &Path, args: &[&str]) -> std::result::Result<Command, Failure> {
    use std::ffi::{CString, c_char};
    use std::os::unix::{ffi::OsStrExt, process::CommandExt};
    unsafe extern "C" {
        fn execv(file: *const c_char, argv: *const *const c_char) -> i32;
    }

    let executable = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .filter(|d| !d.as_os_str().is_empty())
            .map(|d| d.join("git"))
            .find(|p| p.is_file() && rustix::fs::access(p, rustix::fs::Access::EXEC_OK).is_ok())
    });
    let Some(executable) = executable else {
        return Err(start_error(
            Path::new("git"),
            path,
            rustix::io::Errno::NOENT.into(),
        ));
    };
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

pub(super) enum Capture {
    Bounded(usize),
    Streaming(usize),
}

pub(super) fn run_for<T: Send>(
    path: &Path,
    args: &[&str],
    input: &[u8],
    capture: Capture,
    read: impl FnOnce(BufReader<Reader<'_>>) -> Result<T> + Send,
) -> std::result::Result<Output<T>, Failure> {
    let (cancel, drain) = UnixStream::pair().map_err(|e| Failure::other(e.to_string()))?;
    let cancel = Arc::new(cancel);
    let mut command = git_command(path, args)?;
    let program = "git";
    let timeout = Duration::from_secs(GIT_SECONDS);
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
        let mut status = None;
        let mut pending_readers = 2;
        let result = (|| {
            loop {
                if status.is_none() {
                    status = child.try_wait().map_err(|e| e.to_string())?;
                    if status.is_some() {
                        observations.record("exit-wait.complete", "completed");
                    }
                }
                if let Some(exit) = status
                    && pending_readers == 0
                {
                    return Ok(exit);
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(observations.timeout(
                        program,
                        // BoundedProcessRunner formats TotalSeconds with "0".
                        timeout.as_secs_f64().round() as u64,
                        status.is_some(),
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
        if result.is_err() {
            if status.is_none() {
                tree::terminate(&mut child);
            }
            let _ = child.wait();
            let end = Instant::now() + Duration::from_secs(5);
            // All three workers release their senders when done.
            while rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .is_ok()
            {}
            drop(drain);
        }
        let status = result?;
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
    .map_err(Failure::other)
}
