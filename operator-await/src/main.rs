mod policy;
#[cfg(test)]
mod tests;

use notify::{EventKind, RecursiveMode, Watcher};
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::mpsc;
use std::time::{Duration, Instant};

enum Input {
    Make {
        log: PathBuf,
    },
    Seat {
        flight: OsString,
        attempt: OsString,
        result: PathBuf,
    },
}

impl Input {
    fn path(&self) -> &Path {
        match self {
            Self::Make { log } => log,
            Self::Seat { result, .. } => result,
        }
    }

    fn receipt(&self) -> io::Result<Option<Vec<u8>>> {
        let path = self.path();
        match fs::metadata(path) {
            Ok(meta) if !meta.is_file() => return Ok(None),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(None);
            }
            Err(err) => return Err(err),
            Ok(_) => {}
        }
        match self {
            Self::Seat { .. } => {
                let status = fs::read(path.with_file_name("status.json")).unwrap_or_default();
                let pattern = regex::bytes::Regex::new(r#""reason_code": *"[^"\n]*""#).unwrap();
                let matches: Vec<_> = pattern.find_iter(&status).map(|m| m.as_bytes()).collect();
                Ok(Some(matches.join(&b'\n')))
            }
            Self::Make { .. } => {
                let file = match File::open(path) {
                    Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
                    opened => opened?,
                };
                let mut last = None;
                for line in BufReader::new(file).split(b'\n') {
                    let line = line?;
                    if line.starts_with(b"EXIT=") {
                        last = Some(line);
                    }
                }
                Ok(last)
            }
        }
    }

    fn report(&self, code: u8, elapsed: Duration, receipt: Option<Vec<u8>>) -> io::Result<()> {
        let now = Command::new("date").arg("+%H:%M:%S").output()?;
        let time = String::from_utf8_lossy(&now.stdout);
        let name = match self {
            Self::Make { log } => format!("AWAIT_MAKE log={}", log.display()),
            Self::Seat {
                flight, attempt, ..
            } => format!(
                "AWAIT_SEAT flight={} attempt={}",
                flight.to_string_lossy(),
                attempt.to_string_lossy()
            ),
        };
        let mut output = io::stdout().lock();
        if code == 124 {
            let process = match self {
                Self::Make { .. } => OsString::from("make (cover-batch|deposit)"),
                Self::Seat { flight, .. } => flight.clone(),
            };
            let matches = Command::new("pgrep").arg("-f").arg(process).output().ok();
            let pid = matches
                .as_ref()
                .and_then(|v| v.stdout.split(|&b| b == b'\n').next())
                .unwrap_or_default();
            writeln!(
                output,
                "{name} state=deadline at={} pid={}",
                time.trim(),
                String::from_utf8_lossy(pid)
            )?;
        } else {
            writeln!(
                output,
                "{name} state=done at={} elapsed={}s",
                time.trim(),
                elapsed.as_secs()
            )?;
            if let Some(message) = receipt.filter(|s| !s.is_empty()) {
                output.write_all(&message)?;
                output.write_all(b"\n")?;
            }
        }
        Ok(())
    }
}

fn error(message: impl ToString) -> io::Error {
    io::Error::other(message.to_string())
}

// Watch the nearest existing directory and its parent, then inspect the receipt.
// If a missing directory appears or the directory is renamed, move the watch on that event.
fn closest_directory(path: &Path) -> io::Result<&Path> {
    path.parent()
        .and_then(|parent| parent.ancestors().find(|p| p.is_dir()))
        .ok_or_else(|| error("no existing parent directory"))
}

fn subscribe(
    path: &Path,
) -> io::Result<(
    notify::RecommendedWatcher,
    mpsc::Receiver<notify::Result<notify::Event>>,
    &Path,
)> {
    let directory = closest_directory(path)?;
    let (tx, rx) = mpsc::channel();
    let mut observer = notify::recommended_watcher(tx).map_err(error)?;
    if let Some(ancestor) = directory.parent() {
        observer
            .watch(ancestor, RecursiveMode::NonRecursive)
            .map_err(error)?;
    }
    if directory.is_dir() {
        match observer.watch(directory, RecursiveMode::NonRecursive) {
            Err(e) if directory.exists() => return Err(error(e)),
            _ => {}
        }
    }
    // A direct file watch catches changes through a symlink to a separate directory.
    if path.is_file() {
        if let Err(e) = observer.watch(path, RecursiveMode::NonRecursive) {
            if path.exists() {
                return Err(error(e));
            }
        }
    }
    Ok((observer, rx, directory))
}

fn next_change(
    events: &mpsc::Receiver<notify::Result<notify::Event>>,
    path: &Path,
    started: Instant,
    timeout: Duration,
) -> io::Result<bool> {
    loop {
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Ok(false);
        }
        match events.recv_timeout(remaining) {
            Ok(Ok(event)) if matches!(event.kind, EventKind::Access(_)) => continue,
            Ok(Ok(event))
                if event.need_rescan() || event.paths.iter().any(|p| path.starts_with(p)) =>
            {
                return Ok(true);
            }
            Ok(Ok(_)) => {}
            Ok(Err(e)) => return Err(error(e)),
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(false),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(error("filesystem event channel closed"));
            }
        }
    }
}

fn execute(input: Input, timeout: Duration) -> io::Result<u8> {
    let started = Instant::now();
    let path = std::path::absolute(input.path())?;
    loop {
        let (_watcher, events, directory) = subscribe(&path)?;
        let receipt = input.receipt()?;
        if let Some(code) = policy::observation(receipt.is_some(), started.elapsed() >= timeout) {
            input.report(code, started.elapsed(), receipt)?;
            return Ok(code);
        }
        // A missing directory can be created between selecting it and arming its parent.
        if closest_directory(&path)? == directory {
            next_change(&events, &path, started, timeout)?;
        }
    }
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let verb = args.next();
    let value = args.next().filter(|v| !v.is_empty());
    let input = match verb.as_deref().and_then(|v| v.to_str()) {
        Some("make") => match value {
            Some(log) => Input::Make { log: log.into() },
            None => {
                eprintln!("required: logfile");
                return ExitCode::from(1);
            }
        },
        Some("seat") => {
            let Some(flight) = value else {
                eprintln!("required: flight-id");
                return ExitCode::from(1);
            };
            let Some(tmp) = env::var_os("TMPDIR") else {
                eprintln!("required: TMPDIR");
                return ExitCode::from(1);
            };
            let attempt = args
                .next()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| OsString::from("1"));
            let mut name = OsString::from("attempt-");
            name.push(&attempt);
            let result = PathBuf::from(tmp)
                .join("consensus-rnd/sshx")
                .join(&flight)
                .join(name)
                .join("result.json");
            Input::Seat {
                flight,
                attempt,
                result,
            }
        }
        _ => {
            eprintln!(
                "usage: trureturing-operator-await {{seat <flight> [attempt] | make <logfile>}}"
            );
            return ExitCode::from(2);
        }
    };
    let seconds = env::var("AWAIT_DEADLINE")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "5400".to_string());
    let Ok(seconds) = seconds.parse::<i64>() else {
        eprintln!("invalid AWAIT_DEADLINE");
        return ExitCode::from(1);
    };
    match execute(input, Duration::from_secs(seconds.max(0) as u64)) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("cannot consume completion notification: {err}");
            ExitCode::from(1)
        }
    }
}
