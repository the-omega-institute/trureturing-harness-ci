use serde::Deserialize;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use trureturing_ci_detect::flight_result::{self, Caller};
use trureturing_ci_detect::lane_dispatch::{self, Roots, Seat};
use trureturing_ci_detect::policy::{first_free_attempt, verdict_preview_length};

const RETRY_LIMIT: usize = 40;

#[derive(Deserialize)]
struct Paths {
    schema_version: u32,
    flight_id: String,
    run_dir: PathBuf,
}

#[derive(Deserialize)]
struct Flight {
    schema_version: u32,
    flight_id: String,
    attempts: Vec<Attempt>,
}

#[derive(Deserialize)]
struct Attempt {
    attempt: Option<serde_json::Number>,
}

fn project<T: serde::de::DeserializeOwned>(
    runner: &OsStr,
    arguments: &[&str],
) -> Result<T, String> {
    let response = Command::new("bash")
        .arg(runner)
        .args(arguments)
        .output()
        .map_err(|e| e.to_string())?;
    if !response.status.success() {
        return Err(String::from_utf8_lossy(&response.stderr).trim().to_owned());
    }
    serde_json::from_slice(&response.stdout).map_err(|e| e.to_string())
}

fn claimed(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

fn next(runner: &OsStr, flight: &str, requested: &str) -> Result<Option<String>, String> {
    // Preserve these arguments for the runner's own usage error and the outer RUNNER_EXIT marker.
    if flight.len() != 24
        || !flight
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || requested.is_empty()
        || !requested.bytes().all(|b| b.is_ascii_digit())
        || requested.bytes().all(|b| b == b'0')
    {
        return Ok(Some(requested.to_owned()));
    }
    let paths: Paths = project(
        runner,
        &[
            "--project-paths",
            "--flight-id",
            flight,
            "--attempt",
            requested,
        ],
    )?;
    if paths.schema_version != 1 || paths.flight_id != flight || !paths.run_dir.is_absolute() {
        return Err("invalid runner path projection".into());
    }
    if !claimed(&paths.run_dir)? {
        return Ok(Some(requested.to_owned()));
    }

    // The historical bound applies only after a collision. An available explicit attempt may exceed it.
    let Some(start) = requested
        .trim_start_matches('0')
        .parse::<usize>()
        .ok()
        .filter(|&n| n < RETRY_LIMIT)
    else {
        return Ok(None);
    };
    let inventory: Flight = project(runner, &["--project-flight", "--flight-id", flight])?;
    if inventory.schema_version != 1 || inventory.flight_id != flight {
        return Err("invalid runner flight projection".into());
    }
    let mut occupied = [false; RETRY_LIMIT + 1];
    for attempt in inventory.attempts {
        if let Some(n) = attempt
            .attempt
            .and_then(|n| n.as_u64())
            .filter(|&n| n <= RETRY_LIMIT as u64)
        {
            occupied[n as usize] = true;
        }
    }
    let selected = first_free_attempt(&occupied, start + 1);
    Ok((selected <= RETRY_LIMIT).then(|| selected.to_string()))
}

fn completed_result(flight: &OsStr) -> ExitCode {
    let id = flight.as_bytes();
    if id.len() != 24
        || !id
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
    {
        eprintln!("PIPELINE_DATA_ERROR invalid flight id");
        return ExitCode::from(16);
    }
    let Some(root) = env::var_os("SSHX_HOME") else {
        eprintln!("PIPELINE_DATA_ERROR 'SSHX_HOME'");
        return ExitCode::from(16);
    };
    match flight_result::latest_result(&PathBuf::from(root).join(flight), Caller::Pipeline) {
        Ok(Some(path)) => {
            let mut out = io::stdout().lock();
            if out
                .write_all(path.as_os_str().as_bytes())
                .and_then(|_| out.write_all(b"\n"))
                .is_err()
            {
                return ExitCode::from(16);
            }
        }
        Ok(None) => println!("NO_RESULT"),
        Err(e) => {
            eprintln!("PIPELINE_DATA_ERROR {e}");
            return ExitCode::from(16);
        }
    }
    ExitCode::SUCCESS
}

fn verdict(file: &Path) -> Option<String> {
    use serde_json::Value;
    let envelope: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let Some(value) = envelope.as_object()?.get("conclusion") else {
        return Some("?()".into());
    };
    let conclusion = value.as_object()?;
    for field in [
        "verdict",
        "mathematical_verdict",
        "status",
        "outcome",
        "result",
    ] {
        if let Some(text) = conclusion
            .get(field)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let length = text.chars().count();
            let kept = verdict_preview_length(length);
            let mut display = if kept < length {
                text.chars().take(kept).chain("...".chars()).collect()
            } else {
                text.to_owned()
            };
            // The legacy shell stores the reader's output in a command substitution.
            display.retain(|c| c != '\0');
            display.truncate(display.trim_end_matches('\n').len());
            return Some(display);
        }
    }
    let mut keys: Vec<_> = conclusion.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys.truncate(4);
    Some(format!("?({})", keys.join(",")))
}

