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

pub(super) fn run(
    git: &Path,
    root: &Path,
    args: &[&str],
    fixture: bool,
    timeout: Duration,
) -> Result<Output, Outcome> {
    if !git.is_absolute() {
        return Err(Outcome::Error {
            message: "expected an absolute trusted Git executable".into(),
        });
    }
    let mut child = command(git, root, args, fixture)
        .spawn()
        .map_err(|e| launch_failure(git, root, e))?;
    let deadline = Instant::now() + timeout;
    let result = (|| {
        let out = child
            .stdout
            .as_mut()
            .ok_or_else(|| io::Error::other("missing stdout"))?;
        let err = child
            .stderr
            .as_mut()
            .ok_or_else(|| io::Error::other("missing stderr"))?;
        let stdout = collect(out, err, deadline, timeout)?;
        // Both pipes may close before the child exits. Do not busy-wait or
        // give this part of the command a fresh budget.
        if !exited(Pid::from_child(&child), deadline)? {
            return Err(expired(timeout));
        }
        Ok(stdout)
    })();
    if result.is_err() {
        // No reap before pipe settlement. The leader's PID still identifies
        // this invocation even if it exited while a descendant held a pipe.
        let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
        let _ = child.kill();
    }
    let status = child.wait();
    let stdout = result?;
    let status = status?;
    let exit = status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or_default());
    Ok(Output { exit, stdout })
}

// A non-reaping wait prevents PID reuse until group cleanup and child.wait().
// Use a blocking waiter only when the exit has not yet been observed.
fn exited(pid: Pid, deadline: Instant) -> io::Result<bool> {
    use std::sync::mpsc;
    let wait = |flags| loop {
        match waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | flags,
        ) {
            Err(rustix::io::Errno::INTR) => continue,
            result => {
                return result
                    .map(|status| status.is_some())
                    .map_err(io::Error::from);
            }
        }
    };
    if wait(WaitIdOptions::NOHANG)? {
        return Ok(true);
    }
    std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().spawn_scoped(scope, move || {
            let _ = tx.send(wait(WaitIdOptions::empty()));
        })?;
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Wake the waiter before leaving its scope.
                kill_process_group(pid, Signal::KILL)?;
                Ok(false)
            }
            Err(_) => Err(io::Error::other("Git exit waiter disconnected")),
        }
    })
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
) -> Result<Vec<u8>, Outcome> {
    let mut stdout = Vec::new();
    let mut count = [0usize; 2];
    let mut open = [true; 2];
    let mut buf = [0u8; 8192];
    while open[0] || open[1] {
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
