//! Full FILEMAP validation in the order in which the loader reads fields.
use super::{
    MAP, MISSING_PLANE, Pattern, Result, Row, decisions, exclusions, git_projection, invalid,
    judge, ordinal,
};
use crate::source_entry::snapshot::{literal, referent};
use std::collections::{HashMap, HashSet};
use toml_edit::{Item, TableLike, Value};

fn exact(table: &dyn TableLike, at: &str, keys: &[&str], optional: &[&str]) -> Result<()> {
    let mut extra: Vec<_> = table
        .iter()
        .map(|(k, _)| k)
        .filter(|k| !keys.contains(k) && !optional.contains(k))
        .collect();
    let mut missing: Vec<_> = keys
        .iter()
        .copied()
        .filter(|k| !table.contains_key(k))
        .collect();
    if extra.is_empty() && missing.is_empty() {
        return Ok(());
    }
    extra.sort_by(|a, b| ordinal(a, b));
    missing.sort_by(|a, b| ordinal(a, b));
    Err(invalid(
        at,
        &format!(
            "unknown keys [{}] or missing keys [{}]",
            extra.join(", "),
            missing.join(", ")
        ),
    ))
}

fn raw<'a>(row: &'a dyn TableLike, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Item::as_str)
}
fn field<'a>(row: &'a dyn TableLike, key: &str, at: &str) -> Result<&'a str> {
    raw(row, key)
        .filter(|s| !s.is_empty() && s.trim() == *s)
        .ok_or_else(|| invalid(at, &format!("{key} must be a non-empty canonical string")))
}
fn name<'a>(s: &'a str, at: &str) -> Result<&'a str> {
    if s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
    {
        Ok(s)
    } else {
        Err(invalid(at, "value is not a canonical program/check name"))
    }
}
fn names<'a>(row: &'a dyn TableLike, key: &str, at: &str) -> Result<Vec<&'a str>> {
    let items = row
        .get(key)
        .and_then(Item::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| invalid(at, &format!("{key} must be a non-empty string array")))?;
    let mut values = vec![];
    for (i, v) in items.iter().enumerate() {
        let s = v
            .as_str()
            .ok_or_else(|| invalid(at, &format!("{key} must contain only strings")))?;
        values.push(name(s, &format!("{at}:{key}[{i}]"))?);
    }
    let mut seen = HashSet::new();
    if values.windows(2).any(|w| w[0] > w[1])
        || values.iter().any(|s| !seen.insert(s.to_ascii_lowercase()))
    {
        return Err(invalid(
            at,
            &format!("{key} must be unique (without case collisions) and ordinally sorted"),
        ));
    }
    Ok(values)
}

pub(super) fn root(root: &dyn TableLike) -> Result<()> {
    if !root.contains_key("files") && !root.contains_key("include") {
        return Err(invalid(MAP, "files or include must be present"));
    }
    exact(
        root,
        MAP,
        &["evidence", "residence_policy", "schema_version"],
        &["files", "include"],
    )?;
    if root.get("schema_version").and_then(Item::as_integer) != Some(6) {
        return Err(invalid(MAP, "schema_version must be 6"));
    }
    let table = root
        .get("residence_policy")
        .and_then(Item::as_table_like)
        .ok_or_else(|| invalid(MAP, "residence_policy must be a table"))?;
    let at = &format!("{MAP}:residence_policy");
    exact(
        table,
        at,
        &["case_id", "desired", "known_violation_count", "status"],
        &[],
    )?;
    if !table
        .get("known_violation_count")
        .and_then(Item::as_integer)
        .is_some_and(|v| (0..=i32::MAX as i64).contains(&v))
    {
        return Err(invalid(
            at,
            "known_violation_count must be a non-negative 32-bit integer",
        ));
    }
    name(field(table, "case_id", at)?, &format!("{at}:case_id"))?;
    field(table, "desired", at)?;
    field(table, "status", at)?;
    Ok(())
}

