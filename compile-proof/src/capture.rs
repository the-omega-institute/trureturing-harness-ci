//! Each SDK process owns its two pipes, process group and five-minute budget.
use crate::Result;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    io::{self, Read},
    os::unix::{
        io::AsRawFd,
        process::{CommandExt, ExitStatusExt},
    },
    path::Path,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

const LIMIT: usize = 16 * 1024 * 1024;
const BUDGET: Duration = Duration::from_secs(300);
const SIGNAL_INTERVAL: Duration = Duration::from_millis(100);

fn command(cwd: &Path, engine: &Path) -> Command {
    let mut cmd = Command::new("dotnet");
    cmd.current_dir(cwd).env("ProofEngineAssembly", engine);
    cmd
}

// Ask the actual muxer to enumerate runtimes before opening a full-project
// source. This uses no project assembly, restore, SDK resolver or build.
// A failing launcher owns its exit status and both unmodified streams.
pub fn launch(cwd: &Path, engine: &Path, interrupted: &AtomicUsize) -> Result<Output> {
    let output = capture(
        command(cwd, engine).arg("--list-runtimes"),
        None,
        interrupted,
    )?;
    if !output.status.success() {
        return Ok(output);
    }
    // The muxer can enumerate zero runtimes successfully. Resolve the
    // target framework against that same installation before reading source.
    // A forwarding command need not expose a private host/fxr tree.
    if let Some(root) = muxer_root(cwd) {
        let installation = engine
            .parent()
            .and_then(Path::parent)
            .ok_or("missing admission installation")?;
        return capture(
            Command::new(installation.join("native/resolve-framework"))
                .current_dir(cwd)
                .arg(root),
            None,
            interrupted,
        );
    }
    Ok(output)
}

fn muxer_root(cwd: &Path) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::env::var_os("PATH")?;
    let executable = std::env::split_paths(&path)
        .map(|dir| cwd.join(dir).join("dotnet"))
        .find(|file| {
            let Ok(name) = std::ffi::CString::new(file.as_os_str().as_bytes()) else {
                return false;
            };
            // SAFETY: name is a live terminated pathname. Skip non-executable
            // candidates just as the successful PATH launch did.
            file.is_file() && unsafe { libc::access(name.as_ptr(), libc::X_OK) == 0 }
        })?;
    let root = executable.canonicalize().ok()?.parent()?.to_owned();
    root.join("host/fxr").is_dir().then_some(root)
}

pub fn dotnet(
    cwd: &Path,
    engine: &Path,
    args: &[&str],
    interrupted: &AtomicUsize,
) -> Result<(i32, String)> {
    let result = capture(command(cwd, engine).args(args), Some(BUDGET), interrupted)?;
    let mut text = String::from_utf8_lossy(&result.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&result.stderr));
    let status = result.status;
    Ok((
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        text,
    ))
}

// Probe without reaping. Until cleanup the group leader must retain its PID,
// even if it exited while a descendant still has a pipe open.
fn exited(pid: u32) -> Option<bool> {
    // SAFETY: waitid writes to a valid, zeroed siginfo_t. WNOHANG can return
    // without an event, in which case si_pid is zero. WNOWAIT preserves the child.
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        if libc::waitid(
            libc::P_PID,
            pid,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        ) == 0
        {
            Some(info.si_pid() != 0)
        } else {
            None
        }
    }
}

// The deadline is sampled when an event is recorded. A read can race the
// deadline, so retain the last count seen before cancellation separately.
struct Events<'a> {
    sequence: usize,
    deadline: Option<Instant>,
    interrupted: &'a AtomicUsize,
}

impl Events<'_> {
    fn cancelled(&self) -> bool {
        self.interrupted.load(Ordering::SeqCst) != 0
            || self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
    }
    fn mark(&mut self) -> Mark {
        self.sequence += 1;
        Mark {
            sequence: self.sequence,
            cancelled: self.cancelled(),
        }
    }
}

#[derive(Clone, Copy)]
struct Mark {
    sequence: usize,
    cancelled: bool,
}
impl std::fmt::Display for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}(cancel-requested={})", self.sequence, self.cancelled)
    }
}

struct Pipe {
    bytes: Vec<u8>,
    last: Mark,
    before: Option<(usize, Mark)>,
    eof: Option<(Mark, Mark)>,
}