fn write_lane_verdicts(
    out: &mut impl Write,
    roots: &Roots,
    prefix: &OsStr,
    lane: &OsStr,
) -> io::Result<()> {
    for role in lane_dispatch::ROLES {
        let seat = Seat::new(prefix, lane, role).expect("known lane role");
        out.write_all(seat.label.as_bytes())?;
        let padding = 44usize.saturating_sub(seat.label.as_bytes().len());
        out.write_all(&[b' '; 44][..padding])?;
        let recent = flight_result::latest_result(&roots.runner.join(&seat.id), Caller::PostB)?;
        let attempt = recent
            .and_then(|path| path.parent().map(Path::to_owned))
            .or_else(|| flight_result::lane_result(&roots.historical.join(seat.historical)));
        if let Some(attempt) = attempt {
            out.write_all(b" ")?;
            out.write_all(attempt.file_name().expect("matched attempt").as_bytes())?;
            let reading =
                verdict(&attempt.join("result.json")).unwrap_or_else(|| "UNREADABLE".into());
            writeln!(out, " {reading}")?;
        } else {
            writeln!(out, " none -")?;
        }
    }
    Ok(())
}

fn lane_verdicts(lane: &OsStr) -> ExitCode {
    let Some(prefix) = env::var_os("LANE_FLIGHT_PREFIX").filter(|s| !s.is_empty()) else {
        eprintln!("lane: set LANE_FLIGHT_PREFIX to a session-unique token");
        return ExitCode::from(2);
    };
    if lane.is_empty() {
        eprintln!("lane: usage: trureturing-seat-attempt --lane-verdicts LANE");
        return ExitCode::from(2);
    }
    let roots = Roots::from_env();
    // This mode performs its directory reads on the CLI's only thread.
    unsafe { libc::setlocale(libc::LC_COLLATE, c"".as_ptr()) };
    match write_lane_verdicts(&mut io::stdout().lock(), &roots, &prefix, lane) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lane: {error}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args
        .first()
        .is_some_and(|arg| arg == "--dispatch-lane-seat")
    {
        let [_, host, lane, role, brief, worktree] = args.as_slice() else {
            eprintln!("lane: usage: --dispatch-lane-seat HOST LANE ROLE BRIEF WORKTREE");
            return ExitCode::from(2);
        };
        let Some(prefix) = env::var_os("LANE_FLIGHT_PREFIX").filter(|v| !v.is_empty()) else {
            eprintln!("lane: set LANE_FLIGHT_PREFIX to a session-unique token");
            return ExitCode::from(2);
        };
        let Some(seat) = role
            .to_str()
            .filter(|_| !lane.is_empty())
            .and_then(|s| Seat::new(&prefix, lane, s))
        else {
            eprintln!("lane: expected a lane and a role (probe, build, arch, qual, tests)");
            return ExitCode::from(2);
        };
        return match lane_dispatch::dispatch(
            Path::new(host),
            &seat,
            &Roots::from_env(),
            Path::new(brief),
            Path::new(worktree),
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("lane: {e}");
                ExitCode::from(if e.kind() == ErrorKind::InvalidInput {
                    2
                } else {
                    3
                })
            }
        };
    }
    if let [mode, rest @ ..] = args.as_slice()
        && mode == "--lane-verdicts"
    {
        return lane_verdicts(rest.first().map(OsString::as_os_str).unwrap_or_default());
    }
    if let [mode, flight] = args.as_slice()
        && mode == "--latest-result"
    {
        return completed_result(flight);
    }
    let [runner, flight, requested] = args.as_slice() else {
        eprintln!("usage: trureturing-seat-attempt RUNNER FLIGHT ATTEMPT");
        return ExitCode::from(3);
    };
    let (Some(flight), Some(requested)) = (flight.to_str(), requested.to_str()) else {
        eprintln!("DISPATCH_FAIL invalid flight or attempt encoding");
        return ExitCode::from(3);
    };
    match next(runner, flight, requested) {
        Ok(Some(attempt)) => {
            println!("{attempt}");
            ExitCode::SUCCESS
        }
        Ok(None) => {
            println!("DISPATCH_FAIL no-free-attempt for {flight}");
            ExitCode::from(3)
        }
        Err(error) => {
            eprintln!("DISPATCH_FAIL runner-inventory {error}");
            ExitCode::from(3)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_uses_the_first_hole_and_refuses_exhaustion() {
        assert_eq!(first_free_attempt(&[true, true, false, true, false], 1), 2);
        assert_eq!(first_free_attempt(&[false, true, true], 1), 3);
        assert_eq!(first_free_attempt(&[true], 50), 1);
    }

    #[test]
    fn a_dangling_attempt_link_still_conflicts_with_the_runner_claim() {
        let dir = tempfile::tempdir().unwrap();
        let attempt = dir.path().join("occupied");
        std::os::unix::fs::symlink(dir.path().join("missing"), &attempt).unwrap();
        assert!(claimed(&attempt).unwrap());
        assert!(!claimed(&dir.path().join("absent")).unwrap());
    }

    #[test]
    fn historical_lanes_use_the_last_named_attempt_and_seat_specific_verdicts() {
        let temp = tempfile::tempdir().unwrap();
        let put = |seat: &str, attempt: &str, contents: &str| {
            let dir = temp.path().join(format!("session-{seat}")).join(attempt);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("result.json"), contents).unwrap();
        };
        put(
            "probe-a126347",
            "attempt-final",
            r#"{"conclusion":{"mathematical_verdict":"propose"}}"#,
        );
        put(
            "b-a126347",
            "attempt-10",
            r#"{"conclusion":{"status":"older"}}"#,
        );
        put(
            "b-a126347",
            "attempt-2",
            r#"{"conclusion":{"outcome":"draft-pr-opened-required-checks-green"}}"#,
        );
        put("rev-a126347-arch", "attempt-1", "broken");
        put(
            "rev-a126347-qual",
            "attempt-1",
            r#"{"conclusion":{"z":1,"c":0,"b":0,"e":0,"d":0}}"#,
        );
        let mut output = Vec::new();
        write_lane_verdicts(
            &mut output,
            &Roots {
                historical: temp.path().into(),
                runner: temp.path().into(),
            },
            OsStr::new("session"),
            OsStr::new("a126347"),
        )
        .unwrap();
        let expected = [
            ("probe-a126347", "attempt-final propose"),
            (
                "b-a126347",
                "attempt-2 draft-pr-opened-required-checks-green",
            ),
            ("rev-a126347-arch", "attempt-1 UNREADABLE"),
            ("rev-a126347-qual", "attempt-1 ?(b,c,d,e)"),
            ("rev-a126347-tests", "none -"),
        ]
        .into_iter()
        .map(|(seat, reading)| format!("{seat:<44} {reading}\n"))
        .collect::<String>();
        assert_eq!(output, expected.as_bytes());
    }

    #[test]
    fn a_new_dispatch_reads_numeric_attempts_and_preserves_other_historical_seats() {
        let temp = tempfile::tempdir().unwrap();
        let roots = Roots {
            runner: temp.path().join("issued"),
            historical: temp.path().join("historical"),
        };
        let prefix = OsStr::new("session");
        let lane = OsStr::new("a030101");
        let probe = Seat::new(prefix, lane, "probe").unwrap();
        let old_build = Seat::new(prefix, lane, "build").unwrap();
        for (dir, reading) in [
            (roots.runner.join(&probe.id).join("attempt-2"), "older"),
            (roots.runner.join(&probe.id).join("attempt-10"), "revise"),
            (
                roots
                    .historical
                    .join(&probe.historical)
                    .join("attempt-final"),
                "superseded",
            ),
            (
                roots
                    .historical
                    .join(&old_build.historical)
                    .join("attempt-7"),
                "success",
            ),
        ] {
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("result.json"),
                serde_json::json!({"conclusion":{"outcome":reading}}).to_string(),
            )
            .unwrap();
        }
        let mut output = Vec::new();
        write_lane_verdicts(&mut output, &roots, prefix, lane).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.lines().next().unwrap().ends_with("attempt-10 revise"));
        assert!(text.lines().nth(1).unwrap().ends_with("attempt-7 success"));
    }

    #[test]
    fn verdicts_prefer_nonempty_strings_and_shorten_at_unicode_boundaries() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("result.json");
        for length in [40, 41] {
            let status = "稿".repeat(length);
            let envelope = serde_json::json!({"conclusion":{
                "result":"fallback", "outcome":"later", "status":status,
                "mathematical_verdict":false, "verdict":""
            }});
            fs::write(&path, envelope.to_string()).unwrap();
            let expected = if length == 40 {
                status
            } else {
                "稿".repeat(37) + "..."
            };
            assert_eq!(verdict(&path), Some(expected));
        }
    }
}
