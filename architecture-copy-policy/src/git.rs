//! Unix Git boundary. Keep both pipes live until the verdict. In particular,
//! a failed reader must stop the command before a full pipe becomes a timeout.
use super::{FailureKind, Outcome, Output, policy};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use std::{
    io::{self, Read},
    os::{
        fd::AsFd,
        unix::process::{CommandExt, ExitStatusExt},
    },
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

fn command(git: &Path, root: &Path, args: &[&str], fixture: bool) -> Command {
    let mut cmd = Command::new(git);
    cmd.current_dir(root)
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    // Never redirect a fixture's init, add or commit into a parent's
    // repository, index or object store. The fact keeps its Git environment.
    if fixture {
        // Configuration selection (including GIT_CONFIG_GLOBAL=/dev/null)
        // affects which untracked files Git can see. Preserve it on every call.
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_IMPLICIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_QUARANTINE_PATH",
            "GIT_SHALLOW_FILE",
            "GIT_GRAFT_FILE",
            "GIT_REPLACE_REF_BASE",
            "GIT_NO_REPLACE_OBJECTS",
            "GIT_NAMESPACE",
            "GIT_PREFIX",
        ] {
            cmd.env_remove(key);
        }
    }
    cmd
}

fn launch_failure(git: &Path, root: &Path, error: io::Error) -> Outcome {
    let raw = error.to_string();
    let native = error.raw_os_error();
    let message = match native {
        Some(code) => {
            let reason = raw
                .strip_suffix(&format!(" (os error {code})"))
                .unwrap_or(&raw);
            format!(
                "System.ComponentModel.Win32Exception : An error occurred trying to start process '{}' with working directory '{}'. {reason}",
                git.display(),
                root.display()
            )
        }
        None => format!(
            "could not start {} in {}: {raw}",
            git.display(),
            root.display()
        ),
    };
    policy::launch_failure(native.is_some(), message)
}

pub(super) fn check_cancelled(cancelled: Option<&AtomicUsize>) -> Result<(), Outcome> {
    if cancelled.is_some_and(|signal| signal.load(Ordering::SeqCst) != 0) {
        return Err(policy::interrupted());
    }
    Ok(())
}

// The caller may receive the signal on another thread. Bound each blocking
// wait when supervised, without changing the command's absolute deadline.
fn wait_slice(remaining: Duration, cancelled: Option<&AtomicUsize>) -> Duration {
    if cancelled.is_some() {
        remaining.min(Duration::from_millis(25))
    } else {
        remaining
    }
}

pub(super) fn run(
    git: &Path,
    root: &Path,
    args: &[&str],
    fixture: bool,
    timeout: Duration,
    cancelled: Option<&AtomicUsize>,
) -> Result<Output, Outcome> {
    if !git.is_absolute() {
        return Err(Outcome::Error {
            message: "expected an absolute trusted Git executable".into(),
        });
    }
    let mut cmd = command(git, root, args, fixture);
    check_cancelled(cancelled)?;
    let mut child = cmd.spawn().map_err(|e| launch_failure(git, root, e))?;
    let deadline = Instant::now() + timeout;
    let pid = Pid::from_child(&child);
    let result = std::thread::scope(|scope| {
        let result = (|| {
            let out = child
                .stdout
                .as_mut()
                .ok_or_else(|| io::Error::other("missing stdout"))?;
            let err = child
                .stderr
                .as_mut()
                .ok_or_else(|| io::Error::other("missing stderr"))?;
            let stdout = collect(out, err, deadline, timeout, cancelled, Some(pid))?;
            // Both pipes may close before the child exits. Do not busy-wait or
            // give this part of the command a fresh budget.
            if !exited(scope, pid, deadline, cancelled)? {
                return Err(expired(timeout));
            }
            check_cancelled(cancelled)?;
            Ok(stdout)
        })();
        // Git may have exited while a helper with closed pipes is still
        // writing. Stop the group before reaping its leader. On error this
        // also wakes the blocking exit waiter before the scope joins it.
        if result.is_ok() || observe(pid, WaitIdOptions::NOHANG).is_ok() {
            let _ = kill_process_group(pid, Signal::KILL);
            if result.is_err() {
                let _ = child.kill();
            }
        }
        result
    });
    let status = child.wait();
    let stdout = result?;
    let status = status?;
    let exit = status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or_default());
    Ok(Output { exit, stdout })
}

