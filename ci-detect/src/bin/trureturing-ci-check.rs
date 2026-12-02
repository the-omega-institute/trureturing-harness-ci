use std::env;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use trureturing_ci_detect::{Result, ValidatedRegistry, policy, read_registry};

fn run_command<S: AsRef<OsStr>>(check: &str, argv: &[S], budgeted: bool) -> Result<u8> {
    execute(check, argv, budgeted, false)
}

fn execute<S: AsRef<OsStr>>(check: &str, argv: &[S], budgeted: bool, delta: bool) -> Result<u8> {
    let logged: Vec<_> = argv
        .iter()
        .map(|arg| arg.as_ref().to_string_lossy())
        .collect();
    println!(
        "CI_COMMAND {}",
        serde_json::json!({"check": check, "argv": logged})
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
        Command::new(&argv[0]).args(&argv[1..]).status()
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
    let normalized = policy::protected_only_exit(delta, code);
    let status = if normalized != code {
        "protected-only"
    } else {
        match policy::check_outcome(code) {
            policy::CheckOutcome::Success => "success",
            policy::CheckOutcome::Timeout => "timeout",
            policy::CheckOutcome::Cancelled => "cancelled",
            policy::CheckOutcome::Failure => "failure",
        }
    };
    println!(
        "CI_CHECK {}",
        serde_json::json!({"check": check, "status": status, "raw_exit": code, "exit": normalized})
    );
    Ok(normalized)
}

fn run_unit(name: &str) -> Result<u8> {
    let registry = read_registry(None)?;
    let command = registry.unit_command(name)?;
    let argv: Vec<_> = command.iter().map(String::as_str).collect();
    let code = run_command(name, &argv, true)?;
    if matches!(policy::check_outcome(code), policy::CheckOutcome::Success)
        && let Some(path) = env::var_os("GITHUB_OUTPUT").filter(|p| !p.is_empty())
    {
        let mut output = OpenOptions::new().append(true).create(true).open(path)?;
        output.write_all(format!("unit={name}\n").as_bytes())?;
    }
    Ok(code)
}

fn prepare_judge(registry: &ValidatedRegistry) -> Result<u8> {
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

fn build_judge(registry: &ValidatedRegistry) -> Result<u8> {
    let mut argv = vec!["dotnet", "build"];
    argv.extend(registry.judge_build_args.iter().map(String::as_str));
    argv.push("--no-restore");
    run_command("build-judge", &argv, true)
}

fn finish_prerequisite(status: policy::SourceStatus, code: u8) -> Result<u8> {
    use policy::SourceStatus::*;
    let name = match status {
        NotApplicable => "not-applicable",
        Accepted => "accepted",
        Rejected => "rejected",
        JudgeFailed => "judge-failed",
        Infrastructure => "infrastructure",
        Timeout => "timeout",
        Cancelled => "cancelled",
    };
    if let Some(path) = env::var_os("GITHUB_OUTPUT").filter(|p| !p.is_empty()) {
        let mut output = OpenOptions::new().append(true).create(true).open(path)?;
        output.write_all(
            format!(
                "source_status={name}\ncontinuation={}\n",
                status.allows_continuation()
            )
            .as_bytes(),
        )?;
    }
    Ok(code)
}

fn skipped(check: &str, status: &str) {
    println!(
        "CI_CHECK {}",
        serde_json::json!({"check":check,"status":status,"raw_exit":null,"exit":null})
    );
}

fn prerequisite(registry: &ValidatedRegistry) -> Result<u8> {
    if !registry.hits["current"] {
        skipped("source", "not-applicable");
        return finish_prerequisite(policy::SourceStatus::NotApplicable, 0);
    }
    if env::var("JUDGE_HIT").as_deref() != Ok("true") {
        let restored = prepare_judge(registry)?;
        let judge_code = if restored == 0 {
            build_judge(registry)?
        } else {
            restored
        };
        if judge_code != 0 {
            skipped("source", "blocked");
            return finish_prerequisite(policy::prerequisite_status(true, judge_code), judge_code);
        }
    }
    let mut argv = vec![
        "dotnet",
        "tools/StrataLint.Cli/bin/Release/net10.0/StrataLint.dll",
        "check-source",
        "--current",
    ];
    let base;
    if registry.current_work.2 {
        base = env::var("CI_BASE")
            .ok()
            .filter(|base| !base.is_empty())
            .ok_or("selected source delta requires a readable protected base")?;
        argv.extend(["--protected-base", &base]);
    }
    let code = run_command("source", &argv, true)?;
    finish_prerequisite(policy::prerequisite_status(false, code), code)
}

fn prepare_unit(name: &str) -> Result<u8> {
    let projects = read_registry(None)?.restore_projects(name)?;
    for project in projects {
        let code = run_command(
            &format!("restore:{project}"),
            &["dotnet", "restore", &project, "--locked-mode"],
            false,
        )?;
        if !matches!(policy::check_outcome(code), policy::CheckOutcome::Success) {
            return Ok(code);
        }
    }
    Ok(0)
}

#[derive(serde::Deserialize, serde::Serialize)]
struct LeanPlan {
    targets: Vec<String>,
    programs: Vec<String>,
    #[serde(flatten)]
    fields: serde_json::Map<String, serde_json::Value>,
}

// This subprocess runs both Scribe selection and plan serialization inside the job allowance.
fn write_lean_plan(changed: &Path, scope: &Path) -> Result<u8> {
    let mut command = Command::new("trureturing-scribe");
    command
        .args(["lean-inputs", "--affected", "--paths-from"])
        .arg(changed);
    if let Some(base) = env::var_os("CI_BASE").filter(|value| !value.is_empty()) {
        command.arg("--base").arg(base);
    }
    let output = command.stderr(Stdio::inherit()).output()?;
    if !output.status.success() {
        return Ok(output
            .status
            .code()
            .unwrap_or_else(|| 128 + output.status.signal().unwrap_or(0)) as u8);
    }
    let mut plan: LeanPlan = serde_json::from_slice(&output.stdout)?;
    plan.fields
        .insert("cache_suites".into(), serde_json::json!([]));
    let parent = scope
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, &plan)?;
    file.persist(scope)?;
    Ok(0)
}

fn lean_plan(scope: &Path) -> Result<u8> {
    let changed = changed_paths();
    read_registry(Some(&changed))?;
    let exe = env::current_exe()?;
    let code = run_command(
        "lean-plan",
        &[
            exe.as_os_str(),
            OsStr::new("write-lean-plan"),
            changed.as_os_str(),
            scope.as_os_str(),
        ],
        true,
    )?;
    if code != 0 {
        return Ok(code);
    }
    let plan: LeanPlan = serde_json::from_reader(File::open(scope)?)?;
    let builds = policy::builds_lean(plan.targets.len(), plan.programs.len());
    if let Some(path) = env::var_os("GITHUB_OUTPUT").filter(|path| !path.is_empty()) {
        let mut output = OpenOptions::new().append(true).create(true).open(path)?;
        output.write_all(format!("builds_lean={builds}\nneeds_lean={builds}\n").as_bytes())?;
    }
    Ok(0)
}

fn pr_lean(scope: Option<&Path>) -> Result<u8> {
    let changed = changed_paths();
    let delta = read_registry(Some(&changed))?.current_work.1;
    if !changed.is_file() {
        return Err("incremental Lean checks require the changed paths".into());
    }
    let base = env::var_os("CI_BASE").filter(|value| !value.is_empty());
    if delta && base.is_none() {
        return Err("selected delta requires a readable protected base".into());
    }
    // The scoped checker and judges belong to the version installed for this checkout.
    let mut argv = vec![
        OsStr::new("python3"),
        OsStr::new("tools/scripts/workflow/ci_pr_lean.py"),
        changed.as_os_str(),
    ];
    if !delta && let Some(base) = &base {
        argv.extend([OsStr::new("--base"), base.as_os_str()]);
    }
    if let Some(scope) = scope {
        argv.extend([OsStr::new("--read-plan"), scope.as_os_str()]);
    }
    if delta && let Some(base) = &base {
        argv.extend([OsStr::new("--protected-base"), base.as_os_str()]);
    }
    execute("pr-lean", &argv, true, delta)
}

fn run() -> Result<u8> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let usage = "usage: trureturing-ci-check current prepare|build-judge|prerequisite|check-delta or current lean-plan|pr-lean --scope-file FILE or unit NAME [--prepare]";
    if let [command, phase, flag, file] = args.as_slice()
        && command == "current"
        && flag == "--scope-file"
    {
        return match phase.to_str() {
            Some("lean-plan") => lean_plan(Path::new(file)),
            Some("pr-lean") => pr_lean(Some(Path::new(file))),
            _ => Err(usage.into()),
        };
    }
    if let [command, changed, scope] = args.as_slice()
        && command == "write-lean-plan"
    {
        return write_lean_plan(Path::new(changed), Path::new(scope));
    }
    if let [command, name, flag] = args.as_slice()
        && command == "unit"
        && flag == "--prepare"
    {
        return prepare_unit(name.to_str().ok_or("invalid unit name")?);
    }
    let [command, name] = args.as_slice() else {
        return Err(usage.into());
    };
    if command == "unit" {
        return run_unit(name.to_str().ok_or("invalid unit name")?);
    }
    if command != "current" {
        return Err(usage.into());
    }
    match name.to_str() {
        Some("prepare") => {
            let registry = current_registry()?;
            if env::var("JUDGE_HIT").as_deref() == Ok("true") {
                Ok(0)
            } else {
                prepare_judge(&registry)
            }
        }
        Some("build-judge") => build_judge(&current_registry()?),
        Some("check-delta") => {
            let (report, _, _) = current_registry()?.current_work;
            if report {
                return Err("unexpected check-delta phase for the selected report".into());
            }
            skipped("check-delta", "not-applicable");
            Ok(0)
        }
        Some("pr-lean") => pr_lean(None),
        Some("prerequisite") => prerequisite(&current_registry()?),
        _ => Err(usage.into()),
    }
}

fn current_registry() -> Result<ValidatedRegistry> {
    read_registry(Some(&changed_paths()))
}

fn changed_paths() -> PathBuf {
    env::var_os("CI_CHANGED_PATHS_FILE")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("RUNNER_TEMP").unwrap_or_else(|| "/nonexistent".into()))
                .join("changed-paths")
        })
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
