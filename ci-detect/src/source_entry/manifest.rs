//! Both FILEMAP views come from the same snapshot. The plane view does
//! not require the full candidate schema and only reads a base on deletion.
use super::{Result, Snapshot, render::Diagnostic};
use crate::policy::source_manifest as decisions;
use crate::{
    admission_plane::{self, Endpoint, Request, Row, manifest::Manifest},
    git_projection,
    git_release::Changes,
    policy,
};
use std::collections::{HashMap, HashSet};
use toml_edit::{Item, TableLike};
mod canonical;
mod documents;
mod snapshot;
pub(super) use documents::syntax as toml_syntax;
mod domains;
mod entries;
pub(super) mod yaml;
use admission_plane::Pattern;
use documents::{Fault, invalid, parse_error, resolve, tables};

const MAP: &str = "Meta/FILEMAP.toml";
const DOMAINS: &str = "Meta/domains.yaml";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EvidenceProfile {
    Json,
    Yaml,
    Opaque,
}

struct FileMap {
    index: Manifest,
    flags: Vec<(String, u32)>,
    canonical: std::sync::Arc<[u8]>,
}
pub struct Policy {
    pub(super) evidence_profiles: HashMap<String, EvidenceProfile>,
    map: FileMap,
    canonical_domains: Vec<u8>,
    pub domains: HashMap<String, i32>,
    pub evidence: HashMap<String, (Vec<String>, Vec<String>)>,
}
impl Policy {
    pub fn lookup(&self, path: &str) -> (u32, i32, i32) {
        let hits = self.map.index.matches(path);
        let flags = if let [i] = hits[..] {
            let (name, flags) = &self.map.flags[i];
            *flags | u32::from(name == path)
        } else {
            0
        };
        (flags, hits.len() as i32, 0)
    }
}

fn ordinal(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

fn ordered<'a>(names: impl Iterator<Item = &'a str>, strict: bool) -> bool {
    let units: Vec<Vec<_>> = names.map(|s| s.encode_utf16().collect()).collect();
    let names: Vec<_> = units.iter().map(Vec::as_slice).collect();
    decisions::ordered(&names, strict)
}

fn exclusions(row: &dyn TableLike, at: &str) -> std::result::Result<Vec<String>, Fault> {
    let Some(raw) = row.get("exclude") else {
        return Ok(vec![]);
    };
    let bad = || parse_error(at, "exclude must be a non-empty string array");
    let values = raw
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(bad)?
        .iter()
        .map(|v| v.as_str().map(str::to_owned).ok_or_else(bad))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if !ordered(values.iter().map(String::as_str), true) {
        return Err(parse_error(
            at,
            "exclude must be unique and ordinally sorted",
        ));
    }
    for value in &values {
        Pattern::parse(value, true).map_err(Fault::Pattern)?;
    }
    Ok(values)
}

const MISSING_PLANE: &str = "FILEMAP-ADMISSION-PLANE-MISSING: admission_plane is required";

fn judge(row: &dyn TableLike, at: &str) -> Result<bool> {
    match row.get("admission_plane") {
        None => Err(invalid(at, MISSING_PLANE)),
        Some(value) => match value.as_str() {
            Some("judge") => Ok(true),
            Some("content") => Ok(false),
            _ => Err(invalid(
                at,
                "FILEMAP-ADMISSION-PLANE-INVALID: admission_plane must be judge or content",
            )),
        },
    }
}

