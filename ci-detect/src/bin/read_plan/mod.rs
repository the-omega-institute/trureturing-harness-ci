use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Seek;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;
use std::{env, fmt, io};
use trureturing_ci_detect::{Result, policy};

const SCRIBE: &str = "tools/StrataLint.Scribe/bin/Release/net10.0/StrataLint.Scribe.dll";
const CACHE: &str = "tools/scripts/worktree/lean-cache-run.sh";
const REPORT_LIMIT: usize = 60_000;

#[derive(Deserialize)]
struct Plan {
    targets: Vec<String>,
    programs: Vec<String>,
    paths: Option<Vec<String>>,
    definitions: Option<BTreeMap<String, Vec<String>>>,
}

fn module_name(name: &str) -> bool {
    name.split('.').all(|part| {
        let mut bytes = part.bytes();
        bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'')
    })
}

#[derive(Deserialize)]
struct Batch {
    targets: Vec<String>,
    documents: Vec<String>,
}

impl Plan {
    fn report_batches(&self, mut input: fs::File) -> Result<Vec<Batch>> {
        if !policy::use_pinned_report_batches(
            self.targets.len(),
            Path::new("Meta/scoped-report-batches/mise.toml").is_file(),
        ) {
            return self.batches(REPORT_LIMIT);
        }
        input.rewind()?;
        let output = Command::new("mise")
            .args([
                "-C",
                "Meta/scoped-report-batches",
                "exec",
                "http:trureturing-scoped-report",
                "--",
                "trureturing-scoped-report",
                "--report-batches",
            ])
            .env("MISE_ACTIVATE_AGGRESSIVE", "1")
            .stdin(input)
            .stderr(Stdio::inherit())
            .output()?;
        if !output.status.success() {
            return Err(Box::new(ChildFailure(super::shell_exit(output.status))));
        }
        Ok(serde_json::from_slice(&output.stdout)?)
    }

    fn batches(&self, limit: usize) -> Result<Vec<Batch>> {
        if self.targets.is_empty() {
            return Ok(Vec::new());
        }
        if self.targets.iter().map(|s| s.len() + 1).sum::<usize>() <= limit {
            return Ok(vec![Batch {
                targets: self.targets.clone(),
                documents: self.paths.clone().ok_or("missing paths")?,
            }]);
        }
        let definitions = self.definitions.as_ref().ok_or("missing definitions")?;
        let owned: BTreeSet<_> = definitions.values().flatten().collect();
        let groups = definitions
            .iter()
            .map(|(doc, names)| (names.as_slice(), Some(doc)))
            .chain(
                self.targets
                    .iter()
                    .filter(|name| !owned.contains(name))
                    .map(|name| (std::slice::from_ref(name), None)),
            );
        let mut batches = Vec::new();
        let mut targets = BTreeSet::<&str>::new();
        let mut documents = Vec::new();
        let mut size = 0;
        for (names, document) in groups {
            let unique: BTreeSet<_> = names.iter().map(String::as_str).collect();
            let added = unique
                .difference(&targets)
                .map(|s| s.chars().count() + 1)
                .sum();
            if policy::split_lean_report_batch(!targets.is_empty(), size, added, limit) {
                batches.push(Batch {
                    targets: targets.iter().map(|s| (*s).to_owned()).collect(),
                    documents: std::mem::take(&mut documents),
                });
                targets.clear();
                size = 0;
            }
            for name in unique {
                if targets.insert(name) {
                    size += name.chars().count() + 1;
                }
            }
            if let Some(doc) = document {
                documents.push(doc.clone());
            }
        }
        if !targets.is_empty() {
            batches.push(Batch {
                targets: targets.into_iter().map(str::to_owned).collect(),
                documents,
            });
        }
        Ok(batches)
    }
}

#[derive(Debug)]
struct ChildFailure(u8);
impl fmt::Display for ChildFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "plan command exited {}", self.0)
    }
}
impl std::error::Error for ChildFailure {}

fn checked(command: &mut Command) -> Result<()> {
    let code = super::shell_exit(command.status()?);
    if code == 0 {
        Ok(())
    } else {
        Err(Box::new(ChildFailure(code)))
    }
}

fn write_list<T: AsRef<OsStr>>(path: &Path, entries: &[T]) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let mut contents = Vec::new();
    for entry in entries {
        contents.extend_from_slice(entry.as_ref().as_bytes());
        contents.push(0);
    }
    fs::write(path, contents)
}

#[derive(Default, serde::Serialize)]
struct Timing {
    started: i64,
    finished: i64,
    failed: i64,
    elapsed_ns: Option<i128>,
}

