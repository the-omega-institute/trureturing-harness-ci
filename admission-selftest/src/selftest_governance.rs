pub mod package;

use crate::{Result, selftest_governance_policy, selftest_namespace};
use selftest_governance_policy::decode as source_text;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

const SELECTION: &str = "Meta/admission-selftest/source.json";
const PROJECT_REGISTRY: &str = "Meta/engineering-projects.json";

const POLICY_FILES: [&str; 10] = [
    "tools/TOWER.yaml",
    "tools/StrataLint.Cli/StrataLint.Cli.csproj",
    "tools/StrataLint.Engine/StrataLint.Engine.csproj",
    "tools/StrataLint.Scribe/StrataLint.Scribe.csproj",
    "tools/StrataLint.Cli/packages.lock.json",
    "tools/StrataLint.Engine/packages.lock.json",
    "tools/StrataLint.Scribe/packages.lock.json",
    "tools/Architecture/BannedSymbols.txt",
    "tools/Architecture/BannedSymbols.Determinism.txt",
    "tools/Architecture/BannedSymbols.Guid.txt",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    source: String,
    inventory_sha256: String,
}

#[derive(Deserialize)]
struct HistoricalPin {
    version: String,
    #[serde(default, deserialize_with = "present_source")]
    source_sha: Option<String>,
    sha256: String,
}

fn present_source<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

impl HistoricalPin {
    fn source(&self) -> Result<&str> {
        // Preview tags carry only a prefix. Development tags carry the full commit.
        let Some((version, source)) = self.version.split_once("-dev.g") else {
            return self
                .source_sha
                .as_deref()
                .filter(|s| hexadecimal(s, 40))
                .ok_or_else(|| "missing or invalid historical tools source".into());
        };
        if self.source_sha.is_some()
            || !hexadecimal(source, 40)
            || !regex::Regex::new(r"\Av[0-9]+\.[0-9]+\.[0-9]+\z")?.is_match(version)
        {
            return Err("invalid development tools tag".into());
        }
        Ok(source)
    }
}

fn reject_retired_installation(host: &Path, selected: &str) -> Result<()> {
    let path = host.join("Meta/tools-release.json");
    let pin = if host.join("tools").is_dir() && path.is_file() {
        let pin: HistoricalPin = serde_json::from_slice(&fs::read(path)?)?;
        if !hexadecimal(&pin.sha256, 64) {
            return Err("invalid historical archive digest".into());
        }
        Some(pin)
    } else {
        None
    };
    let source = pin.as_ref().map(HistoricalPin::source).transpose()?;
    if crate::policy::selftest_pin_conflict(selected.as_bytes(), source.map(str::as_bytes)) {
        return Err("matching historical tools installation is no longer supported".into());
    }
    Ok(())
}

#[test]
fn development_tag_must_supply_the_only_source() {
    use serde_json::json;

    let source = "865a9dbfa61b368ce78cde0dca1eda9e8f088400";
    let version = format!("v0.1.1-dev.g{source}");
    let mut pin = json!({"version":version, "sha256":"a".repeat(64)});
    let parse = |value| serde_json::from_value::<HistoricalPin>(value);
    assert_eq!(parse(pin.clone()).unwrap().source().unwrap(), source);
    for invalid in ["v0.1.1-dev.g865a9dbfa61b", &format!("bad-dev.g{source}")] {
        pin["version"] = json!(invalid);
        assert!(parse(pin.clone()).unwrap().source().is_err());
    }
    pin["version"] = json!(version);
    pin["source_sha"] = json!(source);
    assert!(parse(pin.clone()).unwrap().source().is_err());
    pin["source_sha"] = json!(null);
    assert!(parse(pin).is_err());
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SourceNamespaces {
    sha256: String,
    declarations: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SourceInventory {
    source: String,
    policy: BTreeMap<String, String>,
    projects: BTreeSet<String>,
    sources: BTreeMap<String, SourceNamespaces>,
}

fn git(root: &Path, arguments: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(arguments)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(output.stdout)
}

fn hexadecimal(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn digest(bytes: &[u8]) -> String {
    crate::hash(bytes)
}

fn tracked_paths(host: &Path) -> Result<BTreeSet<String>> {
    let output = git(host, &["ls-files", "--stage", "-z"])?;
    let mut paths = BTreeSet::new();
    for entry in output
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let (identity, path) = std::str::from_utf8(entry)?
            .split_once('\t')
            .ok_or("invalid Git index entry")?;
        if !identity.ends_with(" 0") || !paths.insert(path.to_string()) {
            return Err(format!("unmerged Git index path: {path}").into());
        }
    }
    Ok(paths)
}

pub fn inspect(
    host: &Path,
    materials: &Path,
    is_data: impl Fn(&str) -> bool,
) -> Result<Vec<String>> {
    let selected: Selection = serde_json::from_slice(&fs::read(host.join(SELECTION))?)?;
    if !hexadecimal(&selected.source, 40) {
        return Err("invalid selftest source revision".into());
    }
    let directory = materials.join(&selected.source);
    let raw = fs::read(directory.join("inventory.json"))?;
    if digest(&raw) != selected.inventory_sha256 {
        return Err("installed selftest inventory differs from the host pin".into());
    }
    let inventory: SourceInventory = serde_json::from_slice(&raw)?;
    if inventory.source != selected.source || inventory.policy.len() != POLICY_FILES.len() {
        return Err("selftest source inventory disagrees with its selection".into());
    }
    let tracked = tracked_paths(host)?;
    reject_retired_installation(host, &selected.source)?;
    let policy_bytes = |name: &str| -> Result<Vec<u8>> {
        if !POLICY_FILES.contains(&name) {
            return Err(format!("unregistered selftest policy input: {name}").into());
        }
        if tracked.contains(name) {
            return Ok(fs::read(host.join(name))?);
        }
        let bytes = fs::read(directory.join(name))?;
        if inventory.policy.get(name) != Some(&digest(&bytes)) {
            return Err(format!("selftest policy input differs from release: {name}").into());
        }
        Ok(bytes)
    };
    let mut findings = selftest_governance_policy::inspect_policy(host, policy_bytes)?;
    let mut projects: BTreeSet<String> = inventory
        .projects
        .into_iter()
        .filter(|name| !is_data(name))
        .collect();
    let mut sources: BTreeMap<String, Vec<String>> = inventory
        .sources
        .into_iter()
        .filter(|(name, _)| !is_data(name))
        .map(|(name, row)| (name, row.declarations))
        .collect();

    for path in tracked {
        if !path.ends_with(".cs") && !path.ends_with(".csproj") {
            continue;
        }
        if is_data(&path) {
            continue;
        }
        let file = host.join(&path);
        if path.ends_with(".csproj") {
            if file.is_file() {
                projects.insert(path);
            } else {
                projects.remove(&path);
            }
        } else if file.is_file() {
            sources.insert(
                path,
                selftest_namespace::declarations(&source_text(&fs::read(file)?)),
            );
        } else {
            sources.remove(&path);
        }
    }
    let registry = source_text(&fs::read(host.join(PROJECT_REGISTRY))?);
    match selftest_namespace::inspect(&registry, &projects, &sources) {
        Ok(messages) => findings.extend(messages),
        Err(e) => findings.push(format!("namespace registration: {e}")),
    }
    findings.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    Ok(findings)
}