fn projection(snapshot: &Snapshot, source: &str) -> Result<Vec<Row>> {
    if !snapshot.files.contains_key(MAP) {
        return Err(format!("{source} FILEMAP is unavailable"));
    }
    let read = || -> std::result::Result<Vec<Row>, Fault> {
        let mut rows = vec![];
        for (path, doc) in resolve(snapshot, false, source == "protected-base")? {
            for (i, row) in tables(doc.as_table(), &path, false)?
                .into_iter()
                .enumerate()
            {
                let at = format!("{path}:files[{i}]");
                let pattern = row
                    .get("pattern")
                    .and_then(Item::as_str)
                    .ok_or_else(|| Fault::Format(invalid(&at, "pattern must be a string")))?;
                let judge = judge(row, &at).map_err(Fault::Format)?;
                let exclude = exclusions(row, &at)?;
                Pattern::parse(pattern, false).map_err(Fault::Pattern)?;
                rows.push(Row {
                    pattern: pattern.into(),
                    judge,
                    exclude,
                });
            }
        }
        Ok(rows)
    };
    read().map_err(|e| e.plane(source))
}
pub(super) fn plane(
    current: &Snapshot,
    base: &Snapshot,
    changes: &Changes,
    out: &mut Vec<Diagnostic>,
) -> Result<()> {
    let paths: Vec<_> = changes
        .iter()
        .filter(|(_, k)| **k != 3)
        .map(|(p, _)| p)
        .collect();
    if paths.is_empty() {
        return Ok(());
    }
    let endpoints: Vec<_> = paths
        .iter()
        .map(|&p| Endpoint {
            path: p.clone(),
            current: current.files.contains_key(p),
            protected: base.files.contains_key(p),
            policy: git_projection::document(p),
        })
        .collect();
    let deleted = |p: &Endpoint| policy::plane_use_protected(p.current, p.protected);
    let candidate = projection(current, "candidate")?;
    let baseline = endpoints
        .iter()
        .any(deleted)
        .then(|| projection(base, "protected-base"))
        .transpose()?;
    let [state, i, count] = admission_plane::evaluate(Request {
        candidate,
        baseline,
        endpoints,
    })?;
    match state {
        1 | 2 => (),
        3 => out.push(Diagnostic {
            rule: 29,
            title: "Admission plane partition".into(),
            severity: 1,
            effect: 0,
            path: MAP.into(),
            message: "ADMISSION-PLANE-MIXED: judge and content paths are submitted together; all ordinary validation still applies".into(),
        }),
        4 => {
            let p = paths[i as usize];
            let source = if !current.files.contains_key(p) && base.files.contains_key(p) {
                "protected-base"
            } else {
                "candidate"
            };
            return Err(format!("changed path must match exactly one FILEMAP entry; path={p} matches={count} manifest={source}"));
        }
        5 => return Err("FILEMAP policy source must be assigned to the judge admission plane".into()),
        _ => return Err("unexpected native admission plane result".into()),
    }
    Ok(())
}

// The vocabulary must exist before FILEMAP loading, but its syntax is read last.
pub(super) fn load(snapshot: &Snapshot) -> Result<Policy> {
    if !snapshot.files.contains_key(DOMAINS) {
        return Err(format!("current snapshot lacks {DOMAINS}"));
    }
    let (map, evidence) = filemap(snapshot)?;
    let (domains, canonical_domains) = domains::parse_with_bytes(snapshot.text(DOMAINS)?)?;
    Ok(Policy {
        map,
        domains,
        canonical_domains,
        evidence: evidence.selectors,
        evidence_profiles: evidence.profiles,
    })
}

fn filemap(snapshot: &Snapshot) -> Result<(FileMap, entries::Evidence)> {
    let docs = resolve(snapshot, true, false)?;
    let root = docs[0].1.as_table();
    entries::root(root)?;
    let mut entries = vec![];
    for (path, doc) in &docs {
        let start = entries.len();
        for (i, row) in tables(doc.as_table(), path, true)?.into_iter().enumerate() {
            entries.push(entries::parse(row, &format!("{path}:files[{i}]"))?);
        }
        if !ordered(
            entries[start..]
                .iter()
                .map(|entry| entry.row.pattern.as_str()),
            false,
        ) {
            return Err(invalid(
                path,
                "file patterns must be unique and ordinally sorted",
            ));
        }
    }
    entries.sort_by(|a, b| ordinal(&a.row.pattern, &b.row.pattern));
    if entries
        .windows(2)
        .any(|w| w[0].row.pattern == w[1].row.pattern)
    {
        return Err(invalid(
            MAP,
            "file patterns must be unique and ordinally sorted across all included files",
        ));
    }
    let mut ids = HashSet::new();
    if entries
        .iter()
        .any(|e| e.id != "none" && !ids.insert(e.id.to_ascii_lowercase()))
    {
        return Err(invalid(
            MAP,
            "artifact_id values other than none must be unique",
        ));
    }
    let mut links = vec![];
    let mut flags = vec![];
    let mut rows = vec![];
    let mut sources = Vec::new();
    for entry in entries {
        sources.push(entry.source);
        if entry.link {
            links.push(entry.row.pattern.clone());
        }
        flags.push((entry.row.pattern.clone(), entry.flags));
        rows.push(entry.row);
    }
    let index = Manifest::new(rows)?;
    for path in links {
        if index.matches(&path).len() != 1 {
            return Err(invalid(
                MAP,
                &format!("symlink path {path} must match exactly one FILEMAP entry"),
            ));
        }
    }
    let evidence = entries::evidence(root)?;
    let canonical = canonical::write(root, sources)?.into();
    Ok((
        FileMap {
            index,
            flags,
            canonical,
        },
        evidence,
    ))
}
