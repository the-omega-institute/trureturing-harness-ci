use std::env;
use std::io::{self, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use trureturing_ci_detect::{Result, policy, read_registry};

fn run_command(check: &str, argv: &[&str], budgeted: bool) -> Result<u8> {
    println!(
        "CI_COMMAND {}",
        serde_json::json!({"check": check, "argv": argv})
    );
    io::stdout().flush()?;
    let result = if budgeted {
        match env::var_os("STRATALINT_CI_COMPUTE_BUDGET").filter(|path| !path.is_empty()) {
            Some(path) => Command::new("chrono-ci")
                .arg("run-budget")
                .arg(path)
                .args([
                    "21600",
                    "STRATALINT_CI_COMPUTE_ACTIVE",
                    "--shell-status",
                    "--",
                ])
                .args(argv)
                .status(),
            None => Err(io::Error::other("compute allowance is not initialized")),
        }
    } else {
        Command::new(argv[0]).args(&argv[1..]).status()
    };
    let code = match result {
        Ok(status) => status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)) as u8,
        Err(error) => {
            eprintln!("CI_CHECK_ERROR {error}");
            2
        }
    };
    let status = match policy::check_outcome(code) {
        policy::CheckOutcome::Success => "success",
        policy::CheckOutcome::Timeout => "timeout",
        policy::CheckOutcome::Cancelled => "cancelled",
        policy::CheckOutcome::Failure => "failure",
    };
    println!(
        "CI_CHECK {}",
        serde_json::json!({"check": check, "status": status, "raw_exit": code, "exit": code})
    );
    Ok(code)
}

fn run() -> Result<u8> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let phase = match args.as_slice() {
        [command, phase]
            if command == "current" && (phase == "prepare" || phase == "build-judge") =>
        {
            phase
        }
        _ => return Err("usage: trureturing-ci-check current prepare|build-judge".into()),
    };
    let changed = env::var_os("CI_CHANGED_PATHS_FILE")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("RUNNER_TEMP").unwrap_or_else(|| "/nonexistent".into()))
                .join("changed-paths")
        });
    let registry = read_registry(Some(&changed))?;
    if phase == "build-judge" {
        let mut argv = vec!["dotnet", "build"];
        argv.extend(registry.judge_build_args.iter().map(String::as_str));
        argv.push("--no-restore");
        return run_command("build-judge", &argv, true);
    }
    if env::var("JUDGE_HIT").as_deref() == Ok("true") {
        return Ok(0);
    }
    run_command(
        "restore:judge",
        &[
            "dotnet",
            "restore",
            &registry.judge_build_args[0],
            "--locked-mode",
        ],
        false,
    )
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
