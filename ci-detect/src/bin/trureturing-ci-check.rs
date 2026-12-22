#[path = "read_plan/mod.rs"]
mod read_plan;
mod test_history;

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::{collections::BTreeMap, env};
use trureturing_ci_detect::{
    RestoreSelectorFailed, Result, ValidatedRegistry, policy, read_registry, read_registry_snapshot,
};

type ChildEnv = BTreeMap<&'static str, OsString>;
const BUDGET: &str = "STRATALINT_CI_COMPUTE_BUDGET";
const ACTIVE: &str = "STRATALINT_CI_COMPUTE_ACTIVE";
const ALLOWANCE_ERROR: &str = "could not initialize the local CI allowance";

fn shell_exit(status: ExitStatus) -> u8 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)) as u8
}

fn execute_with_env<S: AsRef<OsStr>>(
    check: &str,
    argv: &[S],
    budgeted: bool,
    delta: bool,
    child_env: &ChildEnv,
) -> Result<u8> {
    let logged: Vec<_> = argv
        .iter()
        .map(|arg| arg.as_ref().to_string_lossy())
        .collect();
    println!(
        "CI_COMMAND {}",
        serde_json::json!({"check": check, "argv": logged})
    );
    io::stdout().flush()?;
    let configured = if budgeted {
        let budget = child_env
            .get(BUDGET)
            .cloned()
            .or_else(|| env::var_os(BUDGET))
            .filter(|path| !path.is_empty());
        budget
            .map(|path| {
                let mut command = Command::new("chrono-ci");
                command
                    .arg("run-budget")
                    .arg(path)
                    .args(["21600", ACTIVE, "--shell-status", "--"])
                    .args(argv);
                command
            })
            .ok_or_else(|| io::Error::other("compute allowance is not initialized"))
    } else {
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]);
        Ok(command)
    };
    let result = configured.and_then(|mut command| command.envs(child_env).status());
    let code = match result {
        Ok(status) => shell_exit(status),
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
    check_result(check, status, Some(code), Some(normalized));
    Ok(normalized)
}

fn run_unit(name: &str) -> Result<u8> {
    let registry = read_registry(None)?;
    let command = registry.unit_command(name)?;
    let argv: Vec<_> = command.iter().map(String::as_str).collect();
    let code = execute_with_env(name, &argv, true, false, &ChildEnv::new())?;
    if matches!(policy::check_outcome(code), policy::CheckOutcome::Success)
        && let Some(path) = env::var_os("GITHUB_OUTPUT").filter(|p| !p.is_empty())
    {
        let mut output = OpenOptions::new().append(true).create(true).open(path)?;
        output.write_all(format!("unit={name}\n").as_bytes())?;
    }
    Ok(code)
}

fn prepare_judge(registry: &ValidatedRegistry, child_env: &ChildEnv) -> Result<u8> {
    execute_with_env(
        "restore:judge",
        &[
            "dotnet",
            "restore",
            &registry.judge_build_args[0],
            "--locked-mode",
        ],
        false,
        false,
        child_env,
    )
}

fn build_judge(registry: &ValidatedRegistry, child_env: &ChildEnv) -> Result<u8> {
    let mut argv = vec!["dotnet", "build"];
    argv.extend(registry.judge_build_args.iter().map(String::as_str));
    argv.push("--no-restore");
    execute_with_env("build-judge", &argv, true, false, child_env)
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
    check_result(check, status, None, None);
}

fn check_result(check: &str, status: &str, raw: Option<u8>, code: Option<u8>) {
    println!(
        "CI_CHECK {}",
        serde_json::json!({"check": check, "status": status, "raw_exit": raw, "exit": code})
    );
}

fn stage_result(check: &str, code: u8) {
    check_result(
        check,
        if code == 0 { "success" } else { "failure" },
        Some(code),
        Some(code),
    );
}

