mod collect;
mod envelope;
mod lane_status;
mod policy;

use policy::{outcome, Gate};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::{fs::OpenOptionsExt, process::ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};

const REPORT: &str = ".lake/build/stratalint/scoped-lean-report.json";
const FROZEN: &str = "Meta/frozen-membership";
const ADMISSION: &str = "trureturing-admission";
const HEADER: &str = "Meta/research-header-check";

fn code(status: ExitStatus) -> u8 {
    status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .unwrap_or(1) as u8
}

fn execute(command: &mut Command) -> u8 {
    match command.status() {
        Ok(status) => code(status),
        Err(e) => {
            eprintln!("{e}");
            127
        }
    }
}

fn text(program: &str, args: &[&str]) -> String {
    let output = Command::new(program)
        .args(args)
        .stderr(Stdio::inherit())
        .output();
    match output {
        Ok(v) => String::from_utf8_lossy(&v.stdout)
            .trim_end_matches('\n')
            .to_owned(),
        Err(e) => {
            eprintln!("{e}");
            String::new()
        }
    }
}

fn mise_output(command: &mut Command) -> io::Result<String> {
    let result = command.output()?;
    if !result.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&result.stderr).into_owned(),
        ));
    }
    String::from_utf8(result.stdout).map_err(io::Error::other)
}

// Reject moving selectors, short versions and path components before activation.
fn release_pin(version: &str) -> bool {
    let mut parts = version.splitn(2, ['-', '+']);
    let core = parts.next().unwrap_or_default();
    version.matches('+').count() <= 1
        && core.split('.').count() == 3
        && core
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        && parts.next().is_none_or(|suffix| {
            suffix
                .split(['.', '+'])
                .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        })
}

fn header_program(profile: &Path, version: &str) -> io::Result<PathBuf> {
    if !release_pin(version) {
        return Err(io::Error::other(
            "expected a full research header release version",
        ));
    }
    // The current selection has an install_path even on first use. Let the
    // versioned exec install it before env tries the absolute executable.
    let json = mise_output(scoped_mise(profile).args([
        "ls",
        "--current",
        "--json",
        "http:trureturing-admission",
    ]))
    .map_err(|e| {
        if e.to_string().is_empty() {
            io::Error::other("research header lookup failed")
        } else {
            e
        }
    })?;
    let invalid = || io::Error::other("invalid research header installation selection");
    let rows: Vec<serde_json::Value> = serde_json::from_str(&json).map_err(|_| invalid())?;
    let [row] = rows.as_slice() else {
        return Err(invalid());
    };
    let source = Path::new(row["source"]["path"].as_str().ok_or_else(invalid)?);
    let dir = Path::new(row["install_path"].as_str().ok_or_else(invalid)?);
    let parent = dir.parent().and_then(Path::file_name);
    if !policy::header_selected(
        version.as_bytes(),
        row["requested_version"]
            .as_str()
            .ok_or_else(invalid)?
            .as_bytes(),
        row["version"].as_str().ok_or_else(invalid)?.as_bytes(),
        dir.file_name().ok_or_else(invalid)?.as_encoded_bytes(),
        source == env::current_dir()?.join(profile).join("mise.toml"),
        dir.is_absolute()
            && parent == Some("http-trureturing-admission".as_ref())
            && !dir
                .components()
                .any(|part| part == std::path::Component::ParentDir),
    ) {
        return Err(invalid());
    }
    Ok(dir.join(ADMISSION))
}

fn scoped_mise(profile: &Path) -> Command {
    let mut command = Command::new("mise");
    command
        .env("MISE_ACTIVATE_AGGRESSIVE", "1")
        .args(["--quiet", "-C"])
        .arg(profile);
    command
}

fn provider(profile: &Path, package: &str) -> io::Result<Command> {
    let value = mise_output(
        Command::new("mise")
            .args(["--quiet", "config", "get", "--file"])
            .arg(profile.join("mise.toml"))
            .arg(format!("tools.\"http:{package}\".version")),
    )?;
    let (version, program) = if package == ADMISSION {
        let pin = value.strip_suffix('\n').unwrap_or(&value);
        (pin, header_program(profile, pin)?)
    } else {
        (value.trim(), PathBuf::from(package))
    };
    let mut command = scoped_mise(profile);
    command
        .args([
            "exec",
            &format!("http:{package}@{version}"),
            "--",
            "/usr/bin/env",
            "-C",
        ])
        .arg(env::current_dir()?)
        .arg(program);
    Ok(command)
}