impl Pipe {
    fn new(events: &mut Events<'_>) -> Self {
        let last = events.mark();
        Self {
            bytes: Vec::new(),
            last,
            before: (!last.cancelled).then_some((0, last)),
            eof: None,
        }
    }
    fn record(&mut self, bytes: &[u8], events: &mut Events<'_>) {
        self.bytes.extend_from_slice(bytes);
        self.last = events.mark();
        if !self.last.cancelled {
            self.before = Some((self.bytes.len(), self.last));
        }
    }
    fn status(&self) -> &'static str {
        if self.eof.is_some() {
            "completed"
        } else {
            "pending"
        }
    }
    fn lower_bound(&self) -> String {
        self.before
            .map_or_else(|| "unknown".into(), |(n, mark)| format!("{n}{mark}"))
    }
    fn describe(&self, name: &str) -> String {
        let (eof, complete) = match self.eof {
            Some((first, last)) => (format!("observed{first}"), format!("completed{last}")),
            None => ("unknown".into(), "unknown".into()),
        };
        format!(
            "{name}.bytes={}{}; {name}.eof={eof}; {name}.complete={complete}",
            self.bytes.len(),
            self.last
        )
    }
}

// Sample before closing pipes, killing the group or waiting for the child.
// The native poll loop has no CLR exception, task or cancellation token.
fn timeout(budget: Duration, pid: u32, output: &[Pipe; 2], events: &mut Events<'_>) -> String {
    let [out, err] = output;
    let reason = io::Error::from(io::ErrorKind::TimedOut);
    let caller = events.interrupted.load(Ordering::SeqCst) != 0;
    let before = events.cancelled();
    let status = exited(pid);
    let observed = events.mark();
    let exit = status.map_or_else(
        || "unknown".into(),
        |v| format!("{v}(cancel-before={before}){observed}"),
    );
    let wait = match status {
        Some(true) => "exited",
        Some(false) => "pending",
        None => "unknown",
    };
    format!(
        "dotnet timed out after {} seconds; completion observations [record-order-only; unknown=not-observed; snapshot=non-atomic-before-cleanup; \
         exception-site=completion-arbitration; runner=native; exception-type={}; exception-message={reason}; token=none; caller-cancel-requested={caller}; \
         stdin=null; stdin.write=unknown; stdin.flush=unknown; stdin.close=unknown; {}; {}; \
         exit-wait.complete=unknown; cancellation.callback=unknown; has-exited.before-cleanup={exit}; \
         stdout.bytes.before-cancel={}; stderr.bytes.before-cancel={}; \
         task-status-sampled-before-cleanup: stdout={}, stderr={}, stdin=null, exit-wait={wait}]",
        budget.as_secs_f64(),
        std::any::type_name_of_val(&reason),
        out.describe("stdout"),
        err.describe("stderr"),
        out.lower_bound(),
        err.lower_bound(),
        out.status(),
        err.status()
    )
}