fn prerequisite(
    registry: &ValidatedRegistry,
    base: Option<&OsStr>,
    child_env: &ChildEnv,
) -> Result<(policy::SourceStatus, u8)> {
    if !registry.hits["current"] {
        skipped("source", "not-applicable");
        return Ok((policy::SourceStatus::NotApplicable, 0));
    }
    let installed = env::var_os("TRURETURING_SOURCE_ADMISSION").filter(|value| !value.is_empty());
    if policy::source_needs_judge(
        installed.is_some(),
        env::var("JUDGE_HIT").as_deref() == Ok("true"),
    ) {
        let restored = prepare_judge(registry, child_env)?;
        let judge_code = if restored == 0 {
            build_judge(registry, child_env)?
        } else {
            restored
        };
        if judge_code != 0 {
            skipped("source", "blocked");
            return Ok((policy::prerequisite_status(true, judge_code), judge_code));
        }
    }
    let mut argv = match installed.as_deref() {
        Some(executable) => vec![executable],
        None => vec![
            OsStr::new("dotnet"),
            OsStr::new("tools/StrataLint.Cli/bin/Release/net10.0/StrataLint.dll"),
        ],
    };
    argv.extend([OsStr::new("check-source"), OsStr::new("--current")]);
    if registry.current_work.2 {
        let base = base.ok_or("selected source delta requires a readable protected base")?;
        argv.extend([OsStr::new("--protected-base"), base]);
    }
    let code = execute_with_env("source", &argv, true, false, child_env)?;
    Ok((policy::prerequisite_status(false, code), code))
}

fn prepare_unit(registry: &ValidatedRegistry, name: &str, child_env: &ChildEnv) -> Result<u8> {
    let projects = registry.restore_projects(name, child_env)?;
    for project in projects {
        let code = execute_with_env(
            &format!("restore:{project}"),
            &["dotnet", "restore", &project, "--locked-mode"],
            false,
            false,
            child_env,
        )?;
        if !matches!(policy::check_outcome(code), policy::CheckOutcome::Success) {
            return Ok(code);
        }
    }
    Ok(0)
}

fn prepare_local_lean(child_env: &mut ChildEnv) -> Result<u8> {
    let pin = fs::read_to_string("lean-toolchain")?;
    let pin = pin.trim();
    if pin.is_empty() {
        return Err("empty Lean toolchain pin".into());
    }
    if !child_env.contains_key("PATH") {
        let home = env::home_dir().ok_or("local home directory is unavailable")?;
        let original = env::var_os("PATH").unwrap_or_default();
        let path = env::join_paths(
            std::iter::once(home.join(".elan/bin")).chain(env::split_paths(&original)),
        )?;
        child_env.insert("PATH", path);
    }
    execute_with_env(
        "prepare:lean-toolchain",
        &["elan", "run", pin, "lake", "--version"],
        false,
        false,
        child_env,
    )
}

fn local_unit(
    registry: &ValidatedRegistry,
    name: &str,
    gate_manifest: Option<&Path>,
    child_env: &mut ChildEnv,
) -> Result<u8> {
    let (needs_lean, needs_dotnet) = registry.local_toolchains(name)?;
    let lean_exit = if needs_lean {
        prepare_local_lean(child_env)?
    } else {
        0
    };
    let restore_exit = if lean_exit == 0 {
        prepare_unit(registry, name, child_env)?
    } else {
        0
    };
    let failure = policy::first_failure(lean_exit, restore_exit);
    if failure != 0 {
        skipped(name, "blocked");
        return Ok(failure);
    }
    let directory;
    let budget = if let Some(manifest) = gate_manifest {
        manifest.with_file_name(format!("{name}-budget"))
    } else {
        directory = tempfile::Builder::new().prefix("ci-unit-").tempdir()?;
        directory.path().join("budget")
    };
    if gate_manifest.is_some() {
        let code = gate_budget_exit(&budget, child_env);
        if code != 0 {
            skipped(name, "blocked");
            return Ok(code);
        }
    } else if !initialize_budget(&budget, child_env)?.success() {
        return Err(ALLOWANCE_ERROR.into());
    }
    let mut unit_env = child_env.clone();
    if let Some(manifest) = gate_manifest {
        unit_env.insert("CI_CHANGED_PATHS_FILE", manifest.as_os_str().to_owned());
    }
    unit_env.insert(
        "CI_DOTNET_PREPARED",
        if needs_dotnet { "1" } else { "0" }.into(),
    );
    unit_env.insert(BUDGET, budget.into_os_string());
    let command = registry.unit_command(name)?;
    execute_with_env(name, &command, true, false, &unit_env)
}

fn initialize_budget(budget: &Path, child_env: &ChildEnv) -> io::Result<ExitStatus> {
    Command::new("chrono-ci")
        .args(["budget-seconds", "restore"])
        .arg(budget)
        .args(["21600", "7200"])
        .envs(child_env)
        .stdout(Stdio::null())
        .status()
}

