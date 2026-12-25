//! Offline ArchitectureTests source package. No installed command is executed.
mod policy;

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Read, Seek, Write},
    path::Path,
    process::{Command, ExitCode, Output},
};

const PACKS: [(&str, &str); 2] = [
    (
        "../admission-selftest/governance.pack",
        "342ec7e695cb0b3cfb99cc77e0a710c66ef855b39a56b04b8a77d34ddf705df4",
    ),
    (
        "projects.pack",
        "8f3fd385736e9e3041e4b5eea1ec40ab7422a505f59c0086193256d5f21a1af9",
    ),
];
const SOLUTION: &str = "tools/StrataLint.sln";
const DETERMINISM: &str = "tools/Architecture/BannedSymbols.Determinism.txt";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Files = BTreeMap<String, Vec<u8>>;

#[derive(Deserialize)]
struct Catalog {
    entries: usize,
    sha256: String,
}

#[derive(Deserialize)]
struct Source {
    sha256: String,
}

#[derive(Deserialize)]
struct Inventory {
    source: String,
    policy: BTreeMap<String, String>,
    projects: BTreeSet<String>,
    sources: BTreeMap<String, Source>,
}

fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

fn authenticate(name: &str, pin: &str, bytes: &[u8]) -> Result<()> {
    if !policy::authenticated(pin.as_bytes(), digest(bytes).as_bytes()) {
        return Err(format!("SHA-256 mismatch for {name}").into());
    }
    Ok(())
}

