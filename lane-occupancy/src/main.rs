mod policy;

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, ExitCode};

fn uses_lane(command: &[u8], argument: &[u8]) -> bool {
    let is_worker = command
        .windows(b"codex exec".len())
        .any(|part| part == b"codex exec");
    is_worker
        && command
            .windows(argument.len())
            .enumerate()
            .any(|(start, part)| {
                part == argument && policy::argument_end(command.get(start + part.len()).copied())
            })
}

fn report(mut stream: impl Write, prefix: &[u8], path: &OsStr, suffix: &[u8]) -> io::Result<()> {
    stream.write_all(prefix)?;
    stream.write_all(path.as_bytes())?;
    stream.write_all(suffix)?;
    stream.write_all(b"\n")
}

fn run() -> io::Result<u8> {
    let mut args = env::args_os().skip(1);
    let input = match (args.next(), args.next()) {
        (Some(input), None) => input,
        _ => {
            eprintln!("LANE_FREE_USAGE: lane_free.sh <lane-dir>");
            return Ok(64);
        }
    };
    if !Path::new(&input).is_dir() {
        report(io::stderr().lock(), b"LANE_FREE_BAD_LANE=", &input, b"")?;
        return Ok(65);
    }
    let lane = fs::canonicalize(&input)?;
    let processes = Command::new("ps").args(["-eo", "args"]).output()?;
    if !processes.status.success() {
        return Err(io::Error::other("ps could not inspect the process table"));
    }
    let mut selector = b"-C ".to_vec();
    selector.extend(lane.as_os_str().as_bytes());
    let count = processes
        .stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| uses_lane(line, &selector))
        .count();
    let code = policy::occupancy_exit(count);
    if code == 0 {
        report(
            io::stdout().lock(),
            b"LANE_FREE lane=",
            lane.as_os_str(),
            b"",
        )?;
    } else {
        let branch = Command::new("git")
            .arg("-C")
            .arg(&lane)
            .args(["branch", "--show-current"])
            .output();
        let bytes = branch
            .as_ref()
            .ok()
            .filter(|r| r.status.success())
            .map(|r| r.stdout.as_slice())
            .unwrap_or_default();
        let branch = bytes.trim_ascii_end();
        let mut suffix = format!(" procs={count} branch=").into_bytes();
        suffix.extend(if branch.is_empty() { b"?" } else { branch });
        report(
            io::stdout().lock(),
            b"LANE_BUSY lane=",
            lane.as_os_str(),
            &suffix,
        )?;
    }
    Ok(code)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("LANE_FREE_INSPECTION_FAILED: {error}");
            ExitCode::from(70)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_path_and_argument_end() {
        let lane = b"-C /lab/lane [3]";
        assert!(uses_lane(
            b"/bin/codex exec --json -C /lab/lane [3] -",
            lane
        ));
        assert!(uses_lane(b"/bin/codex exec -C /lab/lane [3]", lane));
        assert!(!uses_lane(b"/bin/codex exec -C /lab/lane [3]-other", lane));
        assert!(!uses_lane(b"/bin/codex exec -C /lab/lane 3", lane));
        assert!(!uses_lane(b"git -C /lab/lane [3] status", lane));
        assert_eq!(policy::occupancy_exit(0), 0);
        assert_eq!(policy::occupancy_exit(2), 1);
    }
}
