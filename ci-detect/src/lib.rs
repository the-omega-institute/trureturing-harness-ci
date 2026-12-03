pub mod policy;

use serde::Deserialize;
use serde::de::{self, MapAccess, Visitor};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::{
    error::Error,
    fmt, fs, io,
    path::Path,
    process::{Command, Stdio},
};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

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
    dotnet: bool,
    lean: String,
    project: String,
    command: String,
    #[serde(rename = "cache-dependency-path")]
    cache_dependency_path: String,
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

pub struct ValidatedRegistry {
    pub units: BTreeMap<String, Box<RawValue>>,
    pub judge_build_args: Vec<String>,
    pub revision: String,
    pub map_text: String,
    pub hits: BTreeMap<String, bool>,
    rules: Vec<String>,
    pub current_work: (bool, bool, bool),
}

impl ValidatedRegistry {
    fn unit(&self, name: &str) -> Result<Unit> {
        let raw = self
            .units
            .get(name)
            .ok_or_else(|| format!("unknown unit: {name}"))?;
        object(raw.get())
    }

    pub fn local_toolchains(&self, name: &str) -> Result<(bool, bool)> {
        let unit = self.unit(name)?;
        Ok((unit.lean != "none", unit.dotnet))
    }

    pub fn restore_projects(&self, name: &str) -> Result<Vec<String>> {
        let unit = self.unit(name)?;
        if !unit.dotnet {
            return Ok(Vec::new());
        }
        if !unit.project.is_empty() {
            let project = Path::new(&unit.project)
                .components()
                .filter(|c| *c != std::path::Component::CurDir)
                .collect::<std::path::PathBuf>();
            let mut projects = vec![
                if project.as_os_str().is_empty() {
                    ".".into()
                } else {
                    project.to_str().ok_or("invalid project path")?.into()
                },
                String::from("tools/StrataLint.TestEvidence/StrataLint.TestEvidence.csproj"),
            ];
            projects.sort_by(|a, b| {
                Path::new(a)
                    .components()
                    .map(|c| c.as_os_str())
                    .cmp(Path::new(b).components().map(|c| c.as_os_str()))
            });
            projects.dedup();
            return Ok(projects);
        }
        let patterns: Vec<_> = unit
            .cache_dependency_path
            .split([
                '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
                '\u{2029}',
            ])
            .map(|s| {
                s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
            })
            .filter(|s| !s.is_empty())
            .collect();
        let mut command = Command::new("chrono-ci")
            .args(["sibling-files", ".csproj"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let sent = serde_json::to_writer(
            command.stdin.take().ok_or("missing pattern input")?,
            &patterns,
        );
        let result = command.wait_with_output()?;
        sent?;
        if !result.status.success() {
            return Err("could not select projects for dependency restoration".into());
        }
        let projects: Vec<String> = serde_json::from_slice(&result.stdout)?;
        if projects.is_empty() {
            return Err("no projects selected for dependency restoration".into());
        }
        Ok(projects)
    }

    pub fn unit_command(&self, name: &str) -> Result<Vec<String>> {
        let unit = self.unit(name)?;
        if unit.project.is_empty() {
            Ok(vec![
                "bash".into(),
                "-e".into(),
                "-o".into(),
                "pipefail".into(),
                "-c".into(),
                unit.command,
            ])
        } else {
            Ok(vec![
                "make".into(),
                "-C".into(),
                "tools".into(),
                "test".into(),
                format!("TEST_PROJECT={}", unit.project),
            ])
        }
    }
}

pub fn read_registry(changed: Option<&Path>) -> Result<ValidatedRegistry> {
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
    if let Some(path) = changed {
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
    Ok(ValidatedRegistry {
        units: contract.units,
        rules: contract.rules,
        judge_build_args: current.judge_build_args,
        revision,
        map_text,
        hits,
        current_work: (report, delta, source_delta),
    })
}

/// Classify the effective host change via the same registration used by the detect job.
/// The host compares the workflow and its dependencies on the two actual revisions.
pub fn omega_activation(paths: &[u8], unchanged_workflow: bool) -> Result<policy::OmegaActivation> {
    use io::Write;
    let mut effective = tempfile::NamedTempFile::new()?;
    let mut other = tempfile::NamedTempFile::new()?;
    for record in paths.split_inclusive(|&byte| byte == 0) {
        if unchanged_workflow && record == b".github/workflows/ci-current.yml\0" {
            continue;
        }
        effective.write_all(record)?;
        let module = record == b"Trureturing.lean\0"
            || ((record.starts_with(b"D5/") || record.starts_with(b"Reg/"))
                && record.ends_with(b".lean\0"));
        if !module {
            other.write_all(record)?;
        }
    }
    let registry = read_registry(Some(effective.path()))?;
    let name = "omega-consumer";
    let full_hit = *registry
        .hits
        .get(name)
        .ok_or("missing omega-consumer unit")?;
    let (_, other_hits) = select(&registry.rules, other.path())?;
    let other_hit = *other_hits.get(name).ok_or("missing omega-consumer unit")?;
    Ok(policy::omega_activation(full_hit, other_hit))
}
