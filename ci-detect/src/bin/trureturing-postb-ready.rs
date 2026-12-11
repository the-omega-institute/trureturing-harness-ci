use serde::Deserialize;
use std::{
    env, fs, io,
    io::Write,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Stdio},
};
use trureturing_ci_detect::policy::review_brief_ready;

struct Failure(u8, String);
type Result<T> = std::result::Result<T, Failure>;

fn failure(code: u8, kind: &str, value: impl std::fmt::Display) -> Failure {
    Failure(code, format!("PIPELINE_{kind} {value}"))
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        failure(16, "IO_ERROR", e)
    }
}

fn exit_for(status: ExitStatus) -> u8 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)) as u8
}

fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn need_tool(name: &str) -> Result<()> {
    if env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|dir| {
        fs::metadata(dir.join(name))
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }) {
        return Ok(());
    }
    Err(failure(12, "TOOL_MISSING", name))
}

fn readable(path: &Path) -> Result<fs::File> {
    if let Ok(file) = fs::File::open(path)
        && file.metadata()?.is_file()
    {
        return Ok(file);
    }
    Err(failure(11, "INPUT_MISSING", path.display()))
}

fn main_checkout(repo: &Path) -> Result<PathBuf> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()?;
    let first = output.stdout.split(|b| *b == 0).next().unwrap_or_default();
    let path = first
        .strip_prefix(b"worktree ")
        .filter(|_| output.status.success())
        .ok_or_else(|| failure(16, "MAIN_CHECKOUT", "cannot read first worktree"))?;
    let main = PathBuf::from(std::ffi::OsStr::from_bytes(path));
    if !main.is_dir()
        || output
            .stdout
            .split(|b| *b == 0)
            .take_while(|v| !v.is_empty())
            .any(|v| v == b"bare")
    {
        return Err(failure(
            11,
            "MAIN_CHECKOUT",
            "first worktree is not a non-bare checkout",
        ));
    }
    Ok(main)
}

fn run_logged(command: &mut Command, path: &Path) -> Result<ExitStatus> {
    let out = fs::File::create(path)?;
    Ok(command.stdout(out.try_clone()?).stderr(out).status()?)
}

fn watch(main: &Path, logs: &Path, lane: &str, pr: &str) -> Result<()> {
    let res = Command::new("gh")
        .current_dir(main)
        .args([
            "pr",
            "view",
            pr,
            "--json",
            "headRefOid",
            "-q",
            ".headRefOid",
        ])
        .stderr(Stdio::inherit())
        .output()?;
    if !res.status.success() {
        return Err(failure(16, "GH_ERROR", "cannot read PR head"));
    }
    let output = String::from_utf8_lossy(&res.stdout);
    let head = output.trim_end_matches('\n');
    if head.len() != 40 || !head.bytes().all(lower_hex) {
        return Err(failure(13, "BAD_HEAD", head));
    }
    let path = logs.join(format!("prwatch-{lane}-postb.log"));
    let mut command = Command::new("make");
    command
        .current_dir(main)
        .args(["pr-watch", &format!("PR={pr}"), &format!("HEAD_SHA={head}")]);
    if !run_logged(&mut command, &path)?.success() {
        return Err(failure(16, "WATCH_FAILED", pr));
    }
    let bytes = fs::read(path)?;
    let line = bytes
        .split(|b| *b == b'\n')
        .rev()
        .find(|s| {
            s.windows(b"PR_WATCH_RESULT".len())
                .any(|w| w == b"PR_WATCH_RESULT")
        })
        .ok_or_else(|| Failure(1, String::new()))?;
    io::stdout().write_all(line)?;
    println!();
    let line = String::from_utf8_lossy(line);
    if !line.contains("outcome=green") {
        return Err(failure(13, "NOT_GREEN", line));
    }
    Ok(())
}

fn lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}

fn last_flight(logs: &Path, lane: &str) -> Result<String> {
    let prefix = format!("implb-{lane}-r");
    let mut files = Vec::new();
    for item in fs::read_dir(logs)? {
        let entry = item?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&prefix) && name.ends_with(".log") {
            files.push(entry.path());
        }
    }
    files.sort();
    let mut flight = None;
    for file in files {
        let text = fs::read_to_string(file)?;
        for (start, marker) in text.match_indices("FLIGHT ") {
            let tail = &text[start + marker.len()..];
            let n = tail.bytes().take_while(|b| lower_hex(*b)).count();
            if n > 0 {
                flight = Some(tail[..n].to_owned());
            }
        }
    }
    let value = flight.ok_or_else(|| Failure(11, String::new()))?;
    if value.len() != 24 {
        return Err(failure(16, "DATA_ERROR", "invalid flight id"));
    }
    Ok(value)
}

fn latest_result(flights: &Path, flight: &str) -> Result<PathBuf> {
    let entries = match fs::read_dir(flights.join(flight)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(failure(11, "INPUT_MISSING", flight));
        }
        Err(e) => return Err(e.into()),
    };
    let mut latest = None;
    for item in entries {
        let entry = item?;
        let name = entry.file_name();
        let Some(digits) = name.to_str().and_then(|s| s.strip_prefix("attempt-")) else {
            continue;
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let result = entry.path().join("result.json");
        if !result.is_file() {
            continue;
        }
        // Attempt numbers are unbounded. Break equal numeric ties by the recorded path.
        let number = digits.trim_start_matches('0');
        let candidate = (number.len(), number.to_owned(), result);
        if latest.as_ref().is_none_or(|prior| candidate > *prior) {
            latest = Some(candidate);
        }
    }
    latest
        .map(|(_, _, path)| path)
        .ok_or_else(|| failure(11, "INPUT_MISSING", flight))
}