fn require_base(anchor: &Path, target: &Path) -> bool {
    let check = || -> io::Result<bool> {
        let mut cmd = provider(&anchor.join("Meta/research-worktree"), "chrono-worktree")?;
        cmd.arg("require-common-dir");
        if let Some(base) = env::var_os("OP_BASE_GIT").filter(|v| !v.is_empty()) {
            cmd.arg("--common-dir").arg(std::path::absolute(base)?);
        } else {
            cmd.arg("--anchor").arg(anchor);
        }
        let result = cmd.arg("--path").arg(target).output()?;
        if !matches!(result.status.code(), Some(0 | 1)) {
            return Err(io::Error::other(
                String::from_utf8_lossy(&result.stderr).into_owned(),
            ));
        }
        let reply: serde_json::Value = serde_json::from_slice(&result.stdout)?;
        let actual = reply["common_dir"]
            .as_str()
            .ok_or_else(|| io::Error::other("missing common_dir"))?;
        let expected = reply["expected_common_dir"]
            .as_str()
            .ok_or_else(|| io::Error::other("missing expected_common_dir"))?;
        if !result.status.success() {
            eprintln!(
                "BASE_CHECK_FOREIGN_CLONE path={} common-dir={actual} expected={expected}",
                target.display()
            );
            return Ok(false);
        }
        let free = Command::new("df")
            .args(["-g", "/System/Volumes/Data"])
            .output()?;
        let raw = String::from_utf8_lossy(&free.stdout);
        let columns = raw
            .lines()
            .last()
            .and_then(|s| s.split_whitespace().nth(3))
            .unwrap_or("");
        println!(
            "BASE_CHECK_OK path={} common-dir={actual} free-gi={columns}",
            target.display()
        );
        Ok(true)
    };
    check().unwrap_or_else(|error| {
        eprintln!("BASE_CHECK_PROVIDER_FAILED {error}");
        false
    })
}

struct StageLog {
    path: PathBuf,
    output: File,
}

impl StageLog {
    fn new(stage: &str) -> io::Result<Self> {
        let path = PathBuf::from(format!("/tmp/op-land-{stage}-{}.log", std::process::id()));
        let output = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        Ok(Self { path, output })
    }

    fn run(&self, command: &mut Command) -> io::Result<u8> {
        Ok(execute(
            command
                .stdout(self.output.try_clone()?)
                .stderr(self.output.try_clone()?),
        ))
    }

    fn tail(&self, count: usize, limit: usize, matchers: &[&str]) -> io::Result<()> {
        use std::collections::VecDeque;
        let mut rows = VecDeque::new();
        for line in BufReader::new(File::open(&self.path)?).split(b'\n') {
            let raw = line?;
            let text = String::from_utf8_lossy(&raw);
            if matchers.is_empty() || matchers.iter().any(|m| text.contains(m)) {
                if rows.len() == count {
                    rows.pop_front();
                }
                rows.push_back(text.chars().take(limit).collect::<String>());
            }
        }
        for row in rows {
            println!("{row}");
        }
        Ok(())
    }
}

