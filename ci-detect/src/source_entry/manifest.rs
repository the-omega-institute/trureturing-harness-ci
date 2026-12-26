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
pub(super) mod project;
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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum VocabularySyntax {
    #[default]
    Admission,
    RepositoryConfiguration,
}

pub(super) fn load(snapshot: &Snapshot) -> Result<Policy> {
    load_with(snapshot, VocabularySyntax::Admission)
}

// The vocabulary must exist before FILEMAP loading, but its syntax is read last.
fn load_with(snapshot: &Snapshot, syntax: VocabularySyntax) -> Result<Policy> {
    if !snapshot.files.contains_key(DOMAINS) {
        return Err(format!("current snapshot lacks {DOMAINS}"));
    }
    let (map, evidence) = filemap(snapshot)?;
    let (domains, canonical_domains) = domains::parse_with_bytes(snapshot.text(DOMAINS)?, syntax)?;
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

#[cfg(test)]
mod deletion_tests {
    use super::{Changes, MAP, Result, Snapshot, plane};
    use crate::source_entry::snapshot::Entry;

    const PATH: &str = "retired/component.txt";
    const MAP_ONLY: &[u8] = b"schema_version = 2\n[[files]]\n\
        pattern = 'Meta/FILEMAP.toml'\nadmission_plane = 'judge'";
    const JUDGE: &[u8] = b"schema_version = 2\n[[files]]\n\
        pattern = 'retired/component.txt'\nadmission_plane = 'judge'";
    const CONTENT: &[u8] = b"schema_version = 2\n[[files]]\n\
        pattern = 'retired/component.txt'\nadmission_plane = 'content'";
    const BROKEN: &[u8] = b"files = [";

    fn entry(bytes: &[u8]) -> Entry {
        Entry {
            body: Some(bytes.into()),
            identity: None,
            mode: "100644",
        }
    }

    fn snapshot(map: Option<&[u8]>, present: bool) -> Snapshot {
        let mut data = Snapshot::default();
        if let Some(bytes) = map {
            data.files.insert(MAP.into(), entry(bytes));
        }
        if present {
            data.files.insert(PATH.into(), entry(b"component\n"));
        }
        data
    }

    #[track_caller]
    fn deletion(now: &Snapshot, base: &Snapshot) -> Result<()> {
        let mut notes = vec![];
        let result = plane(now, base, &Changes::from([(PATH.into(), 2)]), &mut notes);
        assert!(notes.is_empty(), "{notes:?}");
        result
    }

    #[track_caller]
    fn selected(mut now: Snapshot, base: &Snapshot, expected: &str) {
        deletion(&now, base).unwrap();
        // A second endpoint makes the selected plane observable through SL-029.
        let original = now.text(MAP).unwrap().to_owned();
        now.files.insert("peer.txt".into(), entry(b"peer\n"));
        let changes = Changes::from([(PATH.into(), 2), ("peer.txt".into(), 0)]);
        for peer in ["judge", "content"] {
            let map =
                format!("{original}\n[[files]]\npattern = 'peer.txt'\nadmission_plane = '{peer}'");
            now.files.insert(MAP.into(), entry(map.as_bytes()));
            let mut notes = vec![];
            plane(&now, base, &changes, &mut notes).unwrap();
            assert_eq!(
                notes.len(),
                usize::from(peer != expected),
                "{peer} vs {expected}"
            );
            if let [note] = notes.as_slice() {
                assert_eq!((note.rule, note.severity, note.effect), (29, 1, 0));
            }
        }
    }

    #[test]
    fn confirmed_deletions_use_the_base_even_when_the_candidate_disagrees() {
        for (old, opposite, expected) in [(JUDGE, CONTENT, "judge"), (CONTENT, JUDGE, "content")] {
            let base = snapshot(Some(old), true);
            for map in [MAP_ONLY, opposite] {
                selected(snapshot(Some(map), false), &base, expected);
            }
        }
    }

    #[test]
    fn a_claimed_deletion_cannot_replace_snapshot_membership() {
        for (old, current) in [(true, true), (false, true), (false, false)] {
            let base = snapshot(Some(JUDGE), old);
            let mut now = snapshot(Some(MAP_ONLY), current);
            assert_eq!(
                deletion(&now, &base).unwrap_err(),
                "changed path must match exactly one FILEMAP entry; \
                 path=retired/component.txt matches=0 manifest=candidate"
            );
            now.files.insert(MAP.into(), entry(CONTENT));
            selected(now, &base, "content");
        }
    }

    #[test]
    fn present_paths_do_not_parse_a_broken_base() {
        for (old, map, expected) in [(false, JUDGE, "judge"), (true, CONTENT, "content")] {
            let base = snapshot(Some(BROKEN), old);
            selected(snapshot(Some(map), true), &base, expected);
        }
    }

    #[test]
    fn a_deleted_path_needs_one_valid_base_match_even_with_a_candidate_match() {
        let candidate = b"schema_version = 2\n\
            [[files]]\npattern = 'Meta/FILEMAP.toml'\nadmission_plane = 'judge'\n\
            [[files]]\npattern = 'retired/component.txt'\nadmission_plane = 'judge'";
        let now = snapshot(Some(candidate), false);
        let missing = "changed path must match exactly one FILEMAP entry; \
                       path=retired/component.txt matches=0 manifest=protected-base";
        let schema = "protected-base FILEMAP cannot be parsed: \
                      Invalid FILEMAP at protected-base Meta/FILEMAP.toml: \
                      root schema_version must be 2, 3, 4, 5 or 6.";
        let cases: &[(Option<&[u8]>, &str)] = &[
            (None, "protected-base FILEMAP is unavailable"),
            (Some(b"schema_version = 2"), missing),
            (
                Some(b"schema_version = 2\n[[files]]\npattern = 'other.txt'\nadmission_plane = 'judge'"),
                missing,
            ),
            (
                Some(b"schema_version = 2\n\
                    [[files]]\npattern = '**'\nadmission_plane = 'judge'\n\
                    [[files]]\npattern = 'retired/*'\nadmission_plane = 'content'"),
                "changed path must match exactly one FILEMAP entry; \
                 path=retired/component.txt matches=2 manifest=protected-base",
            ),
            (Some(b"[[files]]\npattern = '**'"), schema),
            (
                Some(b"[[files]]\npattern = '**'\nadmission_plane = 'observer'"),
                schema,
            ),
            (
                Some(b"schema_version = 2\n[[files]]\n\
                    pattern = 'retired/?.txt'\nadmission_plane = 'judge'"),
                "protected-base FILEMAP: FILEMAP-PATTERN-UNSAFE: \
                 unsafe FILEMAP pattern: retired/?.txt",
            ),
        ];
        for &(map, expected) in cases {
            let mut base = snapshot(map, true);
            assert_eq!(deletion(&now, &base).unwrap_err(), expected, "{map:?}");
            base.files.insert(MAP.into(), entry(CONTENT));
            deletion(&now, &base).unwrap();
        }
        let mut base = snapshot(Some(BROKEN), true);
        let error = deletion(&now, &base).unwrap_err();
        assert!(
            error.starts_with(
                "protected-base FILEMAP cannot be parsed: \
                 Invalid FILEMAP at protected-base Meta/FILEMAP.toml: invalid TOML: "
            ),
            "{error}"
        );
        base.files.insert(MAP.into(), entry(CONTENT));
        selected(now, &base, "content");
    }

    #[test]
    fn all_deleted_changes_still_validate_candidate_metadata_first() {
        let mut base = snapshot(Some(JUDGE), true);
        let schema = "candidate FILEMAP cannot be parsed: Invalid FILEMAP at Meta/FILEMAP.toml: \
                      root schema_version must be 2, 3, 4, 5 or 6.";
        let cases: &[(Option<&[u8]>, &str)] = &[
            (None, "candidate FILEMAP is unavailable"),
            (Some(b"[[files]]\npattern = 'unrelated'"), schema),
            (
                Some(b"[[files]]\npattern = 'unrelated'\nadmission_plane = 'observer'"),
                schema,
            ),
            (
                Some(b"\xff"),
                "candidate FILEMAP cannot be parsed: Invalid FILEMAP at Meta/FILEMAP.toml: \
                 bytes are not strict UTF-8.",
            ),
        ];
        for &(map, expected) in cases {
            let mut now = snapshot(map, false);
            assert_eq!(deletion(&now, &base).unwrap_err(), expected, "{map:?}");
            now.files.insert(MAP.into(), entry(MAP_ONLY));
            deletion(&now, &base).unwrap();
        }
        let mut now = snapshot(Some(BROKEN), false);
        let error = deletion(&now, &base).unwrap_err();
        assert!(
            error.starts_with(
                "candidate FILEMAP cannot be parsed: Invalid FILEMAP at Meta/FILEMAP.toml: \
                 invalid TOML: "
            ),
            "{error}"
        );
        base.files.insert(MAP.into(), entry(b"\xff"));
        assert_eq!(deletion(&now, &base).unwrap_err(), error);
        now.files.insert(MAP.into(), entry(MAP_ONLY));
        assert_eq!(
            deletion(&now, &base).unwrap_err(),
            "protected-base FILEMAP cannot be parsed: \
             Invalid FILEMAP at protected-base Meta/FILEMAP.toml: bytes are not strict UTF-8."
        );
        base.files.insert(MAP.into(), entry(JUDGE));
        deletion(&now, &base).unwrap();
    }
}