fn capture(
    cmd: &mut Command,
    budget: Option<Duration>,
    interrupted: &AtomicUsize,
) -> Result<Output> {
    if interrupted.load(Ordering::SeqCst) != 0 {
        return Err(io::Error::from(io::ErrorKind::Interrupted).into());
    }
    let mut child = cmd
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| -> Box<dyn std::error::Error> {
            match (budget, cmd.get_current_dir()) {
                (Some(_), Some(dir)) => format!(
                    "{} (working directory '{}'): {error}",
                    cmd.get_program().to_string_lossy(),
                    dir.display()
                )
                .into(),
                _ => error.into(),
            }
        })?;
    let deadline = budget.map(|limit| Instant::now() + limit);
    let mut read = || -> Result<Output> {
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let mut poll = [stdout.as_raw_fd(), stderr.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        let pipes: [&mut dyn Read; 2] = [&mut stdout, &mut stderr];
        let mut events = Events {
            sequence: 0,
            deadline,
            interrupted,
        };
        let mut output: [Pipe; 2] = std::array::from_fn(|_| Pipe::new(&mut events));
        let mut buf = [0; 8192];
        loop {
            if interrupted.load(Ordering::SeqCst) != 0 {
                return Err(io::Error::from(io::ErrorKind::Interrupted).into());
            }
            let left = if let Some((end, limit)) = deadline.zip(budget) {
                let remaining = end.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(timeout(limit, child.id(), &output, &mut events).into());
                }
                remaining
            } else {
                SIGNAL_INTERVAL
            };
            // Wait for both EOFs before reaping. This also bounds inherited pipe writers.
            if poll.iter().all(|p| p.fd < 0) {
                if let Some(status) = child.try_wait()? {
                    let [out, err] = output;
                    return Ok(Output {
                        status,
                        stdout: out.bytes,
                        stderr: err.bytes,
                    });
                }
                std::thread::sleep(left.min(Duration::from_millis(10)));
                continue;
            }
            // SAFETY: poll owns two initialized entries for the live pipes. A negative fd disables a closed stream.
            let ready = unsafe {
                libc::poll(
                    poll.as_mut_ptr(),
                    2,
                    left.min(SIGNAL_INTERVAL).as_millis().max(1) as i32,
                )
            };
            if ready < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err.into());
            }
            for (i, p) in poll.iter_mut().enumerate() {
                if p.revents == 0 || p.fd < 0 {
                    continue;
                }
                let n = match pipes[i].read(&mut buf) {
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.into()),
                };
                if n == 0 {
                    let first = events.mark();
                    p.fd = -1;
                    output[i].eof = Some((first, events.mark()));
                    continue;
                }
                if budget.is_some() && n > LIMIT - output[i].bytes.len() {
                    return Err(format!("process output exceeded {LIMIT} bytes").into());
                }
                output[i].record(&buf[..n], &mut events);
            }
        }
    };
    let result = read();
    if result.is_err() {
        // Keep the leader unreaped until the group has received its signals.
        // Forward a caller's signal before forcing any remaining writers to stop.
        let group = -(child.id() as i32);
        let signal = interrupted.load(Ordering::SeqCst) as i32;
        if signal != 0 {
            // SAFETY: the child leads the private group created by process_group(0).
            if unsafe { libc::kill(group, signal) } == 0 {
                std::thread::sleep(SIGNAL_INTERVAL);
            }
        }
        // SAFETY: the group leader's PID is still reserved.
        let sent = unsafe { libc::kill(group, libc::SIGKILL) };
        if sent != 0 && io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH) {
            child.kill()?;
        }
        child.wait()?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // Invoked only as an isolated pipe writer by the two tests below.
    #[test]
    fn silent_compiler() {
        if env!("CARGO_PKG_NAME") == std::env::var("MOCK_SILENT_COMPILER").unwrap_or_default() {
            std::thread::sleep(Duration::from_secs(8));
        }
    }

    fn silent() -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "capture::tests::silent_compiler"])
            .env("MOCK_SILENT_COMPILER", env!("CARGO_PKG_NAME"));
        cmd
    }

    #[test]
    fn times_out_even_with_both_pipes_open() {
        let err = capture(
            &mut silent(),
            Some(Duration::from_millis(100)),
            &AtomicUsize::new(0),
        )
        .unwrap_err();
        assert!(err.to_string().starts_with("dotnet timed out after "));
        let report = err.to_string();
        assert!(report.contains("snapshot=non-atomic-before-cleanup"));
        assert!(report.contains("has-exited.before-cleanup=false"));
        assert!(report.contains("stdout.eof=unknown"));
        assert!(report.contains("stderr.bytes.before-cancel=0#"));
        assert!(report.contains("exit-wait=pending"));
        assert!(!report.contains("TaskCanceledException"));
    }

    #[test]
    fn late_read_does_not_rewrite_the_last_pre_cancel_count() {
        let signal = AtomicUsize::new(0);
        let mut events = Events {
            sequence: 0,
            deadline: Some(Instant::now() + BUDGET),
            interrupted: &signal,
        };
        let mut out = Pipe::new(&mut events);
        out.record(b"early", &mut events);
        let before = out.lower_bound();
        signal.store(libc::SIGTERM as usize, Ordering::SeqCst);
        out.record(b"late", &mut events);
        assert_eq!(out.lower_bound(), before);
        assert!(before.starts_with("5#"));
        assert!(
            out.describe("stdout")
                .contains("stdout.bytes=9#3(cancel-requested=true)")
        );
        assert_eq!(out.status(), "pending");
        out.eof = Some((events.mark(), events.mark()));
        assert_eq!(out.status(), "completed");
        assert!(out.describe("stdout").contains("stdout.eof=observed"));
    }

    #[test]
    fn interrupts_a_silent_child_before_the_deadline() {
        let interrupted = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                interrupted.store(libc::SIGTERM as usize, Ordering::SeqCst);
            });
            let error =
                capture(&mut silent(), Some(Duration::from_secs(4)), &interrupted).unwrap_err();
            assert_eq!(
                error.downcast_ref::<io::Error>().unwrap().kind(),
                io::ErrorKind::Interrupted
            );
        });
    }
}
