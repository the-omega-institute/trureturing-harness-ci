//! GitHub CLI transport for release asset cleanup.

use crate::{Error, Result};
use serde_json::Value;
use std::io::Read;
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use wait_timeout::ChildExt;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);
const REAP_TIMEOUT: Duration = Duration::from_secs(2);
const TIMEOUT_MESSAGE: &str = "gh api request timed out";

pub(crate) fn request(args: &[&str], missing_ok: bool) -> Result<Option<Value>> {
    let error = |detail| Error::UploadRequest {
        method: match args {
            [_, "--method", "DELETE"] => "DELETE",
            ["graphql", ..] => "POST",
            _ => "GET",
        },
        path: args[0].to_owned(),
        detail,
    };
    let (status, [stdout, stderr]) = capture(args).map_err(|e| error(e.to_string()))?;
    if !status.success() {
        let code = std::str::from_utf8(&stderr)
            .ok()
            .and_then(|s| s.trim_end().strip_suffix(')'))
            .and_then(|s| s.rsplit_once("(HTTP "))
            .map(|(_, code)| code)
            .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()));
        if missing_ok && status.code().is_some() && code == Some("404") {
            return Ok(None);
        }
        return Err(error(match code {
            Some(code) => format!("HTTP {code}, {status}"),
            None => status.to_string(),
        }));
    }

    // The cleanup controller sends this DELETE without response headers.
    if stdout.trim_ascii().is_empty() && matches!(args, [_, "--method", "DELETE"]) {
        return Ok(Some(Value::Null));
    }
    let value: Value =
        serde_json::from_slice(&stdout).map_err(|_| error("invalid JSON response".into()))?;
    if value.is_null() {
        return Err(error("null JSON response".into()));
    }
    Ok(Some(value))
}

fn capture(args: &[&str]) -> Result<(ExitStatus, [Vec<u8>; 2])> {
    // Socket receivers can be shut down to release both readers even when
    // another process still holds one of the child's output descriptors.
    let (stdout, child_stdout) = UnixStream::pair()?;
    let (stderr, child_stderr) = UnixStream::pair()?;
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let mut child = Command::new("gh")
        .arg("api")
        .args(args)
        .env("GH_HOST", "github.com")
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(child_stdout)))
        .stderr(Stdio::from(OwnedFd::from(child_stderr)))
        .spawn()?;

    thread::scope(|scope| {
        let result: Result<_> = (|| {
            let (completed, output) = mpsc::channel();
            for (index, mut stream) in [&stdout, &stderr].into_iter().enumerate() {
                let completed = completed.clone();
                thread::Builder::new().spawn_scoped(scope, move || {
                    let mut bytes = Vec::new();
                    let read = stream.read_to_end(&mut bytes).map(|_| bytes);
                    let _ = completed.send((index, read));
                })?;
            }
            drop(completed);

            let mut streams = [Vec::new(), Vec::new()];
            for _ in 0..streams.len() {
                let (index, read) = output
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(|error| match error {
                        mpsc::RecvTimeoutError::Timeout => Error::Upload(TIMEOUT_MESSAGE),
                        mpsc::RecvTimeoutError::Disconnected => {
                            Error::Upload("gh api output capture stopped")
                        }
                    })?;
                streams[index] = read?;
            }
            let status = child
                .wait_timeout(deadline.saturating_duration_since(Instant::now()))?
                .filter(|_| Instant::now() < deadline)
                .ok_or(Error::Upload(TIMEOUT_MESSAGE))?;
            Ok((status, streams))
        })();

        if result.is_err() {
            let _ = stdout.shutdown(Shutdown::Read);
            let _ = stderr.shutdown(Shutdown::Read);
            // Reap even if the child exited before the kill reached it.
            let _ = child.kill();
            if child.wait_timeout(REAP_TIMEOUT)?.is_none() {
                return Err(Error::Upload("gh api child could not be reaped"));
            }
        }
        result
    })
}