fn symlink(row: &dyn TableLike, at: &str) -> Result<bool> {
    let Some(value) = row.get("symlink") else {
        return Ok(false);
    };
    let bad = || {
        invalid(
            at,
            "symlink requires a literal committed-source path and exactly target and kind (file or directory)",
        )
    };
    let link = value
        .as_table_like()
        .filter(|t| t.len() == 2)
        .ok_or_else(bad)?;
    let target = raw(link, "target").ok_or_else(bad)?;
    let kind = raw(link, "kind")
        .filter(|s| matches!(*s, "file" | "directory"))
        .ok_or_else(bad)?;
    let path = raw(row, "pattern").filter(|s| literal(s)).ok_or_else(bad)?;
    if raw(row, "runtime_disposition") != Some("committed-source") {
        return Err(bad());
    }
    let resolved = referent(path, target).ok_or_else(|| {
        let root = target.split('/').eq(path.split('/').skip(1).map(|_| ".."));
        invalid(
            at,
            if root {
                "symlink cannot target the repository root"
            } else {
                "symlink target must be a canonical relative path within the repository"
            },
        )
    })?;
    let reserved = |p: &str| {
        p.split('/')
            .any(|part| part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case(".lake"))
    };
    let child = |p: &str, parent: &str| {
        p.strip_prefix(parent)
            .is_some_and(|tail| tail.starts_with('/'))
    };
    if !decisions::link_allowed(
        reserved(path) || reserved(&resolved),
        git_projection::document(path) || git_projection::document(&resolved) || child(MAP, path),
        resolved == path,
        child(&resolved, path),
        kind == "directory",
        child(path, &resolved),
    ) {
        return Err(invalid(
            at,
            "symlink cannot alias Git/cache state, FILEMAP, itself or an ancestor directory",
        ));
    }
    Ok(true)
}

pub(super) struct Entry<'a> {
    pub source: &'a dyn TableLike,
    pub row: Row,
    pub id: &'a str,
    pub flags: u32,
    pub link: bool,
}

pub(super) fn parse<'a>(row: &'a dyn TableLike, at: &str) -> Result<Entry<'a>> {
    if !row.contains_key("admission_plane") {
        return Err(invalid(at, MISSING_PLANE));
    }
    let runtime = raw(row, "runtime_disposition");
    let id = raw(row, "artifact_id");
    let violation = row.contains_key("residence_violation");
    let shape = decisions::entry_shape(
        runtime == Some("run-local"),
        runtime == Some("committed-source"),
        raw(row, "kind") == Some("generated"),
        id == Some("none"),
        id.is_some_and(|s| s != "none"),
        raw(row, "pattern").is_some_and(|s| s.contains('*')),
        violation,
    );
    let mut keys = vec![
        "admission_plane",
        "artifact_id",
        "consumed_by",
        "kind",
        "pattern",
        "produced_by",
        "runtime_disposition",
        "verified_by",
    ];
    match shape {
        1 => keys.push("residence_violation"),
        2 => keys.extend(["mode", "history_requirement"]),
        _ => (),
    }
    exact(row, at, &keys, &["symlink", "digestion_source", "exclude"])?;
    if row
        .get("digestion_source")
        .is_some_and(|v| v.as_bool() != Some(true))
    {
        return Err(invalid(
            at,
            "digestion_source must be the canonical boolean true",
        ));
    }
    let link = symlink(row, at)?;
    let pattern = field(row, "pattern", at)?;
    Pattern::parse(pattern, true)?;
    let kind = field(row, "kind", at)?;
    if !matches!(kind, "truth" | "program" | "data" | "generated" | "ledger") {
        return Err(invalid(
            at,
            "kind must be truth, program, data, generated, or ledger",
        ));
    }
    let judge = judge(row, at)?;
    let producer = name(field(row, "produced_by", at)?, &format!("{at}:produced_by"))?;
    let consumers = names(row, "consumed_by", at)?;
    let checks = names(row, "verified_by", at)?;
    if violation {
        if row.get("residence_violation").and_then(Item::as_bool) != Some(true) {
            return Err(invalid(
                at,
                "residence_violation must be the canonical boolean true",
            ));
        }
        if kind != "data" {
            return Err(invalid(
                at,
                "residence_violation is valid only for data entries",
            ));
        }
    }
    if kind == "generated" {
        if producer == "none" {
            return Err(invalid(at, "generated produced_by must name a producer"));
        }
        if !checks.contains(&producer) {
            return Err(invalid(
                at,
                "generated verified_by must include its producer",
            ));
        }
    }
    let id = name(field(row, "artifact_id", at)?, &format!("{at}:artifact_id"))?;
    let runtime = field(row, "runtime_disposition", at)?;
    if !matches!(
        runtime,
        "committed-source" | "committed-ledger" | "run-local"
    ) {
        return Err(invalid(
            at,
            "runtime_disposition must be committed-source, committed-ledger, or run-local",
        ));
    }
    let (mode, history) = if shape == 2 {
        let mode = field(row, "mode", at)?;
        let history = field(row, "history_requirement", at)?;
        (
            mode.len() == 6 && mode.bytes().all(|b| (b'0'..=b'7').contains(&b)),
            history == "not-required",
        )
    } else {
        (false, false)
    };
    match decisions::disposition(
        shape == 2,
        kind == "generated",
        id != "none",
        mode,
        history,
        kind == "ledger",
        runtime == "committed-ledger",
    ) {
        1 => {
            return Err(invalid(
                at,
                "generated artifact projection fields are invalid",
            ));
        }
        2 => {
            return Err(invalid(
                at,
                "committed-ledger disposition requires ledger kind",
            ));
        }
        3 => {
            return Err(invalid(
                at,
                "ledger kind requires committed-ledger disposition",
            ));
        }
        _ => (),
    }
    let exclude = exclusions(row, at)?;
    let flags = (2 * u32::from(kind == "truth"))
        | (4 * u32::from(!judge))
        | (8 * u32::from(consumers.contains(&"Lean")))
        | (16 * u32::from(checks.contains(&"lean-build")))
        | (32 * u32::from(runtime == "committed-source"));
    Ok(Entry {
        source: row,
        row: Row {
            pattern: pattern.into(),
            judge,
            exclude,
        },
        flags,
        id,
        link,
    })
}