// Only the four pinned files are consumed. Never unpack the supplied archive.
fn inventories(input: impl Read, pins: &BTreeMap<String, String>) -> Result<Files> {
    let wanted: BTreeMap<_, _> = pins
        .iter()
        .map(|(rev, pin)| (format!("selftest-sources/{rev}/inventory.json"), (rev, pin)))
        .collect();
    let mut files = Files::new();
    let mut archive = tar::Archive::new(GzDecoder::new(input));
    for item in archive.entries()? {
        let mut entry = item?;
        let name = entry.path_bytes();
        let Some((rev, pin)) = wanted.get(std::str::from_utf8(&name)?) else {
            continue;
        };
        if !entry.header().entry_type().is_file() || files.contains_key(*rev) {
            return Err(format!("expected a single regular inventory for {rev}").into());
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        authenticate(rev, pin, &bytes)?;
        files.insert((*rev).clone(), bytes);
    }
    io::copy(&mut archive.into_inner(), &mut io::sink())?;
    if let Some(rev) = pins.keys().find(|key| !files.contains_key(*key)) {
        return Err(format!("missing inventory for {rev}").into());
    }
    Ok(files)
}

fn execute(command: &mut Command, bytes: &[u8]) -> io::Result<Output> {
    let mut input = tempfile::tempfile()?;
    input.write_all(bytes)?;
    input.rewind()?;
    command.stdin(input).output()
}

fn git(
    root: &Path,
    args: &[&str],
    bytes: &[u8],
    run: &mut impl FnMut(&mut Command, &[u8]) -> io::Result<Output>,
) -> Result<Vec<u8>> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .env_clear()
        .env("PATH", env::var_os("PATH").ok_or("missing PATH")?)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(args);
    let output = run(&mut command, bytes)?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(format!(
            "git {} ({}): {}",
            args[0],
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(output.stdout)
}

fn add_catalog(
    rev: &str,
    inventory: &Inventory,
    pin: &Catalog,
    snapshot: &[u8],
    files: &mut Files,
) -> Result<usize> {
    let mut paths = inventory.projects.clone();
    paths.extend(inventory.sources.keys().cloned());
    paths.extend([SOLUTION.to_owned(), DETERMINISM.to_owned()]);
    let mut rows = BTreeMap::new();
    for item in tar::Archive::new(snapshot).entries()? {
        let mut entry = item?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let name = std::str::from_utf8(&entry.path_bytes())?.to_owned();
        if !entry.header().entry_type().is_file() || !paths.remove(&name) {
            return Err(format!("unexpected architecture member {rev}:{name}").into());
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        let hash = digest(&bytes);
        if let Some(expected) = inventory
            .sources
            .get(&name)
            .map(|s| &s.sha256)
            .or_else(|| inventory.policy.get(&name))
            && !policy::authenticated(expected.as_bytes(), hash.as_bytes())
        {
            return Err(format!("inventory mismatch for {rev}:{name}").into());
        }
        let key = format!("architecture-sources/{hash}");
        match policy::payload(files.get(&key).map(Vec::as_slice), &bytes) {
            policy::Payload::Insert => {
                files.insert(key, bytes);
            }
            policy::Payload::Reuse => {}
            policy::Payload::Conflict => return Err(format!("conflicting payload {hash}").into()),
        }
        rows.insert(name, hash);
    }
    if let Some(missing) = paths.first() {
        return Err(format!("missing architecture member {rev}:{missing}").into());
    }
    // The issued maps use ASCII keys, spaces after both separators and no final LF.
    let mut map = Vec::new();
    map.push(b'{');
    for (i, (path, hash)) in rows.iter().enumerate() {
        if i > 0 {
            map.extend_from_slice(b", ");
        }
        serde_json::to_writer(&mut map, path)?;
        map.extend_from_slice(b": ");
        serde_json::to_writer(&mut map, hash)?;
    }
    map.push(b'}');
    if !policy::accept_catalog(
        pin.entries,
        rows.len(),
        pin.sha256.as_bytes(),
        digest(&map).as_bytes(),
    ) {
        return Err(format!("architecture catalog mismatch for {rev}").into());
    }
    files.insert(format!("selftest-sources/{rev}/architecture.json"), map);
    Ok(rows.len())
}

fn write_package(files: &Files, output: &Path) -> Result<()> {
    let mut tmp =
        tempfile::NamedTempFile::new_in(output.parent().ok_or("missing output directory")?)?;
    let mut archive = tar::Builder::new(GzEncoder::new(&mut tmp, Compression::default()));
    for (name, bytes) in files {
        let mut header = tar::Header::new_ustar();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        archive.append_data(&mut header, name, bytes.as_slice())?;
    }
    archive.into_inner()?.finish()?;
    tmp.persist(output)?;
    Ok(())
}

fn build(
    inventories: Files,
    catalogs: &BTreeMap<String, Catalog>,
    packs: &[Vec<u8>],
    output: &Path,
    mut run: impl FnMut(&mut Command, &[u8]) -> io::Result<Output>,
) -> Result<()> {
    if inventories.keys().ne(catalogs.keys()) {
        return Err("inventory and catalog revisions differ".into());
    }
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    git(
        root,
        &[
            "init",
            "--bare",
            "--quiet",
            "--template=",
            "--object-format=sha1",
        ],
        &[],
        &mut run,
    )?;
    for pack in packs {
        git(root, &["index-pack", "--stdin"], pack, &mut run)?;
    }
    let mut files = Files::new();
    let mut mappings = 0;
    for (rev, bytes) in inventories {
        let inventory: Inventory = serde_json::from_slice(&bytes)?;
        if inventory.source != rev {
            return Err(format!("wrong inventory revision for {rev}").into());
        }
        // Only the tools subtree is complete. The empty bare repository has no
        // checkout attributes and needs no unrelated blobs to populate an index.
        let snapshot = git(
            root,
            &[
                "archive",
                "--worktree-attributes",
                "--prefix=tools/",
                &format!("{rev}:tools"),
                "--",
                ":(glob)**/*.cs",
                ":(glob)**/*.csproj",
                "StrataLint.sln",
                "Architecture/BannedSymbols.Determinism.txt",
            ],
            &[],
            &mut run,
        )?;
        mappings += add_catalog(&rev, &inventory, &catalogs[&rev], &snapshot, &mut files)?;
        files.insert(format!("selftest-sources/{rev}/inventory.json"), bytes);
    }
    let payloads = files
        .keys()
        .filter(|path| path.starts_with("architecture-sources/"))
        .count();
    files.insert(
        "licenses/architecture-inputs/LICENSE".into(),
        include_bytes!("../../admission-selftest/LICENSE").to_vec(),
    );
    files.insert(
        "licenses/architecture-inputs/NOTICE".into(),
        include_bytes!("../NOTICE").to_vec(),
    );
    write_package(&files, output)?;
    println!(
        "{} catalogs, {mappings} mappings, {payloads} payloads",
        catalogs.len()
    );
    Ok(())
}

fn package(input: &Path, output: &Path) -> Result<()> {
    let pins: BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../admission-selftest/sources.json"))?;
    let catalogs: BTreeMap<String, Catalog> =
        serde_json::from_str(include_str!("../catalogs.json"))?;
    if pins.len() != 4 {
        return Err("expected four source pins".into());
    }
    if output.exists() {
        let dest = output.canonicalize()?;
        for path in [input, Path::new(PACKS[0].0), Path::new(PACKS[1].0)] {
            if path.canonicalize()? == dest {
                return Err("output would replace an input".into());
            }
        }
    }
    let inventories = inventories(fs::File::open(input)?, &pins)?;
    let mut packs = Vec::new();
    for (name, pin) in PACKS {
        let bytes = fs::read(name).map_err(|e| format!("{name}: {e}"))?;
        authenticate(name, pin, &bytes)?;
        packs.push(bytes);
    }
    build(inventories, &catalogs, &packs, output, execute)
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("usage: package-architecture-inputs SELFTEST.tar.gz OUTPUT.tar.gz");
        return ExitCode::from(2);
    };
    match package(input.as_ref(), output.as_ref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("package-architecture-inputs: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "../tests/package.rs"]
mod tests;
