use crate::{Result, selftest_governance_policy, selftest_namespace};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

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
    source_sha: String,
    sha256: String,
}

fn has_matching_installation(host: &Path, source: &str) -> Result<bool> {
    let path = host.join("Meta/tools-release.json");
    if !host.join("tools").is_dir() || !path.is_file() {
        return Ok(false);
    }
    let pin: HistoricalPin = serde_json::from_slice(&fs::read(path)?)?;
    if pin.source_sha != source {
        return Ok(false);
    }
    if !hexadecimal(&pin.sha256, 64) {
        return Err("invalid historical archive digest".into());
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
    crate::topology_projects::hash(bytes)
}

// StreamReader's BOM handling applies to File.ReadAllText in the original checker.
fn source_text(bytes: &[u8]) -> String {
    for (mark, little) in [
        (&[255, 254, 0, 0][..], true),
        (&[0, 0, 254, 255][..], false),
    ] {
        if let Some(rest) = bytes.strip_prefix(mark) {
            let mut chunks = rest.chunks_exact(4);
            let mut text: String = chunks
                .by_ref()
                .map(|chunk| {
                    let unit: [u8; 4] = chunk.try_into().unwrap();
                    let point = if little {
                        u32::from_le_bytes(unit)
                    } else {
                        u32::from_be_bytes(unit)
                    };
                    char::from_u32(point).unwrap_or(char::REPLACEMENT_CHARACTER)
                })
                .collect();
            if !chunks.remainder().is_empty() {
                text.push(char::REPLACEMENT_CHARACTER);
            }
            return text;
        }
    }
    for (mark, little) in [(&[255, 254][..], true), (&[254, 255][..], false)] {
        if let Some(rest) = bytes.strip_prefix(mark) {
            let mut chunks = rest.chunks_exact(2);
            let units = chunks.by_ref().map(|chunk| {
                let unit = [chunk[0], chunk[1]];
                if little {
                    u16::from_le_bytes(unit)
                } else {
                    u16::from_be_bytes(unit)
                }
            });
            let mut text: String = char::decode_utf16(units)
                .map(|ch| ch.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect();
            if !chunks.remainder().is_empty() {
                text.push(char::REPLACEMENT_CHARACTER);
            }
            return text;
        }
    }
    String::from_utf8_lossy(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes)).into_owned()
}

pub fn write_inventory(root: &Path, output: impl Write) -> Result<()> {
    let source = String::from_utf8(git(root, &["rev-parse", "HEAD^{commit}"])?)?
        .trim()
        .to_owned();
    let entries = git(root, &["ls-tree", "-rz", &source, "--", "tools"])?;
    let mut inventory = SourceInventory {
        source,
        projects: BTreeSet::new(),
        sources: BTreeMap::new(),
        policy: BTreeMap::new(),
    };
    let mut batch = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut requests = batch.stdin.take().ok_or("cannot open Git object input")?;
    let mut answers = BufReader::new(batch.stdout.take().ok_or("cannot open Git object output")?);
    for entry in entries
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let (identity, path) = std::str::from_utf8(entry)?
            .split_once('\t')
            .ok_or("invalid Git tree entry")?;
        if !(path.ends_with(".csproj") || path.ends_with(".cs") || POLICY_FILES.contains(&path)) {
            continue;
        }
        let (mode, oid) = identity
            .split_once(" blob ")
            .ok_or("expected a source blob")?;
        if !matches!(mode, "100644" | "100755") {
            return Err(format!("expected a regular source file: {path}").into());
        }
        if path.ends_with(".csproj") {
            inventory.projects.insert(path.to_owned());
        }
        if path.ends_with(".cs") || POLICY_FILES.contains(&path) {
            writeln!(requests, "{oid}")?;
            requests.flush()?;
            let mut header = String::new();
            answers.read_line(&mut header)?;
            let (identity, length) = header
                .trim_end()
                .rsplit_once(' ')
                .ok_or("invalid Git object header")?;
            if identity.strip_suffix(" blob") != Some(oid) {
                return Err(format!("unexpected source object for {path}").into());
            }
            let mut bytes = vec![0; length.parse()?];
            answers.read_exact(&mut bytes)?;
            let mut end = [0];
            answers.read_exact(&mut end)?;
            if end != [b'\n'] {
                return Err("unterminated Git object".into());
            }
            let hash = digest(&bytes);
            if POLICY_FILES.contains(&path) {
                inventory.policy.insert(path.to_owned(), hash);
            } else {
                let declarations = selftest_namespace::declarations(&source_text(&bytes));
                inventory.sources.insert(
                    path.to_owned(),
                    SourceNamespaces {
                        sha256: hash,
                        declarations,
                    },
                );
            }
        }
    }
    drop(requests);
    if !batch.wait()?.success() {
        return Err("reading selftest Git objects failed".into());
    }
    if inventory.policy.len() != POLICY_FILES.len() {
        return Err("selftest source revision lacks governance inputs".into());
    }
    serde_json::to_writer(output, &inventory)?;
    Ok(())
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

fn selected_inventory(
    host: &Path,
    materials: &Path,
) -> Result<(std::path::PathBuf, SourceInventory)> {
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
    Ok((directory, inventory))
}

fn tool_paths(host: &Path, args: &[&str]) -> Result<BTreeSet<String>> {
    git(host, args)?
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
        .map(|record| Ok(std::str::from_utf8(record)?.to_owned()))
        .collect()
}

pub(crate) fn tracked_tools(host: &Path) -> Result<BTreeSet<String>> {
    let mut tracked = tool_paths(host, &["ls-files", "--cached", "-z", "--", "tools"])?;
    tracked.extend(tool_paths(
        host,
        &[
            "diff",
            "--cached",
            "--no-renames",
            "--diff-filter=D",
            "--name-only",
            "-z",
            "--",
            "tools",
        ],
    )?);
    Ok(tracked)
}

pub(crate) fn untracked_tools(host: &Path) -> Result<BTreeSet<String>> {
    tool_paths(
        host,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            "tools",
        ],
    )
}

