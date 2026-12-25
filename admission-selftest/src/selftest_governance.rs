pub mod package;

use crate::{Result, selftest_governance_policy, selftest_namespace};
use selftest_governance_policy::decode as source_text;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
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

fn has_matching_installation(host: &Path, source: &str) -> Result<bool> {
    let path = host.join("Meta/tools-release.json");
    if !host.join("tools").is_dir() || !path.is_file() {
        return Ok(false);
    }
    let pin: HistoricalPin = serde_json::from_slice(&fs::read(path)?)?;
    if !hexadecimal(&pin.sha256, 64) {
        return Err("invalid historical archive digest".into());
    }
    if !crate::policy::selftest_bytes_equal(pin.source()?.as_bytes(), source.as_bytes()) {
        return Ok(false);
    }
    let cache = host
        .join("build/tools-releases")
        .join(format!("{}.tar.gz", pin.sha256));
    let mut file = fs::File::open(cache)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    if hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        != pin.sha256
    {
        return Err("historical tools archive digest mismatch".into());
    }
    Ok(true)
}

#[test]
fn development_pin_requires_a_full_tag_and_authenticates_matching_archive() {
    let host = tempfile::tempdir().unwrap();
    let root = host.path();
    fs::create_dir(root.join("tools")).unwrap();
    fs::create_dir(root.join("Meta")).unwrap();
    fs::create_dir_all(root.join("build/tools-releases")).unwrap();
    let source = "865a9dbfa61b368ce78cde0dca1eda9e8f088400";
    let version = format!("v0.1.1-dev.g{source}");
    let hash = digest(b"archive");
    let pin = root.join("Meta/tools-release.json");
    let write = |value: serde_json::Value| fs::write(&pin, value.to_string()).unwrap();
    let row = serde_json::json!({"version": version, "sha256":hash});
    write(row.clone());
    assert!(!has_matching_installation(root, &"1".repeat(40)).unwrap());
    let archive = root.join(format!("build/tools-releases/{hash}.tar.gz"));
    fs::write(&archive, b"wrong").unwrap();
    assert!(has_matching_installation(root, source).is_err());
    fs::write(&archive, b"archive").unwrap();
    assert!(has_matching_installation(root, source).unwrap());
    for invalid in [
        "v0.1.1-dev.g865a9dbfa61b",
        "v0.1.1-pr.299.487.gd4e6415ca18a",
        "v0.1.1",
        &format!("bad-dev.g{source}"),
    ] {
        write(serde_json::json!({"version": invalid, "sha256":hash}));
        assert!(has_matching_installation(root, source).is_err());
    }
    for value in [serde_json::json!(source), serde_json::json!(null)] {
        write(serde_json::json!({"version":version, "source_sha":value, "sha256":hash}));
        assert!(has_matching_installation(root, source).is_err());
    }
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
    let mut tracked = tracked_paths(host)?;
    let historical = has_matching_installation(host, &selected.source)?;
    let policy_bytes = |name: &str| -> Result<Vec<u8>> {
        if !POLICY_FILES.contains(&name) {
            return Err(format!("unregistered selftest policy input: {name}").into());
        }
        if historical || tracked.contains(name) {
            return Ok(fs::read(host.join(name))?);
        }
        let bytes = fs::read(directory.join(name))?;
        if inventory.policy.get(name) != Some(&digest(&bytes)) {
            return Err(format!("selftest policy input differs from release: {name}").into());
        }
        Ok(bytes)
    };
    let mut findings = selftest_governance_policy::inspect_policy(host, policy_bytes)?;
    if historical {
        tracked.extend(inventory.projects.iter().cloned());
        tracked.extend(inventory.sources.keys().cloned());
    }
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