#[derive(Deserialize)]
struct Lane {
    branch: String,
    worktree: PathBuf,
}

fn run() -> Result<()> {
    need_tool("git")?;
    let cwd = env::current_dir()?;
    let repo = env::var_os("TRURETURING_RESEARCH_REPOSITORY")
        .map(PathBuf::from)
        .unwrap_or_else(|| cwd.clone());
    if let Ok(prefix) = env::var("OP_NAME_PREFIX")
        && !prefix.is_empty()
        && !valid_name(&prefix)
    {
        return Err(failure(13, "INVALID_NAME", prefix));
    }
    for (key, fallback) in [("OP_POLL_SECONDS", "30"), ("OP_LOCK_ROUNDS", "120")] {
        let value = env::var(key).unwrap_or_default();
        let value = if value.is_empty() { fallback } else { &value };
        if !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(failure(
                13,
                "INVALID_INPUT",
                format!("{key} must be a nonnegative integer"),
            ));
        }
    }
    let scratch = env::var_os("OP_SCRATCH")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| failure(11, "INPUT_MISSING", "OP_SCRATCH"))?;
    let scratch = cwd.join(scratch);
    for dir in ["briefs", "results", "logs", "preset", "waiters"] {
        fs::create_dir_all(scratch.join(dir)).map_err(|_| failure(16, "IO_ERROR", "OP_SCRATCH"))?;
    }
    let scratch = scratch.canonicalize()?;
    let main = main_checkout(&repo)?;
    let args = env::args().skip(1).collect::<Vec<_>>();
    let [lane, pr] = args.as_slice() else {
        return Err(failure(10, "USAGE", "postb3.sh LANE PR"));
    };
    if !valid_name(lane) {
        return Err(failure(13, "INVALID_NAME", lane));
    }
    if pr.is_empty() || !pr.bytes().all(|b| b.is_ascii_digit()) {
        return Err(failure(
            13,
            "INVALID_INPUT",
            "PR must be a nonnegative integer",
        ));
    }
    need_tool("gh")?;
    need_tool("make")?;
    let lane_file = scratch.join("lanes").join(format!("{lane}.json"));
    let target = lane_file.with_extension("target.md");
    readable(&lane_file)?;
    readable(&target)?;
    let logs = scratch.join("logs");
    watch(&main, &logs, lane, pr)?;
    let fetch = Command::new("git")
        .current_dir(&main)
        .args([
            "fetch",
            "-q",
            "origin",
            "dev",
            &format!("+refs/pull/{pr}/head:refs/remotes/pr/{pr}"),
        ])
        .status()?;
    if !fetch.success() {
        return Err(Failure(exit_for(fetch), String::new()));
    }
    let flight = last_flight(&logs, lane)?;
    let flights = env::var_os("SSHX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".sshx")))
        .ok_or_else(|| failure(11, "INPUT_MISSING", "SSHX_HOME"))?;
    let result = latest_result(&cwd.join(flights), &flight)?;
    let metadata: Lane = serde_json::from_reader(readable(&lane_file)?)
        .map_err(|e| Failure(1, format!("{}: {e}", lane_file.display())))?;
    let render_log = logs.join(format!("genreview-{lane}.log"));
    let mut render = Command::new("trureturing-scribe");
    render
        .current_dir(&main)
        .env("OP_SCRATCH", &scratch)
        .env("SCRIBE_REVIEW_REPOSITORY", &repo)
        .args(["prepare-codex-reviews", lane, pr, &metadata.branch])
        .arg(metadata.worktree)
        .arg(result)
        .arg(target)
        .arg("1");
    let rendered = run_logged(&mut render, &render_log)?;
    if !rendered.success() {
        return Err(Failure(exit_for(rendered), String::new()));
    }
    io::copy(&mut fs::File::open(&render_log)?, &mut io::stdout())?;
    for role in ["architecture", "quality", "tests"] {
        let path = scratch
            .join("briefs")
            .join(format!("review-{lane}-{role}-r1.md"));
        let size = readable(&path)?.metadata()?.len();
        if !review_brief_ready(size) {
            let width = if cfg!(target_os = "macos") { 8 } else { 0 };
            return Err(failure(
                13,
                "NOT_READY",
                format!("{} size={size:width$}", path.display()),
            ));
        }
    }
    println!("READY");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure(code, text)) => {
            if !text.is_empty() {
                eprintln!("{text}");
            }
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latest_log_and_flight_follow_original_lexical_order() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("implb-demo-r10.log"),
            "FLIGHT 111111111111111111111111",
        )
        .unwrap();
        fs::write(
            temp.path().join("implb-demo-r2.log"),
            "FLIGHT 222222222222222222222222\nFLIGHT aaaaaaaaaaaaaaaaaaaaaaaa\nFLIGHT unknown",
        )
        .unwrap();
        assert_eq!(
            last_flight(temp.path(), "demo").ok().as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaa")
        );
    }
    #[test]
    fn completes_the_highest_numeric_attempt_with_a_result() {
        let temp = tempfile::tempdir().unwrap();
        let id = "eeeeeeeeeeeeeeeeeeeeeeee";
        for name in ["attempt-2", "attempt-10", "attempt-100", "attempt-old"] {
            let dir = temp.path().join(id).join(name);
            fs::create_dir_all(&dir).unwrap();
            if name != "attempt-100" {
                fs::write(dir.join("result.json"), "{}").unwrap();
            }
        }
        assert!(
            latest_result(temp.path(), id)
                .ok()
                .unwrap()
                .ends_with("attempt-10/result.json")
        );
        assert!(!review_brief_ready(5000));
        assert!(review_brief_ready(5001));
    }
}
