use super::{
    LOCK, REPORT, Result, absent, digest, digest_bytes, hex, output, policy, read, require,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Component, Path},
    process::Command,
};

pub(super) const BUILD: &str = ".lake/build";
pub(super) const STATE: &str = ".lake/build/lean-inspector";
pub(super) const SUFFIXES: [&str; 5] = [
    "",
    ".sha256",
    ".input.attestation",
    ".provenance.json",
    ".materials.zip",
];
const PLAN_MEMBERS: [&str; 4] = ["changed", "roots", "documents", "targets"];

pub(super) struct Scope {
    pub size: usize,
    pub head: &'static str,
    pub members: &'static str,
    omitted: usize,
}

impl Scope {
    pub fn select(size: usize) -> Result<Self> {
        let omitted = policy::omission_count(size).ok_or("unknown benchmark scope")?;
        let (head, members) = match size {
            218 => (
                "854c1eac3911ec9a2e0a4dfd5da2082a1a50b90a",
                "dee7c04aa66268434d6f0eaf0038e180b85e3d0f112354d71e549b13b8c35132",
            ),
            219 => (
                "9ecf1146bd2c24d35006b7901810539f5bb0e84e",
                "3565d9c164ff06e58b7bc80725f8e2607c0ac111be54ea52fa30f13793a42dd3",
            ),
            373 => (
                "10e12f3e6aaba35d74ffe07bdd32586b50397dd2",
                "b98310c285d4a9b42ff02534bf534508daf574e97cf8e43cc2a7e2718b2bfbe1",
            ),
            _ => return Err("unregistered benchmark scope".into()),
        };
        Ok(Self {
            size,
            head,
            members,
            omitted,
        })
    }
}