fn deposit(args: &[String]) -> io::Result<u8> {
    let anchor = env::current_dir()?;
    if env::set_current_dir(&args[0]).is_err() {
        println!("LAND_FAIL_CD {}", args[0]);
        return Ok(9);
    }
    let target = env::current_dir()?;
    let guard = outcome(Gate::Worktree, require_base(&anchor, &target));
    if guard != 0 {
        println!("LAND_ABORT_FOREIGN_CLONE");
        return Ok(guard);
    }
    let module = &args[1];
    let relative = format!("{module}.lean");
    let frozen = PathBuf::from("Golden/Frozen/state").join(format!("{relative}.json"));
    let git = |args: &[&str]| text("git", args);
    println!(
        "LAND_START={} HEAD0={} BRANCH={}",
        text("date", &["+%T"]),
        git(&["rev-parse", "--short", "HEAD"]),
        git(&["rev-parse", "--abbrev-ref", "HEAD"])
    );
    let fetch = execute(Command::new("git").args(["fetch", "-q", "origin", "dev"]));
    let merge = if fetch == 0 {
        execute(Command::new("git").args(["merge", "-q", "--no-edit", "origin/dev"]))
    } else {
        fetch
    };
    println!(
        "MERGE_DEV_EXIT={merge} HEAD1={} dev={}",
        git(&["rev-parse", "--short", "HEAD"]),
        git(&["rev-parse", "--short", "origin/dev"])
    );
    let ancestor =
        execute(Command::new("git").args(["merge-base", "--is-ancestor", "origin/dev", "HEAD"]))
            == 0;
    println!("BASE_IS_ANCESTOR={}", if ancestor { "yes" } else { "no" });
    let guard = outcome(Gate::Ancestry, ancestor);
    if guard != 0 {
        return Ok(guard);
    }

    let report = StageLog::new("report")?;
    let targets = format!("LEAN_TARGETS={}", module.replace('/', "."));
    let mut result = report.run(Command::new("make").args(["lean-report-prepare", &targets]))?;
    if result == 0 {
        result = report.run(Command::new("make").args(["lean-report-scoped", &targets]))?;
    }
    println!("LEAN_REPORT_EXIT={result}");
    if result != 0 {
        report.tail(20, usize::MAX, &[])?;
        return Ok(result);
    }
    println!(
        "{}",
        text("ls", &["-la", REPORT])
            .chars()
            .take(120)
            .collect::<String>()
    );
    let align = StageLog::new("align")?;
    let result = align.run(Command::new("make").args([
        "--no-print-directory",
        "research-ledger-add",
        &format!("RESEARCH_MODULE={relative}"),
        &format!("RESEARCH_REPORT={REPORT}"),
    ]))?;
    println!("LEDGER_ALIGN_EXIT={result}");
    align.tail(
        3,
        300,
        &["selectors_considered", "added=", "conflicts=", "LEDGER"],
    )?;
    let guard = outcome(Gate::FrozenState, frozen.is_file());
    if guard != 0 {
        println!("FROZEN_STATE=MISSING");
        align.tail(20, usize::MAX, &[])?;
        return Ok(guard);
    }
    let bytes = fs::read(&frozen)?;
    println!(
        "FROZEN_STATE=present {}",
        String::from_utf8_lossy(&bytes[..200.min(bytes.len())]).trim_end_matches('\n')
    );
    let result = provider(Path::new(FROZEN), "trureturing-frozen-refresh")
        .map(|mut cmd| execute(cmd.args(["membership", &relative])))
        .unwrap_or_else(|e| {
            eprintln!("{e}");
            1
        });
    println!("LEDGER_FROZEN_EXIT={result}");

    for i in 1..=2 {
        let log = StageLog::new(&format!("emit{i}"))?;
        let status = log.run(Command::new("make").arg("emit"))?;
        println!("EMIT{i}_EXIT={status}");
        if i == 1 {
            log.tail(6, 300, &["describe red", "changed"])?;
        } else {
            log.tail(2, 200, &[])?;
        }
        let guard = outcome(Gate::Emission, status == 0);
        if guard != 0 {
            if i == 1 {
                println!("LAND_ABORT_EMIT log={}", log.path.display());
            } else {
                println!("LAND_ABORT_EMIT2");
            }
            return Ok(guard);
        }
    }

    let status = provider(Path::new(HEADER), ADMISSION)
        .map(|mut cmd| execute(cmd.args(["header-check", &relative])))
        .unwrap_or_else(|e| {
            eprintln!("{e}");
            1
        });
    println!("HEADER_EXIT={status}");
    let guard = policy::header_exit(status);
    if guard != 0 {
        println!("LAND_ABORT_HEADER");
        return Ok(guard);
    }
    execute(Command::new("git").args(["status", "--short"]));
    execute(Command::new("git").args(["add", "-A"]));
    let mut msg = StageLog::new("message")?;
    writeln!(msg.output, "{}", args[3])?;
    if let Some(trailer) = args.get(4).filter(|p| Path::new(p).is_file()) {
        writeln!(msg.output)?;
        io::copy(&mut File::open(trailer)?, &mut msg.output)?;
    }
    let commit = execute(
        Command::new("git")
            .args(["commit", "-q", "-F"])
            .arg(&msg.path),
    );
    println!("COMMIT_EXIT={commit} HEAD={}", git(&["rev-parse", "HEAD"]));
    for line in git(&["show", "--stat", "--format=%h %s", "HEAD"])
        .lines()
        .take(20)
    {
        println!("{line}");
    }
    let changed = git(&["show", "--name-only", "--format=", "HEAD"]);
    let state = changed
        .lines()
        .find(|p| p.starts_with("Golden/Frozen/state/"))
        .unwrap_or("");
    println!("ACCEPTED_STATE={state}");
    if let Ok(raw) = fs::read(state) {
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) {
            println!(
                "STATEMENT_ID={}",
                value["statement_id"].as_str().unwrap_or("None")
            );
        }
    }
    let push = StageLog::new("push")?;
    let status = push.run(Command::new("git").env("GIT_TERMINAL_PROMPT", "0").args([
        "-c",
        "credential.helper=!gh auth git-credential",
        "push",
        "-u",
        "--",
        "origin",
        &args[2],
    ]))?;
    println!("PUSH_EXIT={status}");
    push.tail(2, usize::MAX, &[])?;
    println!("LAND_END={}", text("date", &["+%T"]));
    Ok(0)
}

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|arg| arg == "--lane-status") {
        return ExitCode::from(lane_status::run(&args[1..]));
    }
    if args.first().is_some_and(|arg| arg == "--collect-lane") {
        return ExitCode::from(collect::run(&args[1..]));
    }
    if args.len() < 4 || args[..4].iter().any(String::is_empty) {
        eprintln!("usage: trureturing-research-deposit WORKTREE MODULE BRANCH TITLE [TRAILER]");
        return ExitCode::from(1);
    }
    match deposit(&args) {
        Ok(status) => ExitCode::from(status),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}
