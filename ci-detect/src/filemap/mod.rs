mod actions_shards;
mod actors;
mod admission;
mod admission_materials;
mod admission_readers;
mod archive_paths;
mod cache_ensure;
mod compile_proof;
mod compiled_judge;
mod compiler_startup;
mod conform;
mod dependencies;
mod deposit;
mod entry;
mod facts;
mod gate_authority;
mod headroom;
mod inspector_interface;
mod inspector_manifests;
mod inspector_planning;
mod lean_build;
mod lean_report;
mod links;
mod materials;
mod omega_release;
mod paths;
pub mod release;
mod report_workspace;
mod scope;
mod scribe_project;
mod scribe_sources;
mod snapshot_decoder;
mod source;
mod truth_sources;
mod workspace_package;

pub use links::check_snapshot;
pub use materials::CheckMaterials;
use std::collections::{BTreeSet, HashSet};
use toml::{Table, Value};

const ROOT: &str = "Meta/FILEMAP.toml";
const RUN_IN_DIRECTORY: [&str; 4] = [
    "/bin/sh",
    "-c",
    r#"CDPATH= cd "$1" && shift && exec "$@""#,
    "filemap",
];
type Result<T> = std::result::Result<T, String>;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProducerEntry {
    pub pattern: String,
    pub produced_by: String,
    pub runtime_disposition: String,
}

enum RegistryError {
    Infrastructure(String),
    Finding {
        code: &'static str,
        path: String,
        message: String,
    },
}

impl RegistryError {
    fn message(self) -> String {
        match self {
            Self::Infrastructure(message) | Self::Finding { message, .. } => message,
        }
    }

    fn admission(code: &'static str, path: &str, location: &str, message: &str) -> Self {
        Self::Finding {
            code,
            path: path.into(),
            message: invalid(location, format!("{code}: {message}")),
        }
    }
}

impl From<String> for RegistryError {
    fn from(message: String) -> Self {
        Self::Infrastructure(message)
    }
}

struct Registry {
    entries: Vec<entry::Entry>,
    residence_violations: usize,
    evidence: Vec<EvidenceKind>,
    documents: Vec<String>,
}

fn ordinal(left: &str, right: &str) -> std::cmp::Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

fn invalid(location: &str, detail: impl std::fmt::Display) -> String {
    format!("Invalid FILEMAP at {location}: {detail}.")
}

fn keys(table: &Table, required: &[&str], location: &str) -> Result<()> {
    let expected: BTreeSet<_> = required.iter().copied().collect();
    let actual: BTreeSet<_> = table.keys().map(String::as_str).collect();
    if actual != expected {
        let mut unknown: Vec<_> = actual.difference(&expected).copied().collect();
        unknown.sort_unstable_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
        let missing: Vec<_> = expected.difference(&actual).copied().collect();
        return Err(invalid(
            location,
            format!(
                "unknown keys [{}] or missing keys [{}]",
                unknown.join(", "),
                missing.join(", ")
            ),
        ));
    }
    Ok(())
}

fn string<'a>(table: &'a Table, key: &str, location: &str) -> Result<&'a str> {
    table
        .get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty() && v.trim() == *v)
        .ok_or_else(|| {
            invalid(
                location,
                format!("{key} must be a non-empty canonical string"),
            )
        })
}

fn canonical_name(value: &str, location: &str) -> Result<()> {
    if crate::policy::filemap_actor_name(value.as_bytes()) {
        Ok(())
    } else {
        Err(invalid(
            location,
            "value is not a canonical program/check name",
        ))
    }
}

fn residence(root: &Table) -> Result<usize> {
    let at = "Meta/FILEMAP.toml:residence_policy";
    let table = root["residence_policy"]
        .as_table()
        .ok_or_else(|| invalid(ROOT, "residence_policy must be a table"))?;
    keys(
        table,
        &["case_id", "desired", "known_violation_count", "status"],
        at,
    )?;
    let count = table["known_violation_count"]
        .as_integer()
        .filter(|n| (0..=i64::from(i32::MAX)).contains(n))
        .ok_or_else(|| {
            invalid(
                at,
                "known_violation_count must be a non-negative 32-bit integer",
            )
        })?;
    canonical_name(string(table, "case_id", at)?, &format!("{at}:case_id"))?;
    string(table, "desired", at)?;
    string(table, "status", at)?;
    Ok(count as usize)
}

struct EvidenceKind {
    name: String,
    selectors: HashSet<String>,
    scopes: HashSet<String>,
}

