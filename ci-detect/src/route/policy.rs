use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::Path,
};

use regex::Regex;
use toml::{Table, Value};

use crate::selftest_namespace::FileMapGlob;

use super::{
    RouteResult,
    input::{Yaml, YamlInput, utf8, yaml},
    repository::{plain_ancestors, read_file, relative},
    semantic::{artifact_kind, camel, safe_segment},
};

pub(super) const FILEMAP: &str = "Meta/FILEMAP.toml";
const STRATA: [&str; 5] = ["S0", "S1", "S2", "S3", "S4"];

pub(super) struct Artifact {
    pub selectors: BTreeSet<String>,
    pub scopes: BTreeSet<String>,
}

pub(super) struct Link {
    pub target: String,
    pub resolved: String,
    pub directory: bool,
}

pub(super) struct Policy {
    pub domains: BTreeMap<String, &'static str>,
    pub artifacts: BTreeMap<String, Artifact>,
    pub links: BTreeMap<String, Link>,
    pub documents: Vec<String>,
}

impl Policy {
    pub(super) fn load(root: &Path) -> RouteResult<Self> {
        let base = document(root, FILEMAP)?;
        let mut expected = vec!["schema_version", "evidence", "residence_policy"];
        if base.contains_key("files") {
            expected.push("files");
        }
        if base.contains_key("include") {
            expected.push("include");
        }
        require_keys(&base, &expected, FILEMAP)?;
        if base.get("schema_version").and_then(Value::as_integer) != Some(6) {
            return Err(invalid(FILEMAP, "schema_version must be 6"));
        }
        let residence_location = "Meta/FILEMAP.toml:residence_policy";
        let residence = table(&base, "residence_policy", FILEMAP)?;
        require_keys(
            residence,
            &["case_id", "desired", "known_violation_count", "status"],
            residence_location,
        )?;
        name(residence, "case_id", residence_location, false)?;
        string(residence, "desired", residence_location)?;
        string(residence, "status", residence_location)?;
        if !residence
            .get("known_violation_count")
            .and_then(Value::as_integer)
            .is_some_and(|count| (0..=i64::from(i32::MAX)).contains(&count))
        {
            return Err(invalid(
                residence_location,
                "known_violation_count must be a non-negative 32-bit integer",
            ));
        }

        let mut entries = Entries::default();
        let mut documents = vec![FILEMAP.to_owned()];
        if base.contains_key("files") {
            entries.read(&base, FILEMAP)?;
        } else if !base.contains_key("include") {
            return Err(invalid(FILEMAP, "files or include must be present"));
        }
        if base.contains_key("include") {
            let includes = strings(&base, "include", FILEMAP)?;
            let fragment_name = Regex::new(r"\AFILEMAP(?:\.[a-z][a-z0-9]*)+\.toml\z").unwrap();
            if !includes.iter().all(|name| fragment_name.is_match(name)) {
                return Err(invalid(
                    FILEMAP,
                    "include must be a nonempty array of FILEMAP.<scope>.toml names; scope segments use lowercase letters and digits, separated by dots",
                ));
            }
            if !sorted(&includes) {
                return Err(invalid(
                    FILEMAP,
                    "include names must be unique and ordinally sorted",
                ));
            }
            for include in includes {
                let location = format!("Meta/{include}");
                let fragment = document(root, &location)?;
                if require_keys(&fragment, &["schema_version", "files"], &location).is_err()
                    || fragment.get("schema_version").and_then(Value::as_integer) != Some(6)
                {
                    return Err(invalid(
                        &location,
                        "included files require exactly schema_version = 6 and nonempty files tables; nested include, resources, and residence_policy are not allowed",
                    ));
                }
                entries.read(&fragment, &location)?;
                documents.push(location);
            }
        }
        for path in entries.links.keys() {
            if entries
                .patterns
                .iter()
                .filter(|(pattern, exclusions)| {
                    glob_matches(pattern, path)
                        && !exclusions
                            .iter()
                            .any(|exclusion| glob_matches(exclusion, path))
                })
                .count()
                != 1
            {
                return Err(invalid(
                    FILEMAP,
                    format!("symlink path {path} must match exactly one FILEMAP entry"),
                ));
            }
        }
        Ok(Self {
            artifacts: artifacts(&base)?,
            domains: domains(&read_file(root, "Meta/domains.yaml")?)?,
            links: entries.links,
            documents,
        })
    }
}

