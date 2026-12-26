//! Stream the stage listing. Cap diagnostics and the untracked inventory read.
use crate::{Failure, FailureKind, Result, policy};
use rustix::{
    event::{PollFd, PollFlags, poll},
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use std::collections::{BTreeSet, HashMap};
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const LIMIT: usize = 64 * 1024 * 1024;
const STAGE: &[&str] = &["ls-files", "--stage", "-z"];
const OTHERS: &[&str] = &["ls-files", "--others", "--exclude-standard", "-z"];
pub(crate) type Sink<'a> = dyn FnMut(&[u8]) -> Result<()> + 'a;
pub(crate) trait Git {
    fn run(&self, root: &Path, args: &[&str], receive: &mut Sink<'_>) -> Result<(bool, Vec<u8>)>;
}
pub(crate) struct System<'a>(pub &'a Path, pub Option<&'a AtomicUsize>);

fn io_error(e: io::Error) -> Failure {
    Failure::new(FailureKind::Io, format!("git: {e}"))
}
fn bounded(buffer: &mut Vec<u8>, chunk: &[u8]) -> Result<()> {
    if chunk.len() > LIMIT - buffer.len() {
        return Err(Failure::invalid(format!(
            "process output exceeded {LIMIT} bytes"
        )));
    }
    buffer.extend_from_slice(chunk);
    Ok(())
}

impl Git for System<'_> {
    fn run(&self, root: &Path, args: &[&str], receive: &mut Sink<'_>) -> Result<(bool, Vec<u8>)> {
        capture_until(
            Command::new(self.0).current_dir(root).args(args),
            root,
            receive,
            self.1,
        )
    }
}

/// The three queries precede the per-case inventories. In particular a
/// path staged for deletion may also appear in the untracked listing.
#[derive(Clone, Copy, Debug)]
pub enum ToolListing {
    Cached,
    Removed,
    Untracked,
}

impl ToolListing {
    /// Keep the original -C invocation, including the caller's working
    /// directory. Consume stdout only after a successful exit.
    pub fn paths(self, git: &Path, root: &Path) -> Result<BTreeSet<String>> {
        self.paths_cancellable(git, root, &AtomicUsize::new(0))
    }

    /// As for paths, but stop and reap Git on caller cancellation.
    pub fn paths_cancellable(
        self,
        git: &Path,
        root: &Path,
        cancelled: &AtomicUsize,
    ) -> Result<BTreeSet<String>> {
        let args: &[&str] = match self {
            Self::Cached => &["ls-files", "--cached", "-z", "--", "tools"],
            Self::Removed => &[
                "diff",
                "--cached",
                "--no-renames",
                "--diff-filter=D",
                "--name-only",
                "-z",
                "--",
                "tools",
            ],
            Self::Untracked => &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                "tools",
            ],
        };
        let mut bytes = Vec::new();
        let (ok, stderr) = capture_until(
            Command::new(git).arg("-C").arg(root).args(args),
            root,
            &mut |part| {
                bytes.extend_from_slice(part);
                Ok(())
            },
            Some(cancelled),
        )?;
        if !ok {
            return Err(Failure::invalid(
                String::from_utf8_lossy(&stderr).into_owned(),
            ));
        }
        bytes
            .split(|byte| *byte == 0)
            .filter(|record| !record.is_empty())
            .map(|record| strict(record).map(String::from))
            .collect()
    }
}