fn observation_file(path: &Path) -> Result<BTreeMap<String, Timing>> {
    let mut timers = BTreeMap::new();
    for line in fs::read_to_string(path)?.lines() {
        let row: Value = serde_json::from_str(line)?;
        let boundary = row.get("boundary").ok_or("missing boundary")?;
        if !matches!(boundary.as_str(), Some("duration" | "start" | "finish")) {
            continue;
        }
        let phase = row["phase"].as_str().ok_or("invalid phase")?;
        let item = timers.entry(phase.to_owned()).or_insert_with(|| Timing {
            elapsed_ns: Some(0),
            ..Timing::default()
        });
        if row["success"] == false {
            item.failed += 1;
        }
        let time = item.elapsed_ns.as_mut().unwrap();
        match boundary.as_str() {
            Some("duration") => {
                item.started += 1;
                item.finished += 1;
                *time += i128::from(row["elapsed_ns"].as_i64().ok_or("invalid duration")?);
            }
            value => {
                let ms = i128::from(row["monotonic_ms"].as_i64().ok_or("invalid timestamp")?)
                    * 1_000_000;
                if value == Some("start") {
                    item.started += 1;
                    *time -= ms;
                } else {
                    item.finished += 1;
                    *time += ms;
                }
            }
        }
    }
    for item in timers.values_mut() {
        if item.started != item.finished || item.elapsed_ns.is_some_and(|t| t < 0) {
            item.elapsed_ns = None;
        }
    }
    Ok(timers)
}

fn admission_command(binding: &str) -> Result<Command> {
    let executable = env::var_os(binding)
        .filter(|path| policy::admission_bound(path.as_encoded_bytes()))
        .ok_or_else(|| format!("missing installed admission binding: {binding}"))?;
    Ok(Command::new(executable))
}

fn scribe_command() -> Command {
    if let Some(executable) =
        env::var_os("TRURETURING_SCRIBE_CONTENT").filter(|value| !value.is_empty())
    {
        return Command::new(executable);
    }
    let mut command = Command::new("dotnet");
    command.arg(SCRIBE);
    command
}

fn report_stage(phase: &str, index: usize, report: &Path, command: &mut Command) -> Result<()> {
    let started = Instant::now();
    let result = checked(command);
    println!(
        "LEAN_INSPECTOR_STAGE {}",
        json!({"phase":phase,"batch":index,"status":if result.is_ok() {"passed"} else {"failed"}, "elapsed_ns":started.elapsed().as_nanos() as u64})
    );
    if phase == "report" {
        let log = report
            .with_extension("json.logs")
            .join("native-phases.jsonl");
        match observation_file(&log) {
            Ok(values) => println!("LEAN_INSPECTOR_TIMING {}", serde_json::to_string(&values)?),
            Err(_) => println!("LEAN_INSPECTOR_TIMING_UNAVAILABLE"),
        }
    }
    result
}

fn test_driver() -> Result<bool> {
    let config = fs::read_to_string("lakefile.toml")?;
    let data: toml::Table = toml::from_str(&config)?;
    Ok(match data.get("testDriver") {
        None => false,
        Some(toml::Value::Boolean(v)) => *v,
        Some(toml::Value::String(v)) => !v.is_empty(),
        Some(toml::Value::Integer(v)) => *v != 0,
        Some(toml::Value::Float(v)) => *v != 0.0,
        Some(toml::Value::Array(v)) => !v.is_empty(),
        Some(toml::Value::Table(v)) => !v.is_empty(),
        Some(toml::Value::Datetime(_)) => true,
    })
}