fn gate_budget_exit(budget: &Path, child_env: &ChildEnv) -> u8 {
    match initialize_budget(budget, child_env) {
        Ok(status) if status.success() => 0,
        Ok(status) => {
            eprintln!("CI_CHECK_ERROR {ALLOWANCE_ERROR} ({status})");
            shell_exit(status)
        }
        Err(error) => {
            eprintln!("CI_CHECK_ERROR {ALLOWANCE_ERROR}: {error}");
            2
        }
    }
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
        return Ok(shell_exit(output.status));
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
    let code = run_lean_plan(&changed, scope, &ChildEnv::new())?;
    if code != 0 {
        return Ok(code);
    }
    let builds = lean_plan_builds(scope)?;
    if let Some(path) = env::var_os("GITHUB_OUTPUT").filter(|path| !path.is_empty()) {
        let mut output = OpenOptions::new().append(true).create(true).open(path)?;
        output.write_all(format!("builds_lean={builds}\nneeds_lean={builds}\n").as_bytes())?;
    }
    Ok(0)
}

fn run_lean_plan(changed: &Path, scope: &Path, child_env: &ChildEnv) -> Result<u8> {
    let exe = env::current_exe()?;
    execute_with_env(
        "lean-plan",
        &[
            exe.as_os_str(),
            OsStr::new("write-lean-plan"),
            changed.as_os_str(),
            scope.as_os_str(),
        ],
        true,
        false,
        child_env,
    )
}

fn lean_plan_builds(scope: &Path) -> Result<bool> {
    let plan: LeanPlan = serde_json::from_reader(File::open(scope)?)?;
    Ok(policy::builds_lean(plan.targets.len(), plan.programs.len()))
}

fn pr_lean(scope: Option<&Path>) -> Result<u8> {
    let changed = changed_paths();
    let delta = read_registry(Some(&changed))?.current_work.1;
    if !changed.is_file() {
        return Err("incremental Lean checks require the changed paths".into());
    }
    let base = env::var_os("CI_BASE").filter(|value| !value.is_empty());
    scoped_check(&changed, base.as_deref(), scope, delta, &ChildEnv::new())
}

fn scoped_check(
    changed: &Path,
    base: Option<&OsStr>,
    scope: Option<&Path>,
    delta: bool,
    child_env: &ChildEnv,
) -> Result<u8> {
    if delta && base.is_none() {
        return Err("selected delta requires a readable protected base".into());
    }
    let executable = env::current_exe()?;
    let mut argv = if scope.is_some() {
        vec![
            executable.as_os_str(),
            OsStr::new("read-lean-plan"),
            changed.as_os_str(),
        ]
    } else {
        vec![
            OsStr::new("python3"),
            OsStr::new("tools/scripts/workflow/ci_pr_lean.py"),
            changed.as_os_str(),
        ]
    };
    if !delta && let Some(base) = base {
        argv.extend([OsStr::new("--base"), base]);
    }
    if let Some(scope) = scope {
        argv.extend([OsStr::new("--read-plan"), scope.as_os_str()]);
    }
    if delta && let Some(base) = base {
        argv.extend([OsStr::new("--protected-base"), base]);
    }
    execute_with_env("pr-lean", &argv, true, delta, child_env)
}

fn observe_worktree(base: &str) -> Result<(Vec<u8>, String)> {
    let paths = Command::new("chrono-ci")
        .args(["worktree-paths", base, "/dev/stdout"])
        .output()?;
    if !paths.status.success() {
        return Err(String::from_utf8_lossy(&paths.stderr).into_owned().into());
    }
    let tree = Command::new("chrono-ci")
        .args(["worktree-tree", "sha1"])
        .output()?;
    if !tree.status.success() {
        return Err(String::from_utf8_lossy(&tree.stderr).into_owned().into());
    }
    let tree = String::from_utf8(tree.stdout)?.trim_end().to_owned();
    if !policy::valid_local_identity(tree.as_bytes(), true) {
        return Err("invalid local CI object identity".into());
    }
    Ok((paths.stdout, tree))
}