fn capture_until(
    command: &mut Command,
    root: &Path,
    receive: &mut Sink<'_>,
    cancelled: Option<&AtomicUsize>,
) -> Result<(bool, Vec<u8>)> {
    let interrupted = || {
        if cancelled.is_some_and(|flag| flag.load(Ordering::SeqCst) != 0) {
            return Err(io_error(io::ErrorKind::Interrupted.into()));
        }
        Ok(())
    };
    interrupted()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| {
            Failure::new(
                FailureKind::Process,
                format!("git in '{}': {e}", root.display()),
            )
        })?;
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut output = child.stdout.take().unwrap();
    let mut error = child.stderr.take().unwrap();
    let mut diagnostic = Vec::new();
    let mut done = [false; 2];
    let mut buffer = [0u8; 65536];
    let pid = Pid::from_child(&child);
    let observe = || loop {
        match waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        ) {
            Err(rustix::io::Errno::INTR) => continue,
            result => return result,
        }
    };
    let mut exited = false;
    let result = (|| loop {
        interrupted()?;
        if Instant::now() >= deadline {
            return Err(Failure::new(
                FailureKind::Timeout,
                "git timed out after 120 seconds",
            ));
        }
        if !exited && let Some(status) = observe().map_err(|e| io_error(e.into()))? {
            exited = true;
            // Close any pipes inherited by helpers when only Git was
            // signaled. Drain already buffered bytes as usual.
            if status.terminating_signal().is_some() {
                let _ = kill_process_group(pid, Signal::KILL);
            }
        }
        if done == [true, true] {
            if exited {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        let mut fds = Vec::with_capacity(2);
        if !done[0] {
            fds.push(PollFd::new(&output, PollFlags::IN));
        }
        if !done[1] {
            fds.push(PollFd::new(&error, PollFlags::IN));
        }
        let wait = Duration::from_millis(100).try_into().unwrap();
        match poll(&mut fds, Some(&wait)) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(io_error(e.into())),
            Ok(0) => continue,
            Ok(_) => {}
        }
        let stdout = !done[0] && !fds[0].revents().is_empty();
        let stderr = !done[1] && !fds.last().unwrap().revents().is_empty();
        if stdout {
            let n = output.read(&mut buffer).map_err(io_error)?;
            if n == 0 {
                done[0] = true;
            } else {
                receive(&buffer[..n])?;
            }
        }
        if stderr {
            let n = error.read(&mut buffer).map_err(io_error)?;
            done[1] = n == 0;
            bounded(&mut diagnostic, &buffer[..n])?;
        }
    })();
    // A helper can close both output streams and outlive a signaled Git.
    // Stop the group while the leader still reserves its process ID.
    if exited || observe().is_ok() {
        let _ = kill_process_group(pid, Signal::KILL);
        if result.is_err() && !exited {
            let _ = child.kill();
        }
    }
    let status = child.wait();
    result?;
    Ok((status.map_err(io_error)?.success(), diagnostic))
}

fn strict(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|e| {
        let at = e.valid_up_to();
        let bad = &bytes[at..at + e.error_len().unwrap_or(bytes.len() - at)];
        let escaped: String = bad.iter().map(|b| format!("[{b:02X}]")).collect();
        Failure::new(
            FailureKind::DecoderFallback,
            format!("Unable to translate bytes {escaped} at index {at} from specified code page to Unicode."),
        )
    })
}
fn success((ok, error): (bool, Vec<u8>), fallback: &str) -> Result<()> {
    if ok {
        return Ok(());
    }
    let detail = strict(&error)?.trim();
    Err(Failure::invalid(if detail.is_empty() {
        fallback
    } else {
        detail
    }))
}

fn add(entries: &mut HashMap<String, String>, record: &[u8]) -> Result<()> {
    let tab = record
        .iter()
        .position(|&b| b == b'\t')
        .filter(|&i| i > 0)
        .ok_or_else(|| Failure::invalid("git index emitted invalid metadata"))?;
    let metadata = strict(&record[..tab])?;
    let path = strict(&record[tab + 1..])?;
    let mut fields = metadata.split(' ');
    let mode = fields.next().unwrap();
    let oid = fields.next();
    let stage = fields.next();
    let count = 1
        + usize::from(oid.is_some())
        + usize::from(stage.is_some())
        + usize::from(fields.next().is_some());
    if !policy::accept_record(count, stage == Some("0"), entries.contains_key(path)) {
        return Err(Failure::invalid(format!(
            "unmerged or duplicate repository entry: {path}"
        )));
    }
    entries.insert(path.into(), mode.into());
    Ok(())
}

pub(crate) fn index(root: &Path, git: &dyn Git) -> Result<HashMap<String, String>> {
    let mut entries = HashMap::new();
    let mut carry = Vec::new();
    let result = git.run(root, STAGE, &mut |bytes| {
        for part in bytes.split_inclusive(|b| *b == 0) {
            if let Some(row) = part.strip_suffix(&[0]) {
                if carry.is_empty() {
                    add(&mut entries, row)?;
                } else {
                    carry.extend_from_slice(row);
                    add(&mut entries, &carry)?;
                    carry.clear();
                }
            } else {
                carry.extend_from_slice(part);
            }
        }
        Ok(())
    })?;
    if !carry.is_empty() {
        return Err(Failure::invalid("git index emitted an unterminated entry"));
    }
    success(result, "git ls-files --stage failed")?;
    Ok(entries)
}

pub(crate) fn others(root: &Path, git: &dyn Git) -> Result<Vec<String>> {
    let mut bytes = Vec::new();
    success(
        git.run(root, OTHERS, &mut |part| bounded(&mut bytes, part))?,
        "git command failed",
    )?;
    bytes
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| strict(p).map(String::from))
        .collect()
}
