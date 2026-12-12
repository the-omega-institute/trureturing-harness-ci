use serde::Deserialize;
use serde_json::{Value, json};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use tempfile::NamedTempFile;
use trureturing_ci_detect::policy;

type Result<T> = std::result::Result<T, Failure>;

struct Failure(u8, String);

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self(16, format!("BRIEF_IO_ERROR {error}"))
    }
}
impl From<serde_json::Error> for Failure {
    fn from(error: serde_json::Error) -> Self {
        Self(13, format!("BRIEF_INVALID_INPUT JSONDecodeError: {error}"))
    }
}
fn brief(code: u8, message: &str) -> Failure {
    Failure(code, format!("BRIEF_ERROR {message}"))
}

fn read_command(program: &str, args: &[&str], directory: &Path) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(directory)
        .output()
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                brief(12, &format!("missing tool: {program}"))
            } else {
                e.into()
            }
        })?;
    if !out.status.success() {
        return Err(Failure(
            16,
            format!(
                "BRIEF_IO_ERROR {program} {args:?}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    String::from_utf8(out.stdout)
        .map(|text| text.replace("\r\n", "\n").replace('\r', "\n"))
        .map_err(|e| Failure(13, format!("BRIEF_INVALID_INPUT UnicodeDecodeError: {e}")))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    name: String,
    status: String,
    database_id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    name: String,
    conclusion: String,
    database_id: u64,
}

#[derive(Deserialize)]
struct Jobs {
    jobs: Vec<Job>,
}

fn summary(job: Option<&Job>) -> String {
    job.map_or_else(
        || "None".to_owned(),
        |j| format!("({}, '{}')", j.database_id, j.conclusion),
    )
}

fn rules(log: &str) -> Result<(usize, usize)> {
    let mut steps = 0;
    let mut blocks = 0;
    for line in log.lines() {
        let Some(start) = line.find("{\"executed\"") else {
            continue;
        };
        let Ok(reading) = serde_json::from_str::<Value>(line[start..].trim()) else {
            continue;
        };
        steps += 1;
        if let Some(diagnostics) = reading.get("diagnostics") {
            for entry in diagnostics
                .as_array()
                .ok_or_else(|| brief(13, "invalid rules diagnostics"))?
            {
                let value = entry.get("AdmissionEffect");
                if value.and_then(Value::as_f64) == Some(1.0)
                    || value.and_then(Value::as_bool) == Some(true)
                {
                    blocks += 1;
                }
            }
        }
    }
    if steps == 0 {
        return Err(brief(13, "CI_BODY_FAIL no-rules-readings"));
    }
    Ok((steps, blocks))
}

#[derive(Deserialize)]
struct Edit {
    lines: usize,
    body: String,
}

fn render(root: &Path, input: Value) -> Result<std::result::Result<Edit, u8>> {
    let mut child = Command::new("mise")
        .arg("-C")
        .arg(root.join("Meta/final-ci-body"))
        .args([
            "exec",
            "http:trureturing-scribe-final-ci-body",
            "--",
            "trureturing-scribe",
            "final-ci-body",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut stdin = child.stdin.take().expect("piped input");
    let bytes = serde_json::to_vec(&input)?;
    // A rolled-back renderer may return before reading a long PR body.
    let writer = std::thread::spawn(move || stdin.write_all(&bytes));
    let output = child.wait_with_output()?;
    let wrote = writer
        .join()
        .map_err(|_| io::Error::other("renderer input thread failed"))?;
    if !output.status.success() {
        io::stdout().write_all(&output.stdout)?;
        return Ok(Err(output
            .status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .unwrap_or(16)));
    }
    wrote?;
    Ok(Ok(serde_json::from_slice(&output.stdout)?))
}

fn state_dir() -> Result<PathBuf> {
    for (key, suffix) in [
        ("OP_STATE", ""),
        ("XDG_STATE_HOME", "trureturing-op"),
        ("HOME", ".local/state/trureturing-op"),
    ] {
        if let Some(value) = env::var_os(key).filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(value).join(suffix));
        }
    }
    Err(brief(11, "state directory missing"))
}

fn mirror_reading(required: &str, checks: impl io::Read) -> Result<&'static str> {
    let mut required: Vec<String> = serde_json::from_str(required)?;
    if required.is_empty() || required.iter().any(String::is_empty) {
        return Err(brief(13, "expected nonempty required check names"));
    }
    required.sort_unstable();
    let checks: Vec<Value> = serde_json::from_reader(checks)?;
    if checks.iter().any(|check| !check.is_object()) {
        return Err(brief(13, "expected GitHub check objects"));
    }
    let mut names: Vec<_> = checks.iter().map(|check| check["name"].as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let exact_names = names
        .iter()
        .copied()
        .eq(required.iter().map(|name| Some(name.as_str())));
    let red = checks
        .iter()
        .any(|check| matches!(check["bucket"].as_str(), Some("fail" | "cancel")));
    let all_pass = checks.iter().all(|check| check["bucket"] == "pass");
    Ok(match policy::mirror_verdict(red, exact_names, all_pass) {
        policy::MirrorVerdict::Red => "red",
        policy::MirrorVerdict::Green => "green",
        policy::MirrorVerdict::Incomplete => "incomplete",
    })
}

fn run() -> Result<u8> {
    let args: Vec<_> = env::args().skip(1).collect();
    if let [flag, required] = args.as_slice()
        && flag == "--mirror-verdict"
    {
        println!("{}", mirror_reading(required, io::stdin().lock())?);
        return Ok(0);
    }
    let [pr, head] = args.as_slice() else {
        return Err(brief(10, "invalid arguments; see module usage"));
    };
    if args.iter().any(|a| a.starts_with("--invalid")) {
        return Err(brief(10, "invalid arguments; see module usage"));
    }
    let scratch = env::var_os("OP_SCRATCH")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| brief(11, "OP_SCRATCH required"))?;
    if !Path::new(&scratch).is_dir() {
        return Err(brief(
            11,
            &format!(
                "scratch directory missing: {}",
                Path::new(&scratch).display()
            ),
        ));
    }
    if let Ok(name) = env::var("OP_NAME_PREFIX")
        && !name.is_empty()
        && (!name.as_bytes()[0].is_ascii_alphanumeric()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
    {
        return Err(brief(13, &format!("invalid name: {name}")));
    }
    if pr.is_empty()
        || !pr.bytes().all(|b| b.is_ascii_digit())
        || head.len() != 40
        || !head
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(brief(13, "numeric PR and full head SHA required"));
    }
    let root = match env::var_os("TRURETURING_RESEARCH_REPOSITORY") {
        Some(root) => PathBuf::from(root),
        None => PathBuf::from(
            read_command("git", &["rev-parse", "--show-toplevel"], Path::new("."))?.trim(),
        ),
    };
    let remote = read_command("git", &["remote", "get-url", "origin"], &root)?;
    let origin = remote.trim().trim_end_matches(".git");
    let repo = origin
        .rsplit_once("github.com/")
        .or_else(|| origin.rsplit_once("github.com:"))
        .map_or(origin, |(_, tail)| tail);
    let gh = |args: &[&str]| read_command("gh", args, &root);
    let runs: Vec<Run> = serde_json::from_str(&gh(&[
        "run",
        "list",
        "--commit",
        head,
        "--event",
        "pull_request",
        "--json",
        "databaseId,conclusion,status,name",
        "-R",
        repo,
    ])?)?;
    let Some(run) = runs
        .into_iter()
        .find(|r| r.status == "completed" && r.name == "CI")
    else {
        println!("CI_BODY_FAIL no-completed-run");
        return Ok(1);
    };
    let id = run.database_id.to_string();
    let jobs: Jobs =
        serde_json::from_str(&gh(&["run", "view", &id, "--json", "jobs", "-R", repo])?)?;
    let job = |name: &str| jobs.jobs.iter().rev().find(|j| j.name == name);
    let required = job("required");
    let current = job("current");
    let (Some(required), Some(current)) = (required, current) else {
        println!(
            "CI_BODY_FAIL not-green {} {}",
            summary(required),
            summary(current)
        );
        return Ok(1);
    };
    if !policy::research_ci_green(
        required.conclusion == "success",
        current.conclusion == "success",
    ) {
        println!(
            "CI_BODY_FAIL not-green {} {}",
            summary(Some(required)),
            summary(Some(current))
        );
        return Ok(1);
    }
    let log = gh(&[
        "api",
        "--allow-escape-sequences",
        &format!("repos/{repo}/actions/jobs/{}/logs", current.database_id),
    ])?;
    let (steps, blocks) = rules(&log)?;
    let delivered = gh(&[
        "pr",
        "view",
        pr,
        "--json",
        "headRefOid",
        "-q",
        ".headRefOid",
        "-R",
        repo,
    ])?;
    if delivered.trim() != head {
        return Err(brief(13, "CI_BODY_FAIL head-mismatch"));
    }
    let body = gh(&[
        "pr", "view", pr, "--json", "body", "-q", ".body", "-R", repo,
    ])?;
    let edit = match render(
        &root,
        json!({"pr":pr,"head":head,"repository":repo,"body":body,"run":run.database_id,"required":required.database_id,"current":current.database_id,"steps":steps,"blocks":blocks}),
    )? {
        Ok(edit) => edit,
        Err(code) => return Ok(code),
    };
    let dir = state_dir()?;
    fs::create_dir_all(&dir)?;
    let mut snapshot = NamedTempFile::new_in(&dir)?;
    snapshot.write_all(edit.body.as_bytes())?;
    let saved = dir.join(format!("ci-body-{pr}.md"));
    // Preserve the operator's named state file and give gh this invocation's exact bytes.
    let mut state = NamedTempFile::new_in(&dir)?;
    state.write_all(edit.body.as_bytes())?;
    state.persist(&saved).map_err(|e| e.error)?;
    gh(&[
        "pr",
        "edit",
        pr,
        "-R",
        repo,
        "--body-file",
        snapshot
            .path()
            .to_str()
            .ok_or_else(|| brief(13, "non-UTF-8 state path"))?,
    ])?;
    println!(
        "CI_BODY_OK {} lines; run {} blocks {}",
        edit.lines, id, blocks
    );
    Ok(0)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(Failure(code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_the_exact_integration_check_set() {
        for (required, checks, expected) in [
            (
                r#"["required"]"#,
                json!([{"name":"required","bucket":"pass"}]),
                "green",
            ),
            (
                r#"["b","a"]"#,
                json!([{"name":"a","bucket":"pass"},{"name":"b","bucket":"pass"},{"name":"a","bucket":"pass"}]),
                "green",
            ),
            (r#"["required"]"#, json!([]), "incomplete"),
            (
                r#"["a","b"]"#,
                json!([{"name":"a","bucket":"pass"}]),
                "incomplete",
            ),
            (
                r#"["a"]"#,
                json!([{"name":"a","bucket":"pass"},{"name":"b","bucket":"pass"}]),
                "incomplete",
            ),
            (
                r#"["required"]"#,
                json!([{"name":"required","bucket":"pending"}]),
                "incomplete",
            ),
            (
                r#"["required"]"#,
                json!([{"name":"required","bucket":"skipping"}]),
                "incomplete",
            ),
            (r#"["required"]"#, json!([{"bucket":"pass"}]), "incomplete"),
            (r#"["a","b"]"#, json!([{"name":"x","bucket":"fail"}]), "red"),
            (
                r#"["required"]"#,
                json!([{"name":"required","bucket":"pass"},{"name":"required","bucket":"cancel"}]),
                "red",
            ),
        ] {
            assert_eq!(
                mirror_reading(required, checks.to_string().as_bytes()).ok(),
                Some(expected)
            );
        }
        for (required, checks) in [
            ("[]", "[]"),
            ("null", "[]"),
            (r#"["required"]"#, "bad"),
            (r#"["required"]"#, "[1]"),
        ] {
            assert!(mirror_reading(required, checks.as_bytes()).is_err());
        }
    }

    #[test]
    fn reads_only_whole_rules_objects_and_counts_block_effects() {
        let log = "noise\n2026 {\"executed\":\n2026 {\"executed\":[],\"diagnostics\":[{\"AdmissionEffect\":1},{\"AdmissionEffect\":0}]}\n2026 {\"executed\":[],\"diagnostics\":[]}\n";
        assert!(matches!(rules(log), Ok((2, 1))));
        assert!(matches!(rules("no readings"), Err(Failure(13, _))));
    }
}
