//! Select the installed source catalog while keeping the invoking checkout authoritative.
use crate::{
    Result,
    policy::{self, ArchitectureInput, Catalog},
};
use architecture_checkout::{File, ToolListing, open_regular};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
use std::fs;
use std::io::Read;
use std::path::Path;

const SELECTION: &str = "Meta/admission-selftest/source.json";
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
    let pin: HistoricalPin = serde_json::from_slice(&read(&path)?)?;
    if !hexadecimal(&pin.sha256, 64) {
        return Err("invalid historical archive digest".into());
    }
    if !crate::policy::same_bytes(pin.source()?.as_bytes(), source.as_bytes()) {
        return Ok(false);
    }
    let cache = host
        .join("build/tools-releases")
        .join(format!("{}.tar.gz", pin.sha256));
    let mut file = open_regular(&cache)?;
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
    write(serde_json::json!({"version": version, "sha256": hash}));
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

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct SourceNamespaces {
    sha256: String,
    declarations: Vec<String>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct SourceInventory {
    source: String,
    policy: BTreeMap<String, String>,
    projects: BTreeSet<String>,
    sources: BTreeMap<String, SourceNamespaces>,
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_regular(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn hexadecimal(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn selected_inventory(
    host: &Path,
    materials: &Path,
) -> Result<(std::path::PathBuf, SourceInventory)> {
    let selected: Selection = serde_json::from_slice(&read(&host.join(SELECTION))?)?;
    if !hexadecimal(&selected.source, 40) {
        return Err("invalid selftest source revision".into());
    }
    let directory = materials.join(&selected.source);
    let raw = read(&directory.join("inventory.json"))?;
    if digest(&raw) != selected.inventory_sha256 {
        return Err("installed selftest inventory differs from the host pin".into());
    }
    let inventory: SourceInventory = serde_json::from_slice(&raw)?;
    if inventory.source != selected.source || inventory.policy.len() != POLICY_FILES.len() {
        return Err("selftest source inventory disagrees with its selection".into());
    }
    Ok((directory, inventory))
}

/// Resolve the invoking checkout's catalog before dispatch. The caller
/// authenticates the installation. Resolve parent components in its root
/// before joining catalog and payload names. Read the paths lazily in
/// the selected cases. An absent catalog leaves all discovery to Git.
pub fn registered_sources(host: &Path, install: &Path, git: &Path) -> Result<Vec<File>> {
    if !host.is_absolute() || !install.is_absolute() || !git.is_absolute() {
        return Err("expected absolute checkout, installation and Git paths".into());
    }
    architecture_checkout::find_root(host)?;
    // open_regular resolves '..' in the kernel. The native consumers
    // implement Path.GetFullPath before opening any registered file.
    // Resolve the installation once when those operations can disagree.
    let resolved;
    let install = if install
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        use std::os::unix::fs::MetadataExt;
        let actual = install.metadata()?;
        let lexical = architecture_checkout::probe_root(install)?;
        // A symlink can be the only spelling short enough to open the
        // body. Keep it if lexical normalization reached the same root.
        resolved = if lexical
            .metadata()
            .is_ok_and(|m| policy::same_parent(actual.dev(), actual.ino(), m.dev(), m.ino()))
        {
            lexical
        } else {
            install.canonicalize()?
        };
        &resolved
    } else {
        install
    };
    Ok(select(host, install, git)?.unwrap_or_default())
}

fn select(host: &Path, install: &Path, git: &Path) -> Result<Option<Vec<File>>> {
    let materials = install.join("selftest-sources");
    let selected = host.join(SELECTION).try_exists()?;
    let pin = host.join("Meta/tools-release.json");
    let (directory, source) = match policy::catalog(selected, !selected && pin.try_exists()?) {
        Catalog::Selected => {
            let (directory, inventory) = selected_inventory(host, &materials)?;
            (directory, inventory.source)
        }
        Catalog::Historical => {
            let pin: HistoricalPin = serde_json::from_slice(&read(&pin)?)?;
            let source = pin.source()?;
            (materials.join(source), source.to_owned())
        }
        Catalog::Absent => return Ok(None),
    };
    let catalog: BTreeMap<String, String> =
        serde_json::from_slice(&read(&directory.join("architecture.json"))?)?;
    let installed =
        host.join("tools/Makefile").is_file() && has_matching_installation(host, &source)?;
    let cached = ToolListing::Cached.paths(git, host)?;
    let deleted = ToolListing::Removed.paths(git, host)?;
    let untracked = ToolListing::Untracked.paths(git, host)?;
    let mut sources = Vec::with_capacity(catalog.len());
    for (logical, checksum) in catalog {
        if !logical.starts_with("tools/")
            || logical
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
            || !hexadecimal(&checksum, 64)
        {
            return Err("invalid architecture source entry".into());
        }
        let full_path = match policy::registered_input(
            cached.contains(&logical),
            deleted.contains(&logical),
            installed,
            untracked.contains(&logical),
        ) {
            ArchitectureInput::Candidate => continue,
            ArchitectureInput::CheckoutFile => host.join(&logical),
            ArchitectureInput::Issued => install.join("architecture-sources").join(checksum),
        };
        sources.push(File {
            relative_path: logical,
            full_path,
        });
    }
    Ok(Some(sources))
}

/// Only the assembly consumer requires a temporary map. Preserve the
/// distinction between no selector and an explicit empty selection.
pub(crate) fn architecture_sources(
    host: &Path,
    install: &Path,
) -> Result<Option<tempfile::NamedTempFile>> {
    let Some(files) = select(host, install, Path::new("git"))? else {
        return Ok(None);
    };
    let sources: BTreeMap<_, _> = files
        .into_iter()
        .map(|f| (f.relative_path, f.full_path))
        .collect();
    let file = tempfile::NamedTempFile::new()?;
    serde_json::to_writer(file.as_file(), &sources)?;
    Ok(Some(file))
}