#[derive(Deserialize)]
struct Comparison {
    comparison: String,
    candidate_selection: String,
    candidate_lock: String,
    candidate_sha: String,
    integration: String,
    controller_sha: String,
    historical_head: String,
    historical_base: String,
    paired_base: String,
    paired_head_tree: String,
    paired_filemap_sha256: String,
    #[serde(deserialize_with = "super::json::unique_map")]
    manifest_sha256: BTreeMap<String, String>,
    #[serde(deserialize_with = "super::json::unique_map")]
    candidate_files_sha256: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Plan {
    base: String,
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    Ok(
        String::from_utf8(output(Command::new("git").current_dir(root).args(args))?)?
            .trim_end()
            .into(),
    )
}

pub(super) fn independent(root: &Path) -> Result<()> {
    // The released workspace activates its own tools and keeps the Lake configuration
    // across trials. The historical benchmark and its aggregate lock must stay fenced.
    let tools = root.join("tools");
    let workspace_tools = absent(&tools)? || fs::symlink_metadata(&tools)?.is_dir();
    require(
        workspace_tools
            && absent(&root.join(LOCK))?
            && absent(&tools.join("benchmarks/scoped_report.py"))?,
        "request workspace contains the aggregate tools or lock",
    )
}

#[derive(PartialEq)]
pub(super) struct Pair {
    pub base: String,
    pub tree: String,
    pub lock_sha256: Option<String>,
}

pub(super) fn reviewed_pin(root: &Path) -> Result<Value> {
    let pin: Value = read(&root.join(LOCK))?;
    let archive = pin["sha256"]
        .as_str()
        .ok_or("missing reviewed archive digest")?;
    let source = pin["source_sha"]
        .as_str()
        .ok_or("missing reviewed source")?;
    let marker = fs::read_to_string(root.join("tools/.release-sha256"))?;
    require(
        hex(archive, 64) && hex(source, 40) && archive == marker.trim(),
        "installed tools differ from reviewed pin",
    )?;
    Ok(pin)
}

pub(super) fn comparison(root: &Path, area: &Path, scope: &Scope, reviewed: bool) -> Result<Pair> {
    let mut bound: Comparison = read(&area.join("comparison.json"))?;
    let plan: Plan = read(&area.join("plan.json"))?;
    let selection_matches = if reviewed {
        reviewed_pin(root)?;
        bound.candidate_selection == "reviewed"
            && bound.candidate_lock == "pinned"
            && bound.candidate_files_sha256.get(LOCK) == Some(&digest(&root.join(LOCK))?)
    } else {
        independent(root)?;
        policy::comparison_mode(
            bound.candidate_selection == "ordinary",
            bound.candidate_lock == "pinned",
            bound.candidate_lock == "retired",
            bound.candidate_files_sha256.contains_key(LOCK),
        )
    };
    require(
        bound.comparison == "historical-content-with-candidate-tools"
            && selection_matches
            && bound.candidate_sha == env::var("CANDIDATE_SHA")?
            && bound.integration == env::var("GITHUB_SHA")?
            && bound.integration == bound.controller_sha
            && bound.historical_head == scope.head
            && bound.paired_base == plan.base
            && [
                &bound.candidate_sha,
                &bound.integration,
                &bound.historical_base,
                &bound.paired_base,
                &bound.paired_head_tree,
            ]
            .into_iter()
            .all(|sha| hex(sha, 40))
            && bound
                .candidate_files_sha256
                .values()
                .all(|sha| hex(sha, 64)),
        "benchmark comparison identity differs",
    )?;
    require(
        git(root, &["rev-parse", "HEAD"])? == scope.head
            && git(root, &["rev-parse", "HEAD^1"])? == bound.historical_base
            && git(root, &["rev-parse", &format!("{}^1", bound.paired_base)])?
                == bound.historical_base
            && git(root, &["cat-file", "-t", &bound.paired_head_tree])? == "tree",
        "benchmark comparison Git objects differ",
    )?;
    require(
        digest(&root.join("Meta/FILEMAP.toml"))? == bound.paired_filemap_sha256,
        "paired FILEMAP changed",
    )?;
    for (path, hash) in &bound.candidate_files_sha256 {
        if matches!(path.as_str(), LOCK | "Meta/FILEMAP.toml") {
            continue;
        }
        require(
            safe_relative(Path::new(path)) && digest(&root.join(path))? == *hash,
            format!("candidate producer input changed: {path}"),
        )?;
    }
    require(
        bound.manifest_sha256.len() == PLAN_MEMBERS.len(),
        "unexpected comparison manifest",
    )?;
    for name in PLAN_MEMBERS {
        require(
            bound.manifest_sha256.get(name) == Some(&digest(&area.join(name))?),
            format!("comparison input changed: {name}"),
        )?;
    }
    Ok(Pair {
        base: bound.paired_base,
        tree: bound.paired_head_tree,
        lock_sha256: bound.candidate_files_sha256.remove(LOCK),
    })
}

#[derive(Deserialize)]
pub(super) struct Reference {
    pub names: Vec<String>,
    pub omitted: Vec<String>,
    #[serde(deserialize_with = "super::json::unique_map")]
    outputs: BTreeMap<String, String>,
    pub semantic_origins_sha256: String,
    pub source_inputs_sha256: String,
    pub production_origin: Value,
}

pub(super) fn load_reference(area: &Path, scope: &Scope) -> Result<Reference> {
    let reference: Reference = read(&area.join("reference.json"))?;
    require(
        reference.names.len() == scope.size
            && reference.names.iter().all(|name| module_name(name))
            && digest_bytes((reference.names.join("\n") + "\n").as_bytes()) == scope.members,
        "reference membership differs from the historical scope",
    )?;
    require(
        reference.names.windows(2).all(|pair| pair[0] < pair[1]),
        "unsorted reference membership",
    )?;
    let omitted = positions(&reference.names, &reference.omitted)?;
    require(
        omitted.len() == scope.omitted,
        "invalid reference omissions",
    )?;
    require(
        reference.outputs.len() == SUFFIXES.len()
            && SUFFIXES.iter().all(|suffix| {
                reference
                    .outputs
                    .get(*suffix)
                    .is_some_and(|hash| hex(hash, 64))
            })
            && hex(&reference.semantic_origins_sha256, 64)
            && hex(&reference.source_inputs_sha256, 64)
            && reference
                .production_origin
                .as_object()
                .is_some_and(|v| !v.is_empty()),
        "invalid reference identity",
    )?;
    Ok(reference)
}

pub(super) fn positions(names: &[String], selected: &[String]) -> Result<Vec<usize>> {
    let positions = selected
        .iter()
        .map(|module| {
            names
                .binary_search(module)
                .map_err(|_| format!("unexpected report module: {module}").into())
        })
        .collect::<Result<Vec<_>>>()?;
    require(
        policy::strictly_increasing(&positions),
        "unsorted or duplicate module list",
    )?;
    Ok(positions)
}

fn module_name(name: &str) -> bool {
    name.split('.').all(|part| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

pub(super) fn report_hashes(dir: &Path, reference: &Reference) -> Result<BTreeMap<String, String>> {
    let mut hashes = BTreeMap::new();
    let mut matches = Vec::new();
    for suffix in SUFFIXES {
        let sha = digest(&dir.join(format!("{REPORT}{suffix}")))?;
        matches.push(reference.outputs.get(suffix) == Some(&sha));
        hashes.insert(suffix.into(), sha);
    }
    require(
        policy::all_report_members(&matches),
        "report, checksum, materials, attestation or provenance differs from reference",
    )?;
    Ok(hashes)
}

#[derive(Deserialize)]
struct Compiler(#[serde(deserialize_with = "super::json::unique_map")] BTreeMap<String, String>);

pub(super) fn compiler_hash(root: &Path, area: &Path) -> Result<String> {
    let bytes = fs::read(area.join("compiled.json"))?;
    let Compiler(files) = super::json::object(&bytes)?;
    require(!files.is_empty(), "empty compiler manifest")?;
    for (name, hash) in files {
        let path = Path::new(&name);
        require(
            safe_relative(path)
                && path.starts_with(BUILD)
                && [".olean", ".olean.private", ".olean.server"]
                    .iter()
                    .any(|suffix| name.ends_with(suffix))
                && hex(&hash, 64),
            format!("invalid compiler path or digest: {name}"),
        )?;
        require(
            digest(&root.join(path))? == hash,
            format!("prepared compiler input changed: {name}"),
        )?;
    }
    Ok(digest_bytes(&bytes))
}

fn safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}
