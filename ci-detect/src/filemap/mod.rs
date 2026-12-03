mod entry;
pub mod release;
mod source;

use std::collections::{BTreeSet, HashSet};
use toml::{Table, Value};

const ROOT: &str = "Meta/FILEMAP.toml";
type Result<T> = std::result::Result<T, String>;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProducerEntry {
    pub pattern: String,
    pub produced_by: String,
    pub runtime_disposition: String,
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

fn residence(root: &Table) -> Result<()> {
    let at = "Meta/FILEMAP.toml:residence_policy";
    let table = root["residence_policy"]
        .as_table()
        .ok_or_else(|| invalid(ROOT, "residence_policy must be a table"))?;
    keys(
        table,
        &["case_id", "desired", "known_violation_count", "status"],
        at,
    )?;
    if !table["known_violation_count"]
        .as_integer()
        .is_some_and(|n| (0..=i64::from(i32::MAX)).contains(&n))
    {
        return Err(invalid(
            at,
            "known_violation_count must be a non-negative 32-bit integer",
        ));
    }
    canonical_name(string(table, "case_id", at)?, &format!("{at}:case_id"))?;
    string(table, "desired", at)?;
    string(table, "status", at)?;
    Ok(())
}

fn evidence(root: &Table) -> Result<()> {
    let evidence = root["evidence"]
        .as_table()
        .ok_or_else(|| invalid(ROOT, "evidence must be a table"))?;
    keys(evidence, &["artifact_kinds"], "Meta/FILEMAP.toml:evidence")?;
    let kinds = evidence["artifact_kinds"]
        .as_table()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid(ROOT, "evidence.artifact_kinds must be a non-empty table"))?;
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
        for key in ["selectors", "path_selectors"] {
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
    }
    Ok(())
}

pub fn repository_entries() -> Result<Vec<ProducerEntry>> {
    let documents = source::documents()?;
    let root = &documents[0].1;
    let mut expected = vec!["evidence", "residence_policy", "schema_version"];
    for key in ["files", "include"] {
        if root.contains_key(key) {
            expected.push(key);
        }
    }
    if expected.len() == 3 {
        return Err(invalid(ROOT, "files or include must be present"));
    }
    keys(root, &expected, ROOT)?;
    if root["schema_version"].as_integer() != Some(6) {
        return Err(invalid(ROOT, "schema_version must be 6"));
    }
    residence(root)?;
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
            ));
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
        ));
    }
    let mut artifacts = HashSet::new();
    for e in &entries {
        if e.artifact != "none" && !artifacts.insert(e.artifact.to_ascii_lowercase()) {
            return Err(invalid(
                ROOT,
                "artifact_id values other than none must be unique",
            ));
        }
    }
    for e in entries.iter().filter(|e| e.link) {
        if entries
            .iter()
            .filter(|candidate| candidate.matches(&e.row.pattern))
            .count()
            != 1
        {
            return Err(invalid(
                ROOT,
                format!(
                    "symlink path {} must match exactly one FILEMAP entry",
                    e.row.pattern
                ),
            ));
        }
    }
    evidence(root)?;
    Ok(entries.into_iter().map(|e| e.row).collect())
}
