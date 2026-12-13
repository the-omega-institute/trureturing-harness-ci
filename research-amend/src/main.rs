mod policy;

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

fn text(tool: &str, args: &[&str]) -> io::Result<String> {
    let result = Command::new(tool)
        .args(args)
        .stderr(Stdio::inherit())
        .output()?;
    if !result.status.success() {
        return Err(io::Error::other(format!(
            "{tool} {} exited {}",
            args.join(" "),
            result.status
        )));
    }
    Ok(String::from_utf8_lossy(&result.stdout)
        .trim_end_matches('\n')
        .to_owned())
}

fn logged(command: &mut Command, name: &str) -> io::Result<(i32, PathBuf)> {
    let path = PathBuf::from(format!("/tmp/op-amend-{name}-{}.log", std::process::id()));
    let log = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)?;
    let status = command.stdout(log.try_clone()?).stderr(log).status();
    let code = match status {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("{e}");
            127
        }
    };
    Ok((code, path))
}

fn corpus() -> io::Result<(i32, PathBuf)> {
    let profile = "Meta/research-renderer-corpus";
    let path = format!("{profile}/mise.toml");
    if Path::new(&path).is_file() {
        let version = text(
            "mise",
            &[
                "--quiet",
                "config",
                "get",
                "--file",
                &path,
                "tools.\"http:trureturing-scribe\".version",
            ],
        )?;
        let mut command = Command::new("mise");
        command.env("MISE_ACTIVATE_AGGRESSIVE", "1").args([
            "--quiet",
            "-C",
            profile,
            "exec",
            &format!("http:trureturing-scribe@{version}"),
            "--",
            "trureturing-scribe",
            "renderer-corpus",
        ]);
        logged(&mut command, "scribe")
    } else {
        let mut command = Command::new("dotnet");
        command.args([
            "test",
            "tools/tests/StrataLint.Scribe.Tests/StrataLint.Scribe.Tests.csproj",
            "--configuration",
            "Release",
            "--filter",
            "FullyQualifiedName~FormulaCorpusInventoryTests",
        ]);
        logged(&mut command, "scribe")
    }
}

fn amend(worktree: &Path) -> io::Result<u8> {
    if env::set_current_dir(worktree).is_err() {
        println!("AMEND_FAIL_CD {}", worktree.display());
        return Ok(9);
    }
    println!(
        "AMEND_START={} HEAD0={}",
        text("date", &["+%T"])?,
        text("git", &["rev-parse", "--short", "HEAD"])?
    );
    let dirty = text("git", &["status", "--porcelain", "--", "*.lean"])?;
    let refusal = policy::lean_guard(!dirty.is_empty());
    if refusal != 0 {
        println!("AMEND_REFUSED_LEAN_CHANGED");
        for line in dirty.lines().take(20) {
            println!("{line}");
        }
        println!(
            "A Lean source changed, so the declaration set may have changed and the frozen state"
        );
        println!("pin is no longer bound to this tree. Run op-land.sh instead.");
        return Ok(refusal);
    }
    Command::new("git").args(["status", "--short"]).status()?;
    for stage in [1, 2] {
        let (code, path) = logged(Command::new("make").arg("emit"), &format!("emit{stage}"))?;
        println!("EMIT{stage}_EXIT={code}");
        if stage == 1 {
            for line in BufReader::new(fs::File::open(&path)?)
                .lines()
                .map_while(Result::ok)
                .filter(|line| line.contains("describe red"))
                .take(5)
            {
                println!("{}", line.chars().take(300).collect::<String>());
            }
        }
        let outcome = policy::emit_guard(code);
        if outcome != 0 {
            if stage == 1 {
                println!("AMEND_ABORT_EMIT log={}", path.display());
            } else {
                println!("AMEND_ABORT_EMIT2");
            }
            return Ok(outcome);
        }
    }
    // The historic caller reports corpus failure and still submits the prose-only amendment.
    match corpus() {
        Ok((code, path)) => {
            println!("SCRIBE_TEST_EXIT={code}");
            if let Some(line) = BufReader::new(fs::File::open(path)?)
                .lines()
                .map_while(Result::ok)
                .filter(|line| line.contains("Passed!") || line.contains("Failed!"))
                .last()
            {
                println!("{line}");
            }
        }
        Err(error) => {
            eprintln!("{error}");
            println!("SCRIBE_TEST_EXIT=1");
        }
    }
    Command::new("git").args(["add", "-A"]).status()?;
    let code = Command::new("git")
        .args(["commit", "-q", "--amend", "--no-edit"])
        .status()?
        .code()
        .unwrap_or(1);
    println!(
        "AMEND_EXIT={code} HEAD={}",
        text("git", &["rev-parse", "HEAD"])?
    );
    let summary = text("git", &["show", "--stat", "--format=%h %s", "HEAD"])?;
    let lines = summary.lines().collect::<Vec<_>>();
    for line in &lines[lines.len().saturating_sub(9)..] {
        println!("{line}");
    }
    let changed = text("git", &["show", "--name-only", "--format=", "HEAD"])?;
    if let Some(path) = changed
        .lines()
        .find(|line| line.starts_with("Golden/Frozen/state/"))
    {
        match fs::read(path).and_then(|bytes| {
            serde_json::from_slice::<serde_json::Value>(&bytes).map_err(io::Error::other)
        }) {
            Ok(value) => println!(
                "STATEMENT_ID={}",
                value["statement_id"].as_str().unwrap_or("None")
            ),
            Err(error) => eprintln!("{error}"),
        }
    }
    println!("AMEND_END={}", text("date", &["+%T"])?);
    Ok(0)
}

fn main() -> ExitCode {
    let Some(arg) = env::args_os().nth(1).filter(|arg| !arg.is_empty()) else {
        eprintln!("usage: trureturing-research-amend WORKTREE");
        return ExitCode::from(1);
    };
    match amend(Path::new(&arg)) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
    }
}