fn selectors(table: &dyn TableLike, key: &str) -> Result<Vec<String>> {
    let a = table
        .get(key)
        .and_then(Item::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| invalid(MAP, &format!("{key} must be a non-empty array")))?;
    let mut seen = HashSet::new();
    let mut values = vec![];
    for v in a {
        let valid = |s: &str| {
            if key == "selectors" {
                let part = s.strip_suffix('\n').unwrap_or(s);
                !matches!(s, "." | "..")
                    && !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            } else {
                matches!(
                    s,
                    "experiments" | "formal" | "kernels" | "special" | "values"
                )
            }
        };
        let Some(s) = v
            .as_str()
            .filter(|s| valid(s) && seen.insert(s.to_ascii_lowercase()))
        else {
            let display = match v {
                Value::String(s) => s.value().clone(),
                Value::Boolean(b) => if *b.value() { "True" } else { "False" }.into(),
                Value::Array(_) => "Tomlyn.Model.TomlArray".into(),
                Value::InlineTable(_) => "Tomlyn.Model.TomlTable".into(),
                Value::Integer(i) => i.value().to_string(),
                Value::Float(f) => f.value().to_string(),
                Value::Datetime(d) => d.value().to_string(),
            };
            return Err(invalid(
                MAP,
                &format!("invalid, duplicate, or case-colliding {key} value: {display}"),
            ));
        };
        values.push(s.to_owned());
    }
    Ok(values)
}

pub(super) struct Evidence {
    pub selectors: HashMap<String, (Vec<String>, Vec<String>)>,
    pub profiles: HashMap<String, super::EvidenceProfile>,
}

pub(super) fn evidence(root: &dyn TableLike) -> Result<Evidence> {
    let table = root
        .get("evidence")
        .and_then(Item::as_table_like)
        .ok_or_else(|| invalid(MAP, "evidence must be a table"))?;
    exact(table, &format!("{MAP}:evidence"), &["artifact_kinds"], &[])?;
    let kinds = table
        .get("artifact_kinds")
        .and_then(Item::as_table_like)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| invalid(MAP, "evidence.artifact_kinds must be a non-empty table"))?;
    let mut result = HashMap::new();
    let mut profiles = HashMap::new();
    for (tag, value) in kinds.iter() {
        let name = tag.strip_suffix('\n').unwrap_or(tag);
        if !name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(invalid(
                MAP,
                &format!("invalid, duplicate, or case-colliding artifact kind: {tag}"),
            ));
        }
        let entry = value
            .as_table_like()
            .ok_or_else(|| invalid(MAP, &format!("artifact kind {tag} must be a table")))?;
        exact(
            entry,
            &format!("{MAP}:{tag}"),
            &["profile", "selectors", "path_selectors"],
            &[],
        )?;
        let profile = match field(entry, "profile", MAP)? {
            "structured-json" => super::EvidenceProfile::Json,
            "structured-yaml" => super::EvidenceProfile::Yaml,
            "opaque-text" => super::EvidenceProfile::Opaque,
            _ => return Err(invalid(MAP, &format!("unknown Evidence profile for {tag}"))),
        };
        profiles.insert(tag.to_owned(), profile);
        result.insert(
            tag.to_owned(),
            (
                selectors(entry, "selectors")?,
                selectors(entry, "path_selectors")?,
            ),
        );
    }
    Ok(Evidence {
        selectors: result,
        profiles,
    })
}