fn document(root: &Path, location: &str) -> RouteResult<Table> {
    plain_ancestors(root, location, &mut HashSet::new())?;
    let path = root.join(location);
    if path.symlink_metadata().is_ok_and(|meta| !meta.is_file()) {
        return Err(invalid(location, "FILEMAP sources must be regular files"));
    }
    let bytes = match read_file(root, location) {
        Err(_) if location != FILEMAP => {
            return Err(invalid(
                location,
                "included file is unavailable in this snapshot",
            ));
        }
        result => result?,
    };
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        return Err(invalid(location, "bytes contain a UTF-8 BOM"));
    }
    if !bytes.ends_with(b"\n") || bytes.contains(&b'\r') {
        return Err(invalid(
            location,
            "bytes must be strict UTF-8 without BOM/CR and end in LF",
        ));
    }
    let text = utf8(&bytes).map_err(|_| invalid(location, "bytes are not strict UTF-8"))?;
    toml::from_str(text).map_err(|error| invalid(location, format!("invalid TOML: {error}")))
}

fn domains(bytes: &[u8]) -> RouteResult<BTreeMap<String, &'static str>> {
    let root = yaml(utf8(bytes)?, YamlInput::Domains)?;
    let mut root = mapping(root, "domain vocabulary root")?;
    yaml_keys(&root, &["domains"], "domain vocabulary root")?;
    let fields = mapping(root.remove("domains").unwrap(), "domains")?;
    let mut domains = BTreeMap::new();
    let mut folded = BTreeSet::new();
    for (name, value) in fields {
        let location = format!("domain {name}");
        let mut entry = mapping(value, &location)?;
        yaml_keys(&entry, &["stratum", "definition"], &location)?;
        let stratum = scalar(
            entry.remove("stratum").unwrap(),
            &format!("{location} stratum"),
        )?;
        let definition = scalar(
            entry.remove("definition").unwrap(),
            &format!("{location} definition"),
        )?;
        let Some(stratum) = STRATA
            .into_iter()
            .find(|known| *known == stratum)
            .filter(|_| camel(&name) && !definition.trim().is_empty())
        else {
            return Err(format!("Invalid domain entry: {name}."));
        };
        if !folded.insert(name.to_ascii_lowercase()) {
            return Err(format!("Duplicate or case-colliding domain: {name}."));
        }
        if definition.trim() != definition
            || definition.contains(['\r', '\n', ':', '#'])
            || matches!(definition.as_str(), "null" | "~" | "[]")
        {
            return Err(format!(
                "Domain {name} definition is not a canonical plain scalar."
            ));
        }
        domains.insert(name, stratum);
    }
    if domains.is_empty() {
        return Err("Domain vocabulary must not be empty.".into());
    }
    Ok(domains)
}

fn scalar(value: Yaml, location: &str) -> RouteResult<String> {
    match value {
        Yaml::Scalar(value) => Ok(value),
        _ => Err(format!("{location} must be a scalar.")),
    }
}

fn mapping(value: Yaml, location: &str) -> RouteResult<BTreeMap<String, Yaml>> {
    let Yaml::Map(fields) = value else {
        return Err(format!("{location} must be a mapping."));
    };
    let mut output = BTreeMap::new();
    for (key, value) in fields {
        let key = scalar(key, &format!("{location} key"))?;
        if key == "<<" {
            return Err(format!("YAML merge key is forbidden at {location}."));
        }
        if output.contains_key(&key) {
            return Err(format!("Duplicate key {key} at {location}."));
        }
        output.insert(key, value);
    }
    Ok(output)
}

fn yaml_keys(
    fields: &BTreeMap<String, Yaml>,
    expected: &[&str],
    location: &str,
) -> RouteResult<()> {
    let difference = key_difference(fields.keys().map(String::as_str), expected);
    difference.map_or(Ok(()), |(unknown, missing)| {
        Err(format!(
            "{location} has unknown keys [{unknown}] or missing keys [{missing}]."
        ))
    })
}

