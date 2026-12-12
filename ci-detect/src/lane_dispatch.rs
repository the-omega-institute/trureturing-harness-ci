//! Translate research lane seat names into the identities accepted by the released runner.
use crate::policy::next_lane_attempt;
use sha2::{Digest, Sha256};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const ROLES: [&str; 5] = ["probe", "build", "arch", "qual", "tests"];

pub struct Seat {
    pub label: OsString,
    pub historical: OsString,
    pub id: String,
    pub stage: &'static str,
}

impl Seat {
    pub fn new(prefix: &OsStr, lane: &OsStr, role: &str) -> Option<Self> {
        let (start, end, stage) = match role {
            "probe" => ("probe-", "", "thinking"),
            "build" => ("b-", "", "implementation"),
            "arch" => ("rev-", "-arch", "review"),
            "qual" => ("rev-", "-qual", "review"),
            "tests" => ("rev-", "-tests", "review"),
            _ => return None,
        };
        let mut label = OsString::from(start);
        label.push(lane);
        label.push(end);
        let mut historical = prefix.to_owned();
        historical.push("-");
        historical.push(&label);
        // Unix arguments cannot contain NUL. Separate the fields so a hyphenated
        // prefix or lane cannot alias another operator's role.
        let mut digest = Sha256::new();
        for field in [
            b"research-lane-v1".as_slice(),
            prefix.as_bytes(),
            lane.as_bytes(),
            role.as_bytes(),
        ] {
            digest.update(field);
            digest.update([0]);
        }
        let id = digest.finalize()[..12]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Some(Self {
            label,
            historical,
            id,
            stage,
        })
    }
}

pub struct Roots {
    pub historical: PathBuf,
    pub runner: PathBuf,
}

impl Roots {
    pub fn from_env() -> Self {
        let configured = |key| {
            env::var_os(key)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let override_root = configured("LANE_RUNS_ROOT");
        let historical = override_root.clone().unwrap_or_else(|| {
            configured("TMPDIR")
                .unwrap_or_else(|| PathBuf::from("/tmp"))
                .join("consensus-rnd/sshx")
        });
        let runner = override_root
            .or_else(|| configured("SSHX_HOME"))
            .or_else(|| configured("HOME").map(|home| home.join(".sshx")))
            .unwrap_or_else(|| historical.clone());
        Self { historical, runner }
    }
}

fn highest_attempt(directory: &Path) -> io::Result<u64> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut highest = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(digits) = name.to_str().and_then(|s| s.strip_prefix("attempt-")) else {
            continue;
        };
        if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) && entry.path().is_dir()
        {
            let n = digits.parse::<u64>().map_err(io::Error::other)?;
            highest = highest.max(n);
        }
    }
    Ok(highest)
}

fn forward(stream: impl BufRead, mut output: impl Write) -> io::Result<bool> {
    let mut stream = stream;
    let mut line = Vec::new();
    let mut accepted = false;
    loop {
        line.clear();
        if stream.read_until(b'\n', &mut line)? == 0 {
            return Ok(accepted);
        }
        output.write_all(&line)?;
        output.flush()?;
        accepted = line.strip_suffix(b"\n").unwrap_or(&line) == b"RUNNER_EXIT=0";
    }
}

pub fn dispatch(
    host: &Path,
    seat: &Seat,
    roots: &Roots,
    brief: &Path,
    worktree: &Path,
) -> io::Result<()> {
    if !brief.is_file() || !worktree.is_dir() {
        let (message, path) = if !brief.is_file() {
            ("brief not found", brief)
        } else {
            ("worktree not found", worktree)
        };
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{message}: {}", path.display()),
        ));
    }
    if Path::new(&seat.historical).file_name() != Some(&seat.historical)
        || !roots.runner.is_absolute()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected one flight name and an absolute run root",
        ));
    }
    let prior = highest_attempt(&roots.historical.join(&seat.historical))?;
    let issued = highest_attempt(&roots.runner.join(&seat.id))?;
    let attempt =
        next_lane_attempt(prior, issued).ok_or_else(|| io::Error::other("attempt overflow"))?;
    eprintln!(
        "lane: dispatching {} as {} attempt {} stage={} worktree={}",
        seat.historical.to_string_lossy(),
        seat.id,
        attempt,
        seat.stage,
        worktree.display()
    );
    let mut child = Command::new("bash")
        .arg(host.join("tools/scripts/agent/seat/dispatch.sh"))
        .arg(&seat.id)
        .arg(attempt.to_string())
        .arg(brief)
        .arg(worktree)
        .args([seat.stage, "0", "10"])
        .env("SSHX_HOME", &roots.runner)
        .stdout(Stdio::piped())
        .spawn()?;
    let stream = child.stdout.take().expect("piped dispatcher stdout");
    let last = forward(BufReader::new(stream), io::stdout().lock());
    let status = child.wait()?;
    if status.success() && last? {
        return Ok(());
    }
    Err(io::Error::other(
        "seat dispatcher or runner did not complete successfully",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn issued_ids_distinguish_the_session_lane_and_five_roles() {
        let seat = |prefix: &str, lane: &str, role: &str| {
            Seat::new(OsStr::new(prefix), OsStr::new(lane), role).unwrap()
        };
        let ids: HashSet<_> = ROLES
            .iter()
            .map(|role| seat("session", "a030101", role).id)
            .collect();
        assert_eq!(ids.len(), 5);
        assert!(ids.iter().all(|id| {
            id.len() == 24
                && id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }));
        let first = seat("prefix-b-one", "two", "build");
        let second = seat("prefix", "one-b-two", "build");
        assert_eq!(first.historical, second.historical);
        assert_ne!(first.id, second.id);
        assert_eq!(first.id, seat("prefix-b-one", "two", "build").id);
    }

    #[test]
    fn retries_continue_past_existing_directories_even_without_results() {
        let tmp = tempfile::tempdir().unwrap();
        for entry in ["attempt-2", "attempt-10", "attempt-no-result"] {
            fs::create_dir(tmp.path().join(entry)).unwrap();
        }
        fs::write(tmp.path().join("attempt-20"), b"other file").unwrap();
        assert_eq!(highest_attempt(tmp.path()).unwrap(), 10);
        assert_eq!(highest_attempt(&tmp.path().join("missing")).unwrap(), 0);
    }

    #[test]
    fn the_final_runner_marker_controls_dispatch_success() {
        for (log, expected) in [
            (b"FLIGHT flight attempt=1\nRUNNER_EXIT=0\n".as_slice(), true),
            (
                b"FLIGHT flight attempt=1\nRUNNER_EXIT=64\n".as_slice(),
                false,
            ),
            (b"RUNNER_EXIT=0\nDISPATCH_FAIL\n".as_slice(), false),
            (b"".as_slice(), false),
        ] {
            let mut echoed = Vec::new();
            assert_eq!(forward(log, &mut echoed).unwrap(), expected);
            assert_eq!(echoed, log);
        }
    }
}