/// Map the registered test inputs to files while keeping the invoking checkout authoritative.
pub(crate) fn architecture_sources(
    host: &Path,
    install: &Path,
) -> Result<Option<tempfile::NamedTempFile>> {
    let materials = install.join("selftest-sources");
    let (directory, source) = if host.join(SELECTION).try_exists()? {
        let (directory, inventory) = selected_inventory(host, &materials)?;
        (directory, inventory.source)
    } else if host.join("Meta/tools-release.json").try_exists()? {
        let pin: HistoricalPin =
            serde_json::from_slice(&fs::read(host.join("Meta/tools-release.json"))?)?;
        if !hexadecimal(&pin.source_sha, 40) {
            return Err("invalid historical architecture source revision".into());
        }
        (materials.join(&pin.source_sha), pin.source_sha)
    } else {
        return Ok(None);
    };
    let catalog: BTreeMap<String, String> =
        serde_json::from_slice(&fs::read(directory.join("architecture.json"))?)?;
    let installed =
        host.join("tools/Makefile").is_file() && has_matching_installation(host, &source)?;
    // A staged deletion disappears from ls-files. Preserve that decision as well as live overrides.
    let tracked = tracked_tools(host)?;
    let untracked = untracked_tools(host)?;
    let mut sources = BTreeMap::new();
    for (logical, checksum) in catalog {
        if !logical.starts_with("tools/")
            || logical
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
            || !hexadecimal(&checksum, 64)
        {
            return Err("invalid architecture source entry".into());
        }
        use crate::policy::ArchitectureInput;
        let file = match crate::policy::architecture_input(
            tracked.contains(&logical),
            installed || untracked.contains(&logical),
        ) {
            ArchitectureInput::Candidate => continue,
            ArchitectureInput::CheckoutFile => host.join(&logical),
            ArchitectureInput::Issued => install.join("architecture-sources").join(checksum),
        };
        sources.insert(logical, file);
    }
    let file = tempfile::NamedTempFile::new()?;
    serde_json::to_writer(file.as_file(), &sources)?;
    Ok(Some(file))
}

pub fn inspect(
    host: &Path,
    materials: &Path,
    is_data: impl Fn(&str) -> bool,
) -> Result<Vec<String>> {
    let (directory, inventory) = selected_inventory(host, materials)?;
    let mut tracked = tracked_paths(host)?;
    let historical = has_matching_installation(host, &inventory.source)?;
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