fn evidence(root: &Table) -> Result<Vec<EvidenceKind>> {
    let evidence = root["evidence"]
        .as_table()
        .ok_or_else(|| invalid(ROOT, "evidence must be a table"))?;
    keys(evidence, &["artifact_kinds"], "Meta/FILEMAP.toml:evidence")?;
    let kinds = evidence["artifact_kinds"]
        .as_table()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid(ROOT, "evidence.artifact_kinds must be a non-empty table"))?;
    let mut parsed = Vec::new();
    for (name, raw) in kinds {
        // The producer's .NET regular expressions use a final line anchor.
        let stem = name.strip_suffix('\n').unwrap_or(name);
        if !stem.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            || !stem
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(invalid(
                ROOT,
                format!("invalid, duplicate, or case-colliding artifact kind: {name}"),
            ));
        }
        let kind = raw
            .as_table()
            .ok_or_else(|| invalid(ROOT, format!("artifact kind {name} must be a table")))?;
        keys(
            kind,
            &["profile", "selectors", "path_selectors"],
            &format!("{ROOT}:{name}"),
        )?;
        if !matches!(
            string(kind, "profile", ROOT)?,
            "structured-json" | "structured-yaml" | "opaque-text"
        ) {
            return Err(invalid(
                ROOT,
                format!("unknown Evidence profile for {name}"),
            ));
        }
        let mut artifact = EvidenceKind {
            name: name.clone(),
            selectors: HashSet::new(),
            scopes: HashSet::new(),
        };
        for (key, destination) in [
            ("selectors", &mut artifact.selectors),
            ("path_selectors", &mut artifact.scopes),
        ] {
            let values = kind[key]
                .as_array()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| invalid(ROOT, format!("{key} must be a non-empty array")))?;
            let mut seen = HashSet::new();
            for raw in values {
                let valid = raw.as_str().is_some_and(|value| {
                    let stem = value.strip_suffix('\n').unwrap_or(value);
                    let allowed = if key == "path_selectors" {
                        matches!(
                            value,
                            "experiments" | "formal" | "kernels" | "special" | "values"
                        )
                    } else {
                        !matches!(value, "." | "..")
                            && !stem.is_empty()
                            && stem.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')
                            })
                    };
                    allowed && seen.insert(value.to_ascii_lowercase())
                });
                if valid {
                    destination.insert(raw.as_str().unwrap().into());
                }
                if !valid {
                    let shown = match raw {
                        Value::String(text) => text.clone(),
                        Value::Boolean(true) => "True".into(),
                        Value::Boolean(false) => "False".into(),
                        other => other.to_string(),
                    };
                    return Err(invalid(
                        ROOT,
                        format!("invalid, duplicate, or case-colliding {key} value: {shown}"),
                    ));
                }
            }
        }
        parsed.push(artifact);
    }
    Ok(parsed)
}

pub fn repository_entries() -> Result<Vec<ProducerEntry>> {
    load_registry()
        .map(|registry| {
            registry
                .entries
                .into_iter()
                .map(|entry| entry.row)
                .collect()
        })
        .map_err(RegistryError::message)
}

fn load_registry() -> std::result::Result<Registry, RegistryError> {
    parse_registry(source::documents()?)
}

/// Admit the full policy for a captured header, even if the inventory has no links.
pub fn check_snapshot_policy(input: impl std::io::Read) -> Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Policy {
        documents: Vec<(String, String)>,
    }
    let policy: Policy = serde_json::from_reader(input).map_err(|e| e.to_string())?;
    let mut contents = std::collections::HashMap::new();
    for (path, text) in policy.documents {
        if contents.insert(path, text).is_some() {
            return Err("duplicate policy document".into());
        }
    }
    let domains = contents
        .remove(paths::DOMAIN_PATH)
        .ok_or_else(|| format!("missing {}", paths::DOMAIN_PATH))?;
    let registry = parse_registry(source::captured(&contents)?).map_err(RegistryError::message)?;
    if !crate::policy::complete_snapshot(registry.documents.len(), contents.len()) {
        return Err("undeclared FILEMAP document".into());
    }
    paths::parse_domains(domains.as_bytes())?;
    Ok(())
}

fn parse_registry(documents: Vec<(String, Table)>) -> std::result::Result<Registry, RegistryError> {
    let root = &documents[0].1;
    let mut expected = vec!["evidence", "residence_policy", "schema_version"];
    for key in ["files", "include"] {
        if root.contains_key(key) {
            expected.push(key);
        }
    }
    if expected.len() == 3 {
        return Err(invalid(ROOT, "files or include must be present").into());
    }
    keys(root, &expected, ROOT)?;
    if root["schema_version"].as_integer() != Some(6) {
        return Err(invalid(ROOT, "schema_version must be 6").into());
    }
    let residence_violations = residence(root)?;
    let mut entries = Vec::new();
    for (location, document) in &documents {
        let Some(files) = document.get("files") else {
            continue;
        };
        let tables = source::tables(files, location)?;
        let start = entries.len();
        for (index, table) in tables.into_iter().enumerate() {
            entries.push(entry::parse(table, &format!("{location}:files[{index}]"))?);
        }
        if entries[start..]
            .windows(2)
            .any(|p| p[0].row.pattern > p[1].row.pattern)
        {
            return Err(invalid(
                location,
                "file patterns must be unique and ordinally sorted",
            )
            .into());
        }
    }
    // All admitted patterns are printable ASCII, where UTF-8 and UTF-16 ordinal order agree.
    entries.sort_unstable_by(|a, b| a.row.pattern.cmp(&b.row.pattern));
    if entries
        .windows(2)
        .any(|p| p[0].row.pattern == p[1].row.pattern)
    {
        return Err(invalid(
            ROOT,
            "file patterns must be unique and ordinally sorted across all included files",
        )
        .into());
    }
    let mut artifacts = HashSet::new();
    for e in &entries {
        if e.artifact != "none" && !artifacts.insert(e.artifact.to_ascii_lowercase()) {
            return Err(invalid(ROOT, "artifact_id values other than none must be unique").into());
        }
    }
    for e in entries.iter().filter(|e| e.link.is_some()) {
        if !crate::policy::link_covered(
            entries
                .iter()
                .filter(|candidate| candidate.matches(&e.row.pattern))
                .count(),
        ) {
            return Err(invalid(
                ROOT,
                format!(
                    "symlink path {} must match exactly one FILEMAP entry",
                    e.row.pattern
                ),
            )
            .into());
        }
    }
    let evidence = evidence(root)?;
    Ok(Registry {
        entries,
        residence_violations,
        evidence,
        documents: documents.into_iter().map(|(path, _)| path).collect(),
    })
}