fn artifacts(base: &Table) -> RouteResult<BTreeMap<String, Artifact>> {
    let evidence = table(base, "evidence", FILEMAP)?;
    require_keys(evidence, &["artifact_kinds"], "Meta/FILEMAP.toml:evidence")?;
    let kinds = table(evidence, "artifact_kinds", FILEMAP)?;
    if kinds.is_empty() {
        return Err(invalid(
            FILEMAP,
            "evidence.artifact_kinds must be a non-empty table",
        ));
    }
    let mut artifacts = BTreeMap::new();
    for (name, value) in kinds {
        if !artifact_kind(name) {
            return Err(invalid(
                FILEMAP,
                format!("invalid, duplicate, or case-colliding artifact kind: {name}"),
            ));
        }
        let fields = value
            .as_table()
            .ok_or_else(|| invalid(FILEMAP, format!("artifact kind {name} must be a table")))?;
        require_keys(
            fields,
            &["profile", "selectors", "path_selectors"],
            &format!("{FILEMAP}:{name}"),
        )?;
        if !matches!(
            string(fields, "profile", FILEMAP)?,
            "opaque-text" | "structured-json" | "structured-yaml"
        ) {
            return Err(invalid(
                FILEMAP,
                format!("unknown Evidence profile for {name}"),
            ));
        }
        let selectors = evidence_list(fields, "selectors", safe_segment)?;
        let scopes = evidence_list(fields, "path_selectors", |value| {
            matches!(
                value,
                "experiments" | "formal" | "kernels" | "special" | "values"
            )
        })?;
        artifacts.insert(name.clone(), Artifact { selectors, scopes });
    }
    Ok(artifacts)
}

fn evidence_list(
    fields: &Table,
    key: &str,
    valid: impl Fn(&str) -> bool,
) -> RouteResult<BTreeSet<String>> {
    let mut folded = BTreeSet::new();
    strings(fields, key, FILEMAP)?
        .into_iter()
        .map(|value| {
            if !valid(value) || !folded.insert(value.to_ascii_lowercase()) {
                return Err(invalid(
                    FILEMAP,
                    format!("invalid, duplicate, or case-colliding {key} value: {value}"),
                ));
            }
            Ok(value.to_owned())
        })
        .collect()
}

#[derive(Default)]
struct Entries {
    patterns: BTreeMap<String, Vec<String>>,
    ids: BTreeSet<String>,
    links: BTreeMap<String, Link>,
}

impl Entries {
    fn read(&mut self, doc: &Table, location: &str) -> RouteResult<()> {
        let entries = doc
            .get("files")
            .and_then(Value::as_array)
            .filter(|values| !values.is_empty())
            .ok_or_else(|| {
                invalid(
                    location,
                    "files must be a non-empty array containing only tables",
                )
            })?;
        let mut previous = None;
        for (index, entry) in entries.iter().enumerate() {
            let at = format!("{location}:files[{index}]");
            let entry = entry.as_table().ok_or_else(|| {
                invalid(location, "files must be an array containing only tables")
            })?;
            let pattern = string(entry, "pattern", &at)?;
            FileMapGlob::validate(pattern)?;
            if previous.is_some_and(|before| before >= pattern) {
                return Err(invalid(
                    location,
                    "file patterns must be unique and ordinally sorted",
                ));
            }
            previous = Some(pattern);
            if self.patterns.contains_key(pattern) {
                return Err(invalid(
                    FILEMAP,
                    "file patterns must be unique and ordinally sorted across all included files",
                ));
            }

            let (kind, id, disposition) = entry_fields(entry, &at, pattern)?;
            if id != "none" && !self.ids.insert(id.to_ascii_lowercase()) {
                return Err(invalid(
                    FILEMAP,
                    "artifact_id values other than none must be unique",
                ));
            }
            let exclusions = if entry.contains_key("exclude") {
                let values = strings(entry, "exclude", &at)?;
                if !sorted(&values) {
                    return Err(invalid(&at, "exclude must be unique and ordinally sorted"));
                }
                values
                    .into_iter()
                    .map(|value| {
                        FileMapGlob::validate(value)?;
                        Ok(value.to_owned())
                    })
                    .collect::<RouteResult<Vec<_>>>()?
            } else {
                Vec::new()
            };
            self.patterns.insert(pattern.to_owned(), exclusions);
            if entry.contains_key("symlink") {
                let link = parse_link(entry, &at, pattern, disposition)?;
                self.links.insert(pattern.to_owned(), link);
            }
            if entry.contains_key("residence_violation") && kind != "data" {
                return Err(invalid(
                    &at,
                    "residence_violation is valid only for data entries",
                ));
            }
        }
        Ok(())
    }
}

