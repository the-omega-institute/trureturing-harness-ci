use std::env;
use std::io::{self, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use trureturing_ci_detect::{Result, policy, read_registry};

fn prepare_current(changed: PathBuf) -> Result<u8> {
    let registry = read_registry(Some(&changed))?;
    if env::var("JUDGE_HIT").as_deref() == Ok("true") {
        return Ok(0);
    }
    let project = &registry.judge_build_args[0];
    let argv = ["dotnet", "restore", project, "--locked-mode"];
    println!(
        "CI_COMMAND {}",
        serde_json::json!({"check": "restore:judge", "argv": argv})
    );
    io::stdout().flush()?;
    let code = match Command::new(argv[0]).args(&argv[1..]).status() {
        Ok(status) => status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)) as u8,
        Err(error) => {
            eprintln!("CI_CHECK_ERROR {error}");
            2
        }
    };
    let status = match policy::restore_outcome(code) {
        policy::RestoreOutcome::Success => "success",
        policy::RestoreOutcome::Timeout => "timeout",
        policy::RestoreOutcome::Cancelled => "cancelled",
        policy::RestoreOutcome::Failure => "failure",
    };
    println!(
        "CI_CHECK {}",
        serde_json::json!({"check": "restore:judge", "status": status, "raw_exit": code, "exit": code})
    );
    Ok(code)
}

fn run() -> Result<u8> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.as_slice() != ["current", "prepare"] {
        return Err("usage: trureturing-ci-check current prepare".into());
    }
    let changed = env::var_os("CI_CHANGED_PATHS_FILE")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("RUNNER_TEMP").unwrap_or_else(|| "/nonexistent".into()))
                .join("changed-paths")
        });
    prepare_current(changed)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("CI_CHECK_ERROR {error}");
            ExitCode::from(2)
        }
    }
}
