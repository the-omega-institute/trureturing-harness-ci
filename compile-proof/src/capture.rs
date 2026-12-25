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
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const LIMIT: usize = 16 * 1024 * 1024;
const BUDGET: Duration = Duration::from_secs(300);

pub fn dotnet(
    cwd: &Path,
    engine: &Path,
    args: &[&str],
    interrupted: &AtomicUsize,
) -> Result<(i32, String)> {
    let mut cmd = Command::new("dotnet");
    cmd.args(args)
        .current_dir(cwd)
        .env("ProofEngineAssembly", engine);
    capture(&mut cmd, BUDGET, interrupted)
}

fn capture(
    cmd: &mut Command,
    budget: Duration,
    interrupted: &AtomicUsize,
) -> Result<(i32, String)> {
    if interrupted.load(Ordering::SeqCst) != 0 {
        return Err(io::Error::from(io::ErrorKind::Interrupted).into());
    }
    let mut child = cmd
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + budget;
    let mut read = || -> Result<(i32, String)> {
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let mut poll = [stdout.as_raw_fd(), stderr.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        let pipes: [&mut dyn Read; 2] = [&mut stdout, &mut stderr];
        let mut output = [Vec::new(), Vec::new()];
        let mut buf = [0; 8192];
        loop {
            if interrupted.load(Ordering::SeqCst) != 0 {
                return Err(io::Error::from(io::ErrorKind::Interrupted).into());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("dotnet timed out after {} seconds", budget.as_secs()).into());
            }
            // Wait for both EOFs before reaping. This also bounds inherited pipe writers.
            if poll.iter().all(|p| p.fd < 0) {
                if let Some(status) = child.try_wait()? {
                    let mut text = String::from_utf8_lossy(&output[0]).into_owned();
                    text.push_str(&String::from_utf8_lossy(&output[1]));
                    return Ok((
                        status
                            .code()
                            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
                        text,
                    ));
                }
                std::thread::sleep(left.min(Duration::from_millis(10)));
                continue;
            }
            // SAFETY: poll owns two initialized entries for the live pipes. A negative fd disables a closed stream.
            let ready =
                unsafe { libc::poll(poll.as_mut_ptr(), 2, left.as_millis().clamp(1, 100) as i32) };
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
                    p.fd = -1;
                    continue;
                }
                if n > LIMIT - output[i].len() {
                    return Err(format!("process output exceeded {LIMIT} bytes").into());
                }
                output[i].extend_from_slice(&buf[..n]);
            }
        }
    };
    let result = read();
    if result.is_err() {
        // SAFETY: the unreaped child is the leader of the newly created private group.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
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
            Duration::from_millis(100),
            &AtomicUsize::new(0),
        )
        .unwrap_err();
        assert!(err.to_string().starts_with("dotnet timed out after "));
    }

    #[test]
    fn interrupts_a_silent_child_before_the_deadline() {
        let interrupted = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                interrupted.store(libc::SIGTERM as usize, Ordering::SeqCst);
            });
            let error = capture(&mut silent(), Duration::from_secs(4), &interrupted).unwrap_err();
            assert_eq!(
                error.downcast_ref::<io::Error>().unwrap().kind(),
                io::ErrorKind::Interrupted
            );
        });
    }
}
