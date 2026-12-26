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

#[cfg(target_os = "linux")]
type DirectoryAlias = std::fs::File;
#[cfg(not(target_os = "linux"))]
type DirectoryAlias = tempfile::TempDir;

/// Own the selected paths for the duration of the native plan. A short
/// installation alias, if needed, has exactly the same lifetime.
#[derive(Debug)]
pub struct RegisteredSources {
    paths: Vec<File>,
    _alias: Option<DirectoryAlias>,
}

impl std::ops::Deref for RegisteredSources {
    type Target = [File];

    fn deref(&self) -> &[File] {
        &self.paths
    }
}

// Linux can hold a short name without creating a temporary filesystem entry.
#[cfg(target_os = "linux")]
fn short_root(install: &Path) -> Result<(std::path::PathBuf, DirectoryAlias)> {
    use std::os::fd::AsRawFd;
    let handle = std::fs::File::from(rustix::fs::open(
        install,
        crate::native::directory_flags(),
        rustix::fs::Mode::empty(),
    )?);
    Ok((
        format!("/proc/self/fd/{}", handle.as_raw_fd()).into(),
        handle,
    ))
}

#[cfg(not(target_os = "linux"))]
fn short_root(install: &Path) -> Result<(std::path::PathBuf, DirectoryAlias)> {
    let dir = tempfile::tempdir()?;
    let link = dir.path().canonicalize()?.join("root");
    std::os::unix::fs::symlink(install, &link)?;
    Ok((link, dir))
}

#[test]
fn short_alias_preserves_live_reads_and_releases_the_root() {
    let temp = tempfile::tempdir().unwrap();
    let install = temp.path().canonicalize().unwrap();
    let (link, owner) = short_root(&install).unwrap();
    let body = link.join("body");
    fs::write(install.join("body"), b"first").unwrap();
    assert_eq!(architecture_checkout::read_input(&body).unwrap(), b"first");
    fs::write(install.join("body"), b"second").unwrap();
    assert_eq!(architecture_checkout::read_input(&body).unwrap(), b"second");
    drop(owner);
    // Other concurrent tests may already have reused a closed descriptor.
    #[cfg(not(target_os = "linux"))]
    assert!(!link.try_exists().unwrap());
    assert_eq!(fs::read(install.join("body")).unwrap(), b"second");
    for limit in [1024, 4096] {
        assert!(policy::fits_installation(limit - 87, limit));
        assert!(!policy::fits_installation(limit - 86, limit));
    }
}

fn installation(install: &Path) -> Result<(std::path::PathBuf, Option<DirectoryAlias>)> {
    use std::os::unix::fs::MetadataExt;
    if !install
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return Ok((install.to_owned(), None));
    }

    let actual = install.metadata()?;
    let reaches_root = |path: &Path| {
        path.metadata()
            .is_ok_and(|m| policy::same_parent(actual.dev(), actual.ino(), m.dev(), m.ino()))
    };

    // read_input cancels '..' before following links. The selector
    // follows links first. Use the lexical path only on agreement.
    let lexical = architecture_checkout::probe_root(install)?;
    if reaches_root(&lexical) {
        return Ok((lexical, None));
    }

    #[cfg(target_os = "macos")]
    let limit = libc::PATH_MAX as usize;
    #[cfg(not(target_os = "macos"))]
    let limit = 4096;
    let fits = |root: &Path| policy::fits_installation(root.as_os_str().len(), limit);
    match install.canonicalize() {
        Ok(path) if fits(&path) => return Ok((path, None)),
        Err(e) if e.raw_os_error() != Some(rustix::io::Errno::NAMETOOLONG.raw_os_error()) => {
            return Err(e.into());
        }
        _ => {}
    }

    // A short symlink can reach a root whose physical spelling leaves
    // no room for a body. Keep one private alias without copying any files.
    let (link, dir) = short_root(install)?;
    if !fits(&link) || !reaches_root(&link) {
        return Err("cannot retain a short path to the selected installation".into());
    }
    Ok((link, Some(dir)))
}

/// Resolve the invoking checkout's catalog before dispatch. The caller
/// authenticates the installation. Read bodies lazily in the selected
/// cases. An absent catalog leaves all discovery to Git.
pub fn registered_sources(host: &Path, install: &Path, git: &Path) -> Result<RegisteredSources> {
    if !host.is_absolute() || !install.is_absolute() || !git.is_absolute() {
        return Err("expected absolute checkout, installation and Git paths".into());
    }
    architecture_checkout::find_root(host)?;
    let (root, alias) = installation(install)?;
    Ok(RegisteredSources {
        paths: select(host, &root, git)?.unwrap_or_default(),
        _alias: alias,
    })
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