fn resolve_local_base(base: &str, purpose: &str) -> Result<String> {
    if !matches!(purpose, "pull-request" | "push") {
        return Err(format!("invalid validation purpose: {purpose}").into());
    }
    let resolved = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{base}^{{commit}}"),
        ])
        .output()?;
    if !resolved.status.success() {
        return Err(String::from_utf8_lossy(&resolved.stderr)
            .into_owned()
            .into());
    }
    let base = String::from_utf8(resolved.stdout)?.trim_end().to_owned();
    if !policy::valid_local_identity(base.as_bytes(), false) {
        return Err("invalid local CI object identity".into());
    }
    Ok(base)
}

fn print_local_plan(
    registry: &ValidatedRegistry,
    base: &str,
    candidate: &str,
    purpose: &str,
) -> Result<()> {
    let (report, delta, source_delta) = registry.current_work;
    // Chrono emits the path sections in order. Unit execution uses the separate unit order.
    let hits: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&registry.map_text)?;
    let hits = hits
        .iter()
        .map(|(name, hit)| format!(r#""{name}": {hit}"#))
        .collect::<Vec<_>>()
        .join(", ");
    println!(
        r#"CI_LOCAL {{"hits": {{{hits}}}, "report": {report}, "delta": {delta}, "source-delta": {source_delta}, "full-report": false, "base": "{base}", "candidate": "{candidate}", "contract_revision": "{}", "purpose": "{purpose}"}}"#,
        registry.revision
    );
    io::stdout().flush()?;
    Ok(())
}

fn local_scratch() -> Result<tempfile::TempDir> {
    let root = env::current_dir()?.canonicalize()?;
    let mut parent = env::temp_dir().canonicalize()?;
    // Another gate can be taking its Git observations while this gate runs children.
    if parent.starts_with(&root) {
        parent = Path::new("/tmp").canonicalize()?;
    }
    if parent.starts_with(root) {
        return Err("no scratch directory outside the checkout".into());
    }
    Ok(tempfile::Builder::new()
        .prefix("ci-local-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)?)
}

fn local_report(
    manifest: &Path,
    base: &OsStr,
    workspace: &Path,
    delta: bool,
    child_env: &mut ChildEnv,
) -> Result<u8> {
    let scope = workspace.join("current-lean-plan.json");
    let mut planner_env = child_env.clone();
    planner_env.insert("CI_BASE", base.to_owned());
    let planned = run_lean_plan(manifest, &scope, &planner_env)?;
    let preparation = if planned == 0 && lean_plan_builds(&scope)? {
        prepare_local_lean(child_env)?
    } else {
        planned
    };
    if preparation != 0 {
        skipped("pr-lean", "blocked");
        return Ok(preparation);
    }
    scoped_check(manifest, Some(base), Some(&scope), delta, child_env)
}

fn local(base: &str, purpose: &str, plan_only: bool) -> Result<u8> {
    let base = resolve_local_base(base, purpose)?;
    let (changed_bytes, candidate) = observe_worktree(&base)?;
    let scratch = local_scratch()?;
    let workspace = scratch.path();
    let manifest = workspace.join("changed");
    fs::write(&manifest, changed_bytes)?;
    let registry = read_registry_snapshot(&manifest)?;
    print_local_plan(&registry, &base, &candidate, purpose)?;
    if plan_only {
        return Ok(0);
    }
    run_local_gate(&registry, &base, &manifest, workspace)
}

fn gate_check_exit(check: &str, result: Result<u8>) -> u8 {
    let error = match result {
        Ok(code) => return code,
        Err(error) => error,
    };
    let code = if let Some(failed) = error.downcast_ref::<RestoreSelectorFailed>() {
        eprintln!("CI_CHECK_ERROR {failed} ({})", failed.0);
        shell_exit(failed.0)
    } else {
        eprintln!("CI_CHECK_ERROR {error}");
        2
    };
    skipped(check, "blocked");
    code
}

fn run_local_gate(
    registry: &ValidatedRegistry,
    base: &str,
    manifest: &Path,
    workspace: &Path,
) -> Result<u8> {
    use policy::{LocalAction, SourceStatus};
    let base_os = OsStr::new(base);
    let mut child_env = ChildEnv::from([
        ("TMPDIR", workspace.as_os_str().to_owned()),
        ("PYTHONDONTWRITEBYTECODE", "1".into()),
        (ACTIVE, "0".into()),
        (BUDGET, OsString::new()),
    ]);
    let (report, delta, source_delta) = registry.current_work;
    if source_delta && Path::new("Meta/tools-release.json").is_file() {
        let cached = execute_with_env(
            "cache-base-tools",
            &[
                "python3",
                "-I",
                "-B",
                ".github/scripts/install-tools.py",
                "--cache-revision",
                base,
            ],
            false,
            false,
            &child_env,
        )?;
        if cached != 0 {
            return Ok(cached);
        }
    }

    let mut exits = (0, 0);
    let mut source = SourceStatus::NotApplicable;
    if registry.hits["current"] {
        let budget = workspace.join("current-budget");
        let initialized = gate_budget_exit(&budget, &child_env);
        let current_exit = if initialized == 0 {
            let mut current_env = child_env.clone();
            current_env.insert(BUDGET, budget.into_os_string());
            let (status, prerequisite_exit) = prerequisite(registry, Some(base_os), &current_env)?;
            source = status;
            let report_exit = match policy::local_report_action(report, &source) {
                LocalAction::Run => gate_check_exit(
                    "pr-lean",
                    local_report(manifest, base_os, workspace, delta, &mut current_env),
                ),
                LocalAction::Block => {
                    skipped("pr-lean", "blocked");
                    0
                }
                LocalAction::Skip => {
                    if !source.allows_continuation() {
                        skipped("pr-lean", "not-applicable");
                    }
                    0
                }
            };
            if let Some(path) = current_env.remove("PATH") {
                child_env.insert("PATH", path);
            }
            policy::first_failure(prerequisite_exit, report_exit)
        } else {
            skipped("source", "blocked");
            skipped("pr-lean", if report { "blocked" } else { "not-applicable" });
            source = policy::prerequisite_status(true, initialized);
            initialized
        };
        exits = policy::record_local_exit(exits, current_exit);
        stage_result("current", current_exit);
    }

    for name in &registry.unit_order {
        match policy::local_unit_action(registry.hits[name], &source, exits.1) {
            LocalAction::Skip => skipped(name, "not-applicable"),
            LocalAction::Block => skipped(name, "blocked"),
            LocalAction::Run => {
                let code = gate_check_exit(
                    name,
                    local_unit(registry, name, Some(manifest), &mut child_env),
                );
                exits = policy::record_local_exit(exits, code);
            }
        }
    }
    stage_result("local-gate", exits.0);
    Ok(exits.0)
}

fn run() -> Result<u8> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args
        .first()
        .is_some_and(|command| command == "read-lean-plan")
    {
        return read_plan::run(&args[1..]);
    }
    if let [command, base, scribe] = args.as_slice()
        && command == "prefetch-test-history"
    {
        return test_history::run(base, Path::new(scribe));
    }
    let usage = "usage: trureturing-ci-check current prepare|build-judge|prerequisite|check-delta or current lean-plan|pr-lean --scope-file FILE or unit NAME [--prepare] or local-unit NAME or local-plan|local-gate BASE PURPOSE or read-lean-plan CHANGED --read-plan PLAN [--base BASE] [--protected-base BASE] or prefetch-test-history BASE SCRIBE";
    if let [command, base, purpose] = args.as_slice()
        && (command == "local-plan" || command == "local-gate")
    {
        return local(
            base.to_str().ok_or("invalid base")?,
            purpose.to_str().ok_or("invalid purpose")?,
            command == "local-plan",
        );
    }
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
        return prepare_unit(
            &read_registry(None)?,
            name.to_str().ok_or("invalid unit name")?,
            &ChildEnv::new(),
        );
    }
    let [command, name] = args.as_slice() else {
        return Err(usage.into());
    };
    if command == "local-unit" {
        return local_unit(
            &read_registry(None)?,
            name.to_str().ok_or("invalid unit name")?,
            None,
            &mut ChildEnv::new(),
        );
    }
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
                prepare_judge(&registry, &ChildEnv::new())
            }
        }
        Some("build-judge") => build_judge(&current_registry()?, &ChildEnv::new()),
        Some("check-delta") => {
            let (report, _, _) = current_registry()?.current_work;
            if report {
                return Err("unexpected check-delta phase for the selected report".into());
            }
            skipped("check-delta", "not-applicable");
            Ok(0)
        }
        Some("pr-lean") => pr_lean(None),
        Some("prerequisite") => {
            let registry = current_registry()?;
            let base = env::var("CI_BASE").ok().filter(|value| !value.is_empty());
            let (status, code) =
                prerequisite(&registry, base.as_deref().map(OsStr::new), &ChildEnv::new())?;
            finish_prerequisite(status, code)
        }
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