fn execute(
    changed: &Path,
    scope: &Path,
    base: Option<&OsStr>,
    protected: Option<&OsStr>,
) -> Result<u8> {
    let bytes = fs::read(changed)?;
    if !bytes.is_empty() && bytes.last() != Some(&0) {
        return Err("changed-path list must be NUL-terminated".into());
    }
    let paths = std::str::from_utf8(&bytes)?
        .split_terminator('\0')
        .collect::<Vec<_>>();
    if paths
        .iter()
        .any(|path| path.split('/').any(|part| matches!(part, "" | "." | "..")))
    {
        return Err("invalid changed path".into());
    }
    let input = fs::File::open(scope)?;
    let plan: Plan = serde_json::from_reader(&input)?;
    if plan
        .programs
        .iter()
        .chain(&plan.targets)
        .any(|s| !module_name(s))
    {
        return Err("invalid Lean module in scope".into());
    }
    println!(
        "CI_PR_LEAN report_targets={} program_targets={}",
        plan.targets.len(),
        plan.programs.len()
    );
    let mut producer = env::var_os("STRATALINT_LEAN_PRODUCER_DLL");
    if (!plan.programs.is_empty() || !plan.targets.is_empty())
        && matches!(
            env::var("GITHUB_EVENT_NAME").as_deref(),
            Ok("pull_request" | "push")
        )
        && producer.as_ref().is_none_or(|v| v.is_empty())
    {
        let output = Command::new("bash")
            .args([
                "tools/scripts/workflow/judge-lean-producer.sh",
                "tools/StrataLint.Cli/bin/Release/net10.0",
            ])
            .stderr(Stdio::inherit())
            .output()?;
        if !output.status.success() {
            return Err(Box::new(ChildFailure(super::shell_exit(output.status))));
        }
        producer = Some(String::from_utf8(output.stdout)?.trim().into());
    }
    let scoped = |program: &OsStr| {
        let mut c = Command::new(program);
        c.env("FULL_BUILD", "0");
        if let Some(v) = &producer {
            c.env("STRATALINT_LEAN_PRODUCER_DLL", v);
        }
        c
    };
    if !plan.programs.is_empty() {
        let workspace = env::var_os("TRURETURING_PROGRAM_WORKSPACE").filter(|s| !s.is_empty());
        let executable = workspace.as_deref().unwrap_or(OsStr::new("bash"));
        let mut build = scoped(executable);
        if workspace.is_some() {
            build
                .args(["--host-root", ".", "build-programs"])
                .args(&plan.programs);
        } else {
            build
                .args([CACHE, "lake", "-d", "tools/lean-inspector-reg", "build"])
                .args(plan.programs.iter().map(|m| format!("+{m}")));
        }
        checked(&mut build)?;
        let internal: Vec<_> = plan
            .programs
            .iter()
            .filter(|m| {
                Path::new("src")
                    .join(m.replace('.', "/"))
                    .with_extension("lean")
                    .is_file()
            })
            .collect();
        if !internal.is_empty() && test_driver()? {
            let mut test = scoped(executable);
            if workspace.is_some() {
                test.args(["--host-root", ".", "test-programs"]);
            } else {
                test.args([CACHE, "lake", "test", "--"]);
            }
            checked(test.args(internal))?;
        }
    }
    let temp = tempfile::Builder::new().prefix("ci-pr-lean-").tempdir()?;
    let mut reports = Vec::new();
    for (index, batch) in plan.report_batches(input)?.into_iter().enumerate() {
        let dir = temp.path().join(index.to_string());
        fs::create_dir(&dir)?;
        let report = dir.join("scoped-lean-report.json");
        let targets = format!("LEAN_TARGETS={}", batch.targets.join(" "));
        report_stage(
            "prepare",
            index,
            &report,
            scoped("make".as_ref()).args(["lean-report-prepare", &targets]),
        )?;
        report_stage(
            "report",
            index,
            &report,
            scoped("make".as_ref())
                .args(["lean-report-scoped", &targets])
                .env("LEAN_REPORT", &report)
                .env("LEAN_NUM_THREADS", "1"),
        )?;
        let roots = dir.join("roots");
        let documents = dir.join("documents");
        let files: Vec<_> = batch
            .targets
            .iter()
            .map(|m| format!("{}.lean", m.replace('.', "/")))
            .collect();
        write_list(&roots, &files)?;
        write_list(&documents, &batch.documents)?;
        let mut scribe = scribe_command();
        if env::var_os("DOTNET_GCConserveMemory").is_none()
            && env::var_os("COMPlus_GCConserveMemory").is_none()
        {
            scribe.env("DOTNET_GCConserveMemory", "9");
        }
        checked(
            scribe
                .args(["content-check", "--scoped", "--report"])
                .arg(&report)
                .arg("--targets-from")
                .arg(&roots)
                .arg("--paths-from")
                .arg(&documents),
        )?;
        reports.push(report);
    }
    let list = temp.path().join("reports");
    write_list(&list, &reports)?;
    let mut current = admission_command("TRURETURING_ADMISSION")?;
    current
        .arg("check-current")
        .arg("--changed-paths-from")
        .arg(changed)
        .arg("--scoped-reports-from")
        .arg(&list);
    if let Some(base) = base
        && paths.iter().any(|path| {
            *path == "Meta/tools-release.json" || path.starts_with("Golden/Frozen/state/")
        })
    {
        current.arg("--scope-base").arg(base);
    }
    let result = super::shell_exit(current.status()?);
    if let Some(base) = protected {
        let mut command = match admission_command("TRURETURING_DELTA_ADMISSION") {
            Ok(command) => command,
            Err(error) => {
                eprintln!("CI_CHECK_ERROR {error}");
                return Ok(policy::missing_delta_exit(result));
            }
        };
        let delta = super::shell_exit(
            command
                .args(["check-delta", "--protected-base"])
                .arg(base)
                .arg("--changed-paths-from")
                .arg(changed)
                .arg("--scoped-reports-from")
                .arg(list)
                .status()?,
        );
        Ok(policy::lean_plan_admission_exit(result, delta))
    } else {
        Ok(result)
    }
}

pub(super) fn run(args: &[OsString]) -> Result<u8> {
    let Some((changed, options)) = args.split_first() else {
        return Err("read-lean-plan requires a changed-path file".into());
    };
    let mut base = None;
    let mut protected = None;
    let mut scope = None;
    for pair in options.chunks(2) {
        let [flag, value] = pair else {
            return Err("missing Lean plan option value".into());
        };
        let field = match flag.to_str() {
            Some("--base") => &mut base,
            Some("--protected-base") => &mut protected,
            Some("--read-plan") => &mut scope,
            _ => return Err("unknown Lean plan option".into()),
        };
        *field = Some(value.as_os_str());
    }
    let result = execute(
        Path::new(changed),
        Path::new(scope.ok_or("missing --read-plan")?),
        base.or(protected),
        protected,
    );
    match result {
        Err(err) if err.is::<ChildFailure>() => Ok(err.downcast::<ChildFailure>().unwrap().0),
        other => other,
    }
}
