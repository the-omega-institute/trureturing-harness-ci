use serde::Deserialize;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use trureturing_ci_detect::flight_result::{self, Caller};
use trureturing_ci_detect::policy::first_free_attempt;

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

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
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
}