fn entry_fields<'a>(
    entry: &'a Table,
    location: &str,
    pattern: &str,
) -> RouteResult<(&'a str, &'a str, &'a str)> {
    if !entry.contains_key("admission_plane") {
        return Err(invalid(
            location,
            "FILEMAP-ADMISSION-PLANE-MISSING: admission_plane is required",
        ));
    }
    let mut expected = vec![
        "admission_plane",
        "artifact_id",
        "consumed_by",
        "kind",
        "pattern",
        "produced_by",
        "runtime_disposition",
        "verified_by",
    ];
    let kind = string(entry, "kind", location)?;
    let id = name(entry, "artifact_id", location, true)?;
    let disposition = string(entry, "runtime_disposition", location)?;
    let data_keyed_run_local =
        kind == "generated" && id == "none" && disposition == "run-local" && pattern.contains('*');
    let projection = disposition == "run-local" && !data_keyed_run_local
        || kind == "generated" && id != "none" && disposition == "committed-source";
    if projection {
        expected.extend(["mode", "history_requirement"]);
    } else if !data_keyed_run_local && entry.contains_key("residence_violation") {
        expected.push("residence_violation");
    }
    for field in ["symlink", "digestion_source", "exclude"] {
        if entry.contains_key(field) {
            expected.push(field);
        }
    }
    require_keys(entry, &expected, location)?;
    for field in ["digestion_source", "residence_violation"] {
        if entry
            .get(field)
            .is_some_and(|value| value.as_bool() != Some(true))
        {
            return Err(invalid(
                location,
                format!("{field} must be the canonical boolean true"),
            ));
        }
    }
    if !matches!(kind, "truth" | "program" | "data" | "generated" | "ledger") {
        return Err(invalid(
            location,
            "kind must be truth, program, data, generated, or ledger",
        ));
    }
    if !matches!(entry["admission_plane"].as_str(), Some("judge" | "content")) {
        return Err(invalid(
            location,
            "FILEMAP-ADMISSION-PLANE-INVALID: admission_plane must be judge or content",
        ));
    }
    let produced = name(entry, "produced_by", location, true)?;
    names(entry, "consumed_by", location)?;
    let verified = names(entry, "verified_by", location)?;
    if kind == "generated" {
        if produced == "none" {
            return Err(invalid(
                location,
                "generated produced_by must name a producer",
            ));
        }
        if !verified.contains(&produced) {
            return Err(invalid(
                location,
                "generated verified_by must include its producer",
            ));
        }
    }
    if !matches!(
        disposition,
        "committed-source" | "committed-ledger" | "run-local"
    ) {
        return Err(invalid(
            location,
            "runtime_disposition must be committed-source, committed-ledger, or run-local",
        ));
    }
    if projection {
        let mode = string(entry, "mode", location)?;
        let history = string(entry, "history_requirement", location)?;
        if kind != "generated"
            || id == "none"
            || mode.len() != 6
            || !mode.bytes().all(|byte| (b'0'..=b'7').contains(&byte))
            || history != "not-required"
        {
            return Err(invalid(
                location,
                "generated artifact projection fields are invalid",
            ));
        }
    }
    if (kind == "ledger") != (disposition == "committed-ledger") {
        let message = if kind == "ledger" {
            "ledger kind requires committed-ledger disposition"
        } else {
            "committed-ledger disposition requires ledger kind"
        };
        return Err(invalid(location, message));
    }
    Ok((kind, id, disposition))
}

fn glob_matches(pattern: &str, path: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == path,
        Some((prefix, _)) => {
            path.starts_with(prefix)
                && FileMapGlob::compile(pattern).is_ok_and(|glob| glob.matches(path))
        }
    }
}

