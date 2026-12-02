mod policy;

use serde::Deserialize;
use serde::de::{self, MapAccess, Visitor};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fmt;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    #[serde(rename = "CI_UNITS")]
    rules: Vec<String>,
    #[serde(deserialize_with = "unit_names")]
    units: BTreeMap<String, Box<RawValue>>,
    current: Box<RawValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Current {
    report_paths: String,
    delta_paths: String,
    judge_build_args: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unit {
    #[serde(rename = "dotnet")]
    _dotnet: bool,
    lean: String,
    project: String,
    command: String,
    #[serde(rename = "cache-dependency-path")]
    _cache_dependency_path: String,
}

// A serde struct also accepts a positional array. This contract requires named JSON members.
fn object<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T> {
    if !text.trim_start().starts_with('{') {
        return Err("expected a JSON object".into());
    }
    Ok(serde_json::from_str(text)?)
}

fn unit_names<'de, D: de::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, Box<RawValue>>, D::Error> {
    struct Units;
    impl<'de> Visitor<'de> for Units {
        type Value = BTreeMap<String, Box<RawValue>>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a map of unique unit names")
        }

        fn visit_map<M: MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut units = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, Box<RawValue>>()? {
                if units.insert(key, value).is_some() {
                    return Err(de::Error::custom("duplicate unit name"));
                }
            }
            Ok(units)
        }
    }
    deserializer.deserialize_map(Units)
}

fn has_text(s: &str) -> bool {
    s.chars()
        .any(|ch| !(ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch)))
}

fn select(rules: &[String], manifest: &Path) -> Result<(String, BTreeMap<String, bool>)> {
    let mut child = Command::new("chrono-ci")
        .arg("select-path-units")
        .arg(manifest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let sent = serde_json::to_writer(child.stdin.take().ok_or("selector has no stdin")?, rules);
    let output = child.wait_with_output()?;
    sent?;
    if !output.status.success() {
        return Err(format!("chrono-ci rejected the path selection ({})", output.status).into());
    }
    let text = String::from_utf8(output.stdout)?;
    let hits = object(&text)?;
    Ok((text, hits))
}

fn scope(patterns: String, manifest: &Path) -> Result<bool> {
    let (_, hits) = select(&["[scope]".into(), patterns], manifest)?;
    hits.get("scope")
        .copied()
        .ok_or_else(|| "missing current scope".into())
}

fn append_output(record: &str) -> Result<()> {
    let path = env::var_os("GITHUB_OUTPUT").ok_or("GITHUB_OUTPUT is required")?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(record.as_bytes())?;
    Ok(())
}

fn describe(contract: &Registry, name: &str) -> Result<()> {
    let raw = contract
        .units
        .get(name)
        .ok_or_else(|| format!("unknown unit: {name}"))?;
    let value: serde_json::Value = object(raw.get())?;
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
    let raw = fs::read_to_string("Meta/ci-units.json")?;
    let revision = Sha256::digest(raw.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let contract: Registry = object(raw.strip_prefix('\u{feff}').unwrap_or(&raw))?;
    let current: Current = object(contract.current.get())?;
    if current.judge_build_args.is_empty() || current.judge_build_args.iter().any(String::is_empty)
    {
        return Err("invalid judge recipe".into());
    }
    for (name, definition) in &contract.units {
        let unit: Unit = object(definition.get())?;
        if !matches!(unit.lean.as_str(), "none" | "toolchain" | "build") {
            return Err(format!("invalid Lean preparation for {name}").into());
        }
        if !policy::valid_unit_action(has_text(&unit.project), has_text(&unit.command)) {
            return Err(format!("set exactly one of project and command for {name}").into());
        }
    }
    // Each selector reads the same snapshot even if the original manifest changes.
    let mut manifest = tempfile::NamedTempFile::new()?;
    if let Operation::Select(path) = operation {
        io::copy(&mut fs::File::open(path)?, &mut manifest)?;
    }
    let (map_text, hits) = select(&contract.rules, manifest.path())?;
    let current_hit = *hits.get("current").ok_or("missing current unit")?;
    if !policy::unit_sections_agree(
        contract.units.contains_key("current"),
        hits.len(),
        contract.units.len(),
        contract.units.keys().all(|name| hits.contains_key(name)),
    ) {
        return Err("registered sections and executable units differ".into());
    }
    let (report, delta, source_delta) = policy::current_work(
        current_hit,
        scope(current.report_paths, manifest.path())?,
        scope(current.delta_paths, manifest.path())?,
    );
    match operation {
        Operation::Describe(name) => return describe(&contract, name),
        Operation::JudgeRecipe => return write_judge_recipe(&current.judge_build_args),
        Operation::Select(_) => {}
    }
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
