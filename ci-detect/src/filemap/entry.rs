use super::{ProducerEntry, Result, canonical_name, invalid, keys, source::fragment, string};
use regex::Regex;
use std::collections::HashSet;
use toml::{Table, Value};

struct Pattern {
    text: String,
    wildcard: Option<Regex>,
}

impl Pattern {
    fn parse(s: &str) -> Result<Self> {
        if s.trim() != s
            || s.bytes()
                .any(|b| !(b' '..=b'~').contains(&b) || b == b'\\' || b == b'?')
            || s.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(format!("unsafe FILEMAP pattern: {s}"));
        }
        let wildcard = if s.contains('*') {
            let mut parts = s.chars().peekable();
            let mut expression = String::from(r"\A");
            while let Some(ch) = parts.next() {
                if ch != '*' {
                    expression.push_str(&regex::escape(&ch.to_string()));
                } else if parts.next_if_eq(&'*').is_none() {
                    expression.push_str("[^/]*");
                } else if parts.next_if_eq(&'/').is_some() {
                    expression.push_str("(?:.*/)?");
                } else {
                    expression.push_str(".*");
                }
            }
            expression.push_str(r"\z");
            Some(Regex::new(&expression).map_err(|e| e.to_string())?)
        } else {
            None
        };
        Ok(Self {
            text: s.into(),
            wildcard,
        })
    }
    fn matches(&self, s: &str) -> bool {
        match &self.wildcard {
            Some(re) => re.is_match(s),
            None => self.text == s,
        }
    }
}

pub(super) struct Entry {
    pub row: ProducerEntry,
    pub artifact: String,
    pub link: bool,
    pattern: Pattern,
    exclusions: Vec<Pattern>,
}
impl Entry {
    pub fn matches(&self, path: &str) -> bool {
        self.pattern.matches(path) && !self.exclusions.iter().any(|p| p.matches(path))
    }
}

fn literal(path: &str) -> bool {
    path.split('/').all(|p| !matches!(p, "" | "." | ".."))
        && !path.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '\\' | '*' | '?' | '[' | ']' | ':')
        })
}

fn validate_link(table: &Table, location: &str) -> Result<()> {
    let bad = || {
        invalid(
            location,
            "symlink requires a literal committed-source path and exactly target and kind (file or directory)",
        )
    };
    let link_fields = table["symlink"]
        .as_table()
        .filter(|link_fields| link_fields.len() == 2)
        .ok_or_else(bad)?;
    let target = link_fields
        .get("target")
        .and_then(Value::as_str)
        .ok_or_else(bad)?;
    let kind = link_fields
        .get("kind")
        .and_then(Value::as_str)
        .filter(|s| matches!(*s, "file" | "directory"))
        .ok_or_else(bad)?;
    let path = table["pattern"]
        .as_str()
        .filter(|p| literal(p))
        .ok_or_else(bad)?;
    if table["runtime_disposition"].as_str() != Some("committed-source") {
        return Err(bad());
    }
    let mut parts: Vec<_> = path.split('/').collect();
    parts.pop();
    let mut descending = false;
    for part in target.split('/') {
        if part == ".." && !descending && !parts.is_empty() {
            parts.pop();
        } else if literal(part) {
            parts.push(part);
            descending = true;
        } else {
            return Err(invalid(
                location,
                "symlink target must be a canonical relative path within the repository",
            ));
        }
    }
    if parts.is_empty() {
        return Err(invalid(
            location,
            "symlink cannot target the repository root",
        ));
    }
    let resolved = parts.join("/");
    let reserved = |p: &str| {
        p.split('/')
            .any(|s| s.eq_ignore_ascii_case(".git") || s.eq_ignore_ascii_case(".lake"))
            || p == super::ROOT
            || p.strip_prefix("Meta/").is_some_and(fragment)
    };
    let below = |p: &str, dir: &str| {
        p.strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
    };
    if reserved(path)
        || reserved(&resolved)
        || below(super::ROOT, path)
        || resolved == path
        || below(&resolved, path)
        || (kind == "directory" && below(path, &resolved))
    {
        return Err(invalid(
            location,
            "symlink cannot alias Git/cache state, FILEMAP, itself or an ancestor directory",
        ));
    }
    Ok(())
}

fn actors<'a>(table: &'a Table, key: &str, location: &str) -> Result<Vec<&'a str>> {
    let a = table[key]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(|| invalid(location, format!("{key} must be a non-empty string array")))?;
    let mut values = Vec::new();
    let mut unique = HashSet::new();
    for (index, v) in a.iter().enumerate() {
        let s = v
            .as_str()
            .ok_or_else(|| invalid(location, format!("{key} must contain only strings")))?;
        canonical_name(s, &format!("{location}:{key}[{index}]"))?;
        values.push(s);
        unique.insert(s.to_ascii_lowercase());
    }
    if unique.len() != values.len() || values.windows(2).any(|p| p[0] > p[1]) {
        return Err(invalid(
            location,
            format!("{key} must be unique (without case collisions) and ordinally sorted"),
        ));
    }
    Ok(values)
}