/// Run the project policy using the checkout's independent fact producers.
pub fn check_repository(scope_file: Option<&str>, mut output: impl std::io::Write) -> Result<u8> {
    let scope = scope_file.map(scope::Scope::read).transpose()?;
    let whole_tree = scope::Scope::WHOLE_TREE;
    let inspection = scope.as_ref().unwrap_or(&whole_tree);
    let findings = match load_registry() {
        Ok(registry) => {
            facts::require_git_root()?;
            let root = std::path::Path::new(".");
            let release = release::ReleaseMembers::current(root)?;
            let reference = compiled_judge::launcher_reference(root, release.is_some())?;
            let mut worktree = facts::read_worktree()?;
            let launcher =
                compiled_judge::selected_launcher(root, reference.as_deref(), &worktree)?;
            let scoped_lean_source = launcher.is_some();
            let mut release_paths = HashSet::new();
            if let Some(release) = &release {
                release.verify_installed(
                    root,
                    worktree
                        .iter()
                        .filter(|row| row.index_mode.is_some())
                        .map(|row| row.path.as_str()),
                    |_| false,
                )?;
                // The overlay may already be visible as untracked files when tools/ is not ignored.
                worktree.retain(|row| !release.members().contains_key(&row.path));
                for (path, member) in release.members() {
                    release_paths.insert(path.as_str());
                    worktree.push(facts::WorktreeRow {
                        path: path.clone(),
                        index_mode: None,
                        kind: facts::FileKind::Regular,
                        effective_mode: Some(member.effective_mode()),
                        link_target: None,
                        published_contents: None,
                    });
                }
                worktree.sort_unstable_by(|left, right| ordinal(&left.path, &right.path));
            }
            admission_materials::supply(root, &registry, &release_paths, &mut worktree)?;
            if release.is_none() {
                compiled_judge::supply(root, &registry, inspection, &mut worktree, launcher)?;
                admission_readers::supply_sources(root, &registry, &mut worktree)?;
                compile_proof::supply(root, &registry, &mut worktree)?;
                cache_ensure::supply(root, &registry, &mut worktree, inspection)?;
                lean_report::supply_inspector_sources(root, &registry, &mut worktree, inspection)?;
                report_workspace::supply(root, &registry, &mut worktree, inspection)?;
                report_workspace::supply_prepare(root, &registry, &mut worktree, inspection)?;
                report_workspace::supply_native(root, &registry, &mut worktree, inspection)?;
                lean_build::supply(root, &registry, &mut worktree, inspection)?;
                lean_build::supply_sources(root, &registry, &mut worktree, inspection)?;
                actions_shards::supply(root, &registry, &mut worktree, inspection)?;
                inspector_interface::supply(root, &registry, &mut worktree)?;
                inspector_manifests::supply(root, &registry, &mut worktree)?;
                inspector_planning::supply(root, &registry, &mut worktree, inspection)?;
                scribe_sources::supply(root, &registry, &mut worktree)?;
                scribe_project::supply(root, &registry, &mut worktree)?;
                truth_sources::supply(root, &registry, &mut worktree)?;
            }
            conform::inspect(
                &registry,
                &worktree,
                &release_paths,
                scoped_lean_source,
                inspection,
            )?
        }
        Err(RegistryError::Finding {
            code,
            path,
            message,
        }) => {
            vec![conform::Finding {
                code,
                path,
                message,
            }]
        }
        Err(RegistryError::Infrastructure(message)) => return Err(message),
    };
    if let Some(scope) = scope {
        writeln!(output, "FILEMAP_SCOPE {}", scope.description())
            .map_err(|error| error.to_string())?;
    }
    for finding in &findings {
        writeln!(
            output,
            "{} {}: {}",
            finding.code, finding.path, finding.message
        )
        .map_err(|error| error.to_string())?;
    }
    output.flush().map_err(|error| error.to_string())?;
    Ok(u8::from(!findings.is_empty()))
}
