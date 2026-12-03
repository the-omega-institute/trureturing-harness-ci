use std::env;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, ExitCode};
use trureturing_ci_detect::{Result, ValidatedRegistry, policy, read_registry};

fn append_output(record: &str) -> Result<()> {
    let path = env::var_os("GITHUB_OUTPUT").ok_or("GITHUB_OUTPUT is required")?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(record.as_bytes())?;
    Ok(())
}

fn describe(contract: &ValidatedRegistry, name: &str) -> Result<()> {
    let raw = contract
        .units
        .get(name)
        .ok_or_else(|| format!("unknown unit: {name}"))?;
    let value: serde_json::Value = serde_json::from_str(raw.get())?;
    // Actions receives one compact JSON line in registry field order, with ASCII escapes.
    let mut record = String::from("definition=");
    for ch in serde_json::to_string(&value)?.chars() {
        if ch < '\u{7f}' {
            record.push(ch);
        } else {
            for word in ch.encode_utf16(&mut [0; 2]) {
                write!(record, "\\u{word:04x}")?;
            }
        }
    }
    record.push('\n');
    append_output(&record)
}

enum Operation<'a> {
    Select(&'a Path),
    Describe(&'a str),
    JudgeRecipe,
}

fn write_judge_recipe(arguments: &[String]) -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for (index, arg) in arguments.iter().enumerate() {
        if index != 0 {
            out.write_all(b" ")?;
        }
        // The source job hashes the shlex.join representation, including its final newline.
        if arg.bytes().all(policy::plain_recipe_byte) {
            out.write_all(arg.as_bytes())?;
        } else {
            write!(out, "'{}'", arg.replace('\'', "'\"'\"'"))?;
        }
    }
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args
        .first()
        .is_some_and(|flag| flag == "--omega-activation")
    {
        let unchanged_workflow = match &args[1..] {
            [] => false,
            [flag] if flag == "--unchanged-workflow" => true,
            _ => {
                return Err(
                    "usage: --omega-activation [--unchanged-workflow] < CHANGED_PATHS".into(),
                );
            }
        };
        let mut paths = Vec::new();
        io::stdin().lock().read_to_end(&mut paths)?;
        let route = trureturing_ci_detect::omega_activation(&paths, unchanged_workflow)?;
        println!(
            "{}",
            match route {
                policy::OmegaActivation::Run => "run",
                policy::OmegaActivation::Headers => "headers",
                policy::OmegaActivation::Skip => "skip",
            }
        );
        return Ok(());
    }
    let operation = match args.as_slice() {
        [path] => Operation::Select(Path::new(path)),
        [flag, name] if flag == "--describe" => {
            Operation::Describe(name.to_str().ok_or("invalid unit name")?)
        }
        [flag, name] if flag == "--current" && name == "judge-recipe" => Operation::JudgeRecipe,
        _ => return Err(
            "usage: trureturing-ci-detect CHANGED_PATHS | --describe UNIT | --current judge-recipe"
                .into(),
        ),
    };
    let registry = read_registry(match operation {
        Operation::Select(path) => Some(path),
        _ => None,
    })?;
    match operation {
        Operation::Describe(name) => return describe(&registry, name),
        Operation::JudgeRecipe => return write_judge_recipe(&registry.judge_build_args),
        Operation::Select(_) => {}
    }
    let ValidatedRegistry {
        revision,
        map_text,
        hits,
        current_work: (report, delta, source_delta),
        ..
    } = registry;
    let tree = Command::new("git")
        .args(["rev-parse", "HEAD^{tree}"])
        .output()?;
    if !tree.status.success() {
        return Err(String::from_utf8_lossy(&tree.stderr).into_owned().into());
    }
    let candidate = std::str::from_utf8(&tree.stdout)?.trim();
    let purpose = if env::var("GITHUB_EVENT_NAME").as_deref() == Ok("pull_request") {
        "pull-request"
    } else {
        "push"
    };
    let base = env::var("CI_BASE").ok().filter(|v| !v.is_empty());
    let record = format!(
        "hits={map_text}\nreport={report}\ndelta={delta}\nsource-delta={source_delta}\nfull-report=false\ncontract_revision={revision}\n"
    );
    append_output(&record)?;
    println!(
        "CI_SELECTION {}",
        serde_json::json!({
            "hits": hits, "report": report, "delta": delta, "source-delta": source_delta,
            "full-report": false, "contract_revision": revision, "candidate": candidate,
            "purpose": purpose, "base": base,
        })
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("CI_DETECT_ERROR {error}");
            ExitCode::from(2)
        }
    }
}