fn exclusions(table: &Table, location: &str) -> Result<Vec<Pattern>> {
    let Some(raw) = table.get("exclude") else {
        return Ok(Vec::new());
    };
    let names = raw
        .as_array()
        .and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid(location, "exclude must be a non-empty string array"))?;
    if names
        .windows(2)
        .any(|p| !p[0].encode_utf16().cmp(p[1].encode_utf16()).is_lt())
    {
        return Err(invalid(
            location,
            "exclude must be unique and ordinally sorted",
        ));
    }
    names.into_iter().map(Pattern::parse).collect()
}

pub(super) fn parse(table: &Table, location: &str) -> Result<Entry> {
    if !table.contains_key("admission_plane") {
        return Err(invalid(
            location,
            "FILEMAP-ADMISSION-PLANE-MISSING: admission_plane is required",
        ));
    }
    let get = |key: &str| table.get(key).and_then(Value::as_str);
    let generated = get("kind") == Some("generated");
    let local = get("runtime_disposition") == Some("run-local");
    let keyed = generated
        && get("artifact_id") == Some("none")
        && get("pattern").is_some_and(|s| s.contains('*'));
    let projected = (local && !keyed)
        || (generated
            && get("artifact_id").is_some_and(|s| s != "none")
            && get("runtime_disposition") == Some("committed-source"));
    let residence = table.contains_key("residence_violation");
    let mut required = vec![
        "pattern",
        "kind",
        "admission_plane",
        "produced_by",
        "consumed_by",
        "verified_by",
        "artifact_id",
        "runtime_disposition",
    ];
    if projected {
        required.extend(["mode", "history_requirement"]);
    } else if !local && residence {
        required.push("residence_violation");
    }
    for k in ["symlink", "digestion_source", "exclude"] {
        if table.contains_key(k) {
            required.push(k);
        }
    }
    keys(table, &required, location)?;
    if table
        .get("digestion_source")
        .is_some_and(|v| v.as_bool() != Some(true))
    {
        return Err(invalid(
            location,
            "digestion_source must be the canonical boolean true",
        ));
    }
    let link = table.contains_key("symlink");
    if link {
        validate_link(table, location)?;
    }
    let path = string(table, "pattern", location)?;
    let pattern = Pattern::parse(path)?;
    let kind = string(table, "kind", location)?;
    if !matches!(kind, "truth" | "program" | "data" | "generated" | "ledger") {
        return Err(invalid(
            location,
            "kind must be truth, program, data, generated, or ledger",
        ));
    }
    if !matches!(get("admission_plane"), Some("judge" | "content")) {
        return Err(invalid(
            location,
            "FILEMAP-ADMISSION-PLANE-INVALID: admission_plane must be judge or content",
        ));
    }
    let producer = string(table, "produced_by", location)?;
    canonical_name(producer, &format!("{location}:produced_by"))?;
    actors(table, "consumed_by", location)?;
    let verifiers = actors(table, "verified_by", location)?;
    if residence {
        if table["residence_violation"].as_bool() != Some(true) {
            return Err(invalid(
                location,
                "residence_violation must be the canonical boolean true",
            ));
        }
        if kind != "data" {
            return Err(invalid(
                location,
                "residence_violation is valid only for data entries",
            ));
        }
    }
    if generated && producer == "none" {
        return Err(invalid(
            location,
            "generated produced_by must name a producer",
        ));
    }
    if generated && !verifiers.contains(&producer) {
        return Err(invalid(
            location,
            "generated verified_by must include its producer",
        ));
    }
    let artifact = string(table, "artifact_id", location)?;
    canonical_name(artifact, &format!("{location}:artifact_id"))?;
    let disposition = string(table, "runtime_disposition", location)?;
    if !matches!(
        disposition,
        "committed-source" | "committed-ledger" | "run-local"
    ) {
        return Err(invalid(
            location,
            "runtime_disposition must be committed-source, committed-ledger, or run-local",
        ));
    }
    if projected {
        let mode = string(table, "mode", location)?;
        let history = string(table, "history_requirement", location)?;
        if !generated
            || artifact == "none"
            || mode.len() != 6
            || !mode.bytes().all(|b| matches!(b, b'0'..=b'7'))
            || history != "not-required"
        {
            return Err(invalid(
                location,
                "generated artifact projection fields are invalid",
            ));
        }
    }
    if disposition == "committed-ledger" && kind != "ledger" {
        return Err(invalid(
            location,
            "committed-ledger disposition requires ledger kind",
        ));
    }
    if kind == "ledger" && disposition != "committed-ledger" {
        return Err(invalid(
            location,
            "ledger kind requires committed-ledger disposition",
        ));
    }
    Ok(Entry {
        row: ProducerEntry {
            pattern: path.into(),
            produced_by: producer.into(),
            runtime_disposition: disposition.into(),
        },
        pattern,
        exclusions: exclusions(table, location)?,
        artifact: artifact.into(),
        link,
    })
}