fn parse_link(entry: &Table, location: &str, path: &str, disposition: &str) -> RouteResult<Link> {
    let literal = |name: &str| {
        relative(name)
            && !name
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace() || "*?[]:".contains(ch))
    };
    let malformed = || {
        invalid(
            location,
            "symlink requires a literal committed-source path and exactly target and kind (file or directory)",
        )
    };
    let link = entry
        .get("symlink")
        .and_then(Value::as_table)
        .filter(|link| link.len() == 2)
        .filter(|_| literal(path) && disposition == "committed-source")
        .ok_or_else(malformed)?;
    let target = link
        .get("target")
        .and_then(Value::as_str)
        .ok_or_else(malformed)?;
    let kind = link
        .get("kind")
        .and_then(Value::as_str)
        .filter(|kind| matches!(*kind, "file" | "directory"))
        .ok_or_else(malformed)?;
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
    let reserved = |path: &str| {
        path.split('/')
            .any(|part| part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case(".lake"))
            || path == FILEMAP
            || path.starts_with("Meta/FILEMAP.") && path.ends_with(".toml")
    };
    if reserved(path)
        || reserved(&resolved)
        || below(FILEMAP, path)
        || resolved == path
        || below(&resolved, path)
        || kind == "directory" && below(path, &resolved)
    {
        return Err(invalid(
            location,
            "symlink cannot alias Git/cache state, FILEMAP, itself or an ancestor directory",
        ));
    }
    Ok(Link {
        target: target.into(),
        resolved,
        directory: kind == "directory",
    })
}

pub(super) fn below(path: &str, directory: &str) -> bool {
    path.strip_prefix(directory)
        .is_some_and(|tail| tail.starts_with('/'))
}

fn invalid(location: &str, message: impl std::fmt::Display) -> String {
    format!("Invalid FILEMAP at {location}: {message}.")
}

fn key_difference<'a>(
    keys: impl Iterator<Item = &'a str>,
    expected: &[&str],
) -> Option<(String, String)> {
    let keys: BTreeSet<_> = keys.collect();
    let expected: BTreeSet<_> = expected.iter().copied().collect();
    (keys != expected).then(|| {
        (
            keys.difference(&expected)
                .copied()
                .collect::<Vec<_>>()
                .join(", "),
            expected
                .difference(&keys)
                .copied()
                .collect::<Vec<_>>()
                .join(", "),
        )
    })
}

fn require_keys(table: &Table, expected: &[&str], location: &str) -> RouteResult<()> {
    key_difference(table.keys().map(String::as_str), expected).map_or(
        Ok(()),
        |(unknown, missing)| {
            Err(invalid(
                location,
                format!("unknown keys [{unknown}] or missing keys [{missing}]"),
            ))
        },
    )
}

fn table<'a>(value: &'a Table, key: &str, location: &str) -> RouteResult<&'a Table> {
    value
        .get(key)
        .and_then(Value::as_table)
        .ok_or_else(|| invalid(location, format!("{key} must be a table")))
}

fn string<'a>(table: &'a Table, key: &str, location: &str) -> RouteResult<&'a str> {
    table
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty() && text.trim() == *text)
        .ok_or_else(|| {
            invalid(
                location,
                format!("{key} must be a non-empty canonical string"),
            )
        })
}

fn strings<'a>(table: &'a Table, key: &str, location: &str) -> RouteResult<Vec<&'a str>> {
    table
        .get(key)
        .and_then(Value::as_array)
        .filter(|values| !values.is_empty())
        .and_then(|values| values.iter().map(Value::as_str).collect())
        .ok_or_else(|| invalid(location, format!("{key} must be a non-empty string array")))
}

fn name<'a>(table: &'a Table, key: &str, location: &str, allow_none: bool) -> RouteResult<&'a str> {
    let value = string(table, key, location)?;
    if allow_none && value == "none" || valid_name(value) {
        return Ok(value);
    }
    Err(invalid(
        location,
        "value is not a canonical program/check name",
    ))
}

fn valid_name(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte))
}

fn names<'a>(table: &'a Table, key: &str, location: &str) -> RouteResult<Vec<&'a str>> {
    let values = strings(table, key, location)?;
    let mut folded = BTreeSet::new();
    if values.iter().any(|value| !valid_name(value)) {
        return Err(invalid(
            location,
            "value is not a canonical program/check name",
        ));
    }
    if !sorted(&values)
        || values
            .iter()
            .any(|value| !folded.insert(value.to_ascii_lowercase()))
    {
        return Err(invalid(
            location,
            format!("{key} must be unique (without case collisions) and ordinally sorted"),
        ));
    }
    Ok(values)
}

fn sorted(values: &[&str]) -> bool {
    values.windows(2).all(|pair| pair[0] < pair[1])
}