fn observe(pid: Pid, flags: WaitIdOptions) -> io::Result<Option<rustix::process::WaitIdStatus>> {
    loop {
        match waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | flags,
        ) {
            Err(rustix::io::Errno::INTR) => continue,
            result => return result.map_err(io::Error::from),
        }
    }
}

// A non-reaping wait prevents PID reuse until group cleanup and child.wait().
// Use a blocking waiter only when the exit has not yet been observed.
fn exited<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    pid: Pid,
    deadline: Instant,
    cancelled: Option<&AtomicUsize>,
) -> Result<bool, Outcome> {
    use std::sync::mpsc;
    let wait = move |flags| observe(pid, flags).map(|status| status.is_some());
    check_cancelled(cancelled)?;
    if wait(WaitIdOptions::NOHANG)? {
        return Ok(true);
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().spawn_scoped(scope, move || {
        let _ = tx.send(wait(WaitIdOptions::empty()));
    })?;
    loop {
        check_cancelled(cancelled)?;
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait_slice(left, cancelled)) {
            Ok(result) => return Ok(result?),
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(false),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("Git exit waiter disconnected").into());
            }
        }
    }
}

fn expired(timeout: Duration) -> Outcome {
    Outcome::Skipped {
        message: format!(
            "infrastructure-hang-guard expired for git: git timed out after {} seconds",
            timeout.as_secs()
        ),
    }
}

pub(super) fn collect(
    out: &mut (impl Read + AsFd),
    err: &mut (impl Read + AsFd),
    deadline: Instant,
    budget: Duration,
    cancelled: Option<&AtomicUsize>,
    mut leader: Option<Pid>,
) -> Result<Vec<u8>, Outcome> {
    let mut stdout = Vec::new();
    let mut count = [0usize; 2];
    let mut open = [true; 2];
    let mut buf = [0u8; 8192];
    while open[0] || open[1] {
        check_cancelled(cancelled)?;
        if let Some(pid) = leader
            && let Some(status) = observe(pid, WaitIdOptions::NOHANG)?
        {
            leader = None;
            if status.terminating_signal().is_some() {
                let _ = kill_process_group(pid, Signal::KILL);
            }
        }
        let ready = {
            let mut fds = Vec::with_capacity(2);
            if open[0] {
                fds.push(PollFd::new(out, PollFlags::IN));
            }
            if open[1] {
                fds.push(PollFd::new(err, PollFlags::IN));
            }
            let left = deadline
                .checked_duration_since(Instant::now())
                .ok_or_else(|| expired(budget))?;
            let left = if leader.is_some() {
                left.min(Duration::from_millis(25))
            } else {
                wait_slice(left, cancelled)
            };
            let timeout = Timespec {
                tv_sec: left.as_secs() as _,
                tv_nsec: left.subsec_nanos().into(),
            };
            match poll(&mut fds, Some(&timeout)) {
                Err(rustix::io::Errno::INTR) | Ok(0) => continue,
                Err(e) => return Err(io::Error::from(e).into()),
                Ok(_) => [
                    open[0] && !fds[0].revents().is_empty(),
                    open[1] && !fds[usize::from(open[0])].revents().is_empty(),
                ],
            }
        };
        for i in 0..2 {
            if !ready[i] {
                continue;
            }
            let read = if i == 0 {
                out.read(&mut buf)
            } else {
                err.read(&mut buf)
            };
            let n = match read {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            if !policy::fits(count[i], n) {
                return Err(Outcome::Failed {
                    kind: FailureKind::InvalidOperation,
                    message: format!("process output exceeded {} bytes", policy::LIMIT),
                });
            }
            count[i] += n;
            open[i] = n != 0;
            if i == 0 {
                stdout.extend_from_slice(&buf[..n]);
            }
        }
    }
    Ok(stdout)
}
