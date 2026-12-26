//! Resolve declarations from the current snapshot, never from an alias or a catalog.
use crate::{
    Failure, Result,
    policy::{self, Link, Part},
    projection::{ancestors, reject},
};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use toml::Value;

const MAP: &str = "Meta/FILEMAP.toml";
const INVALID_LINK: &str = "symlink requires a literal committed-source path and exactly target and kind (file or directory)";
const BAD_TARGET: &str = "symlink target must be a canonical relative path within the repository";
const DIRECTORY: &str =
    "target directory must contain plain files, all present in the same snapshot";
const BAD_FILES: &str = "files must be an array containing only tables";
const BAD_INCLUDE: &str = "include must be a nonempty array of FILEMAP.<scope>.toml names; scope segments use lowercase letters and digits, separated by dots";

fn fragment(name: &str) -> bool {
    name.strip_prefix("FILEMAP.")
        .and_then(|s| s.strip_suffix(".toml"))
        .is_some_and(|body| {
            body.split('.').all(|part| {
                part.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        })
}

pub(super) fn document(path: &str) -> bool {
    path == MAP || path.strip_prefix("Meta/").is_some_and(fragment)
}
fn invalid(location: &str, detail: &str) -> Failure {
    Failure::invalid(format!(
        "non-regular repository entry: Invalid FILEMAP at {location}: {detail}."
    ))
}

fn parse(path: &str, bytes: &[u8]) -> Result<Value> {
    if bytes.starts_with(b"\xef\xbb\xbf") {
        return Err(invalid(path, "bytes contain a UTF-8 BOM"));
    }
    if !bytes.ends_with(b"\n") || bytes.contains(&b'\r') {
        return Err(invalid(
            path,
            "bytes must be strict UTF-8 without BOM/CR and end in LF",
        ));
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| invalid(path, "bytes are not strict UTF-8"))?;
    toml::from_str(text).map_err(|e| invalid(path, &format!("invalid TOML: {}", e.message())))
}

fn tables<'a>(path: &str, doc: &'a Value) -> Result<&'a [Value]> {
    let files = doc
        .get("files")
        .and_then(Value::as_array)
        .filter(|a| a.iter().all(Value::is_table))
        .ok_or_else(|| invalid(path, BAD_FILES))?;
    if files.is_empty() {
        return Err(invalid(path, "files must contain at least one entry"));
    }
    Ok(files)
}

fn strings<'a>(value: &'a Value, path: &str, invalid_array: &str) -> Result<Vec<&'a str>> {
    value
        .as_array()
        .filter(|a| !a.is_empty())
        .and_then(|a| a.iter().map(Value::as_str).collect())
        .ok_or_else(|| invalid(path, invalid_array))
}

fn documents(docs: &HashMap<&str, Vec<u8>>) -> Result<Vec<(String, Value)>> {
    let bytes = docs
        .get(MAP)
        .ok_or_else(|| reject(MAP, "a plain FILEMAP must be present in the same snapshot"))?;
    let root = parse(MAP, bytes)?;
    let version = root
        .get("schema_version")
        .and_then(Value::as_integer)
        .filter(|v| (2..=6).contains(v))
        .ok_or_else(|| invalid(MAP, "root schema_version must be 2, 3, 4, 5 or 6"))?;
    let mut result = Vec::new();
    if let Some(include) = root.get("include") {
        let names = strings(include, MAP, BAD_INCLUDE)?;
        if !names.iter().all(|s| fragment(s)) {
            return Err(invalid(MAP, BAD_INCLUDE));
        }
        if !names.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(invalid(
                MAP,
                "include names must be unique and ordinally sorted",
            ));
        }
        for name in names {
            let path = format!("Meta/{name}");
            let bytes = docs.get(path.as_str()).ok_or_else(|| {
                invalid(
                    &path,
                    "a plain included FILEMAP must be present in the same snapshot",
                )
            })?;
            let child = parse(&path, bytes)?;
            if child
                .as_table()
                .is_none_or(|t| t.len() != 2 || !t.contains_key("files"))
                || child.get("schema_version").and_then(Value::as_integer) != Some(version)
            {
                return Err(invalid(
                    &path,
                    &format!(
                        "included files require exactly schema_version = {version} and nonempty files tables; nested include, resources, and residence_policy are not allowed"
                    ),
                ));
            }
            tables(&path, &child)?;
            result.push((path, child));
        }
    }
    result.insert(0, (MAP.into(), root));
    Ok(result)
}

fn literal(path: &str) -> bool {
    policy::repository_path(&path.encode_utf16().collect::<Vec<_>>())
        && !path.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '*' | '?' | '[' | ']' | ':')
        })
}

fn reserved(path: &str) -> bool {
    path.split('/')
        .any(|s| s.eq_ignore_ascii_case(".git") || s.eq_ignore_ascii_case(".lake"))
}

fn under(path: &str, prefix: &str) -> bool {
    policy::declared(path.as_bytes(), prefix.as_bytes())
}

struct Declaration<'a> {
    path: &'a str,
    target: &'a str,
    directory: bool,
    resolved: String,
}

fn declaration<'a>(loc: &str, file: &'a Value, link: &'a Value) -> Result<Declaration<'a>> {
    let bad = || invalid(loc, INVALID_LINK);
    let path = file
        .get("pattern")
        .and_then(Value::as_str)
        .filter(|p| literal(p))
        .ok_or_else(bad)?;
    if file.get("runtime_disposition").and_then(Value::as_str) != Some("committed-source")
        || link.as_table().is_none_or(|t| t.len() != 2)
    {
        return Err(bad());
    }
    let directory = match link.get("kind").and_then(Value::as_str) {
        Some("file") => false,
        Some("directory") => true,
        _ => return Err(bad()),
    };
    let target = link.get("target").and_then(Value::as_str).ok_or_else(bad)?;
    let mut parts: Vec<_> = path.split('/').collect();
    parts.pop();
    let mut descending = false;
    for part in target.split('/') {
        match policy::resolve(part == "..", descending, parts.len(), literal(part)) {
            Part::Ascend => {
                parts.pop();
            }
            Part::Descend => {
                descending = true;
                parts.push(part);
            }
            Part::Reject => return Err(invalid(loc, BAD_TARGET)),
        }
    }
    if parts.is_empty() {
        return Err(invalid(loc, "symlink cannot target the repository root"));
    }
    let resolved = parts.join("/");
    if !policy::valid_declaration(
        reserved(path) || reserved(&resolved),
        document(path) || document(&resolved) || under(MAP, path),
        resolved == path,
        under(&resolved, path),
        directory,
        under(path, &resolved),
    ) {
        return Err(invalid(
            loc,
            "symlink cannot alias Git/cache state, FILEMAP, itself or an ancestor directory",
        ));
    }
    Ok(Declaration {
        path,
        target,
        directory,
        resolved,
    })
}

// FILEMAP treats brackets as literals. Only *, ** and **/ have glob semantics.
fn pattern(text: &str) -> Result<Regex> {
    if text.trim() != text
        || !text.bytes().all(|b| (32..=126).contains(&b))
        || text.contains('?')
        || !policy::repository_path(&text.encode_utf16().collect::<Vec<_>>())
    {
        return Err(Failure::invalid(format!(
            "non-regular repository entry: unsafe FILEMAP pattern: {text}"
        )));
    }
    let mut suffix = text;
    let mut expression = String::from(r"\A");
    while let Some((exact, rest)) = suffix.split_once('*') {
        expression.push_str(&regex::escape(exact));
        if let Some(next) = rest.strip_prefix("*/") {
            expression.push_str("(?:.*/)?");
            suffix = next;
        } else if let Some(next) = rest.strip_prefix('*') {
            expression.push_str(".*");
            suffix = next;
        } else {
            expression.push_str("[^/]*");
            suffix = rest;
        }
    }
    expression.push_str(&regex::escape(suffix));
    expression.push_str(r"\z");
    Regex::new(&expression).map_err(|e| invalid(MAP, &e.to_string()))
}

fn declarations(docs: &[(String, Value)]) -> Result<Vec<Declaration<'_>>> {
    let mut files = Vec::new();
    let mut declared = Vec::new();
    for (path, doc) in docs {
        if doc.get("files").is_none() && doc.get("include").is_some() {
            continue;
        }
        for (i, file) in tables(path, doc)?.iter().enumerate() {
            let location = format!("{path}:files[{i}]");
            if let Some(link) = file.get("symlink") {
                declared.push(declaration(&location, file, link)?);
            }
            files.push((location, file));
        }
    }
    let mut counts = vec![0; declared.len()];
    for (loc, file) in files {
        let include = pattern(
            file.get("pattern")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(&loc, "file pattern must be a string"))?,
        )?;
        let mut exclusions = Vec::new();
        if let Some(value) = file.get("exclude") {
            let names = strings(value, &loc, "exclude must be a non-empty string array")?;
            if !names
                .windows(2)
                .all(|p| p[0].encode_utf16().cmp(p[1].encode_utf16()).is_lt())
            {
                return Err(invalid(&loc, "exclude must be unique and ordinally sorted"));
            }
            for name in names {
                exclusions.push(pattern(name)?);
            }
        }
        for (link, count) in declared.iter().zip(&mut counts) {
            if policy::matches_entry(
                include.is_match(link.path),
                exclusions.iter().any(|e| e.is_match(link.path)),
            ) {
                *count += 1;
            }
        }
    }
    for (link, count) in declared.iter().zip(counts) {
        if !policy::unique_coverage(count) {
            return Err(invalid(
                MAP,
                &format!(
                    "symlink path {} must match exactly one FILEMAP entry",
                    link.path
                ),
            ));
        }
    }
    Ok(declared)
}

pub(super) fn validate(
    base: &Path,
    names: &[String],
    effective: &HashSet<&str>,
    aliases: &[(&str, String)],
    docs: &HashMap<&str, Vec<u8>>,
    inspected: &mut HashSet<String>,
) -> Result<()> {
    if aliases.is_empty() {
        return Ok(());
    }
    let documents = documents(docs)?;
    let declarations = declarations(&documents)?;
    let linked: HashSet<_> = aliases.iter().map(|(p, _)| *p).collect();
    for (name, raw) in aliases {
        // Coverage includes excludes. The live link still requires a single literal declaration.
        let mut matching = declarations.iter().filter(|d| d.path == *name);
        let declared = matching.next();
        let duplicate = matching.next().is_some();
        let exact = declared.is_some_and(|d| policy::equal(d.target.as_bytes(), raw.as_bytes()));
        let mut chain = false;
        let mut directory = false;
        let mut target = false;
        let mut members = false;
        let mut invalid = false;
        if let Some(d) = declared.filter(|_| !duplicate && exact) {
            let path = d.resolved.as_str();
            directory = d.directory;
            chain = linked.iter().any(|p| *p == path || under(path, p));
            target = effective.contains(path);
            if directory && !chain {
                for member in names.iter().filter(|s| under(s, path)) {
                    if !effective.contains(member.as_str()) {
                        ancestors(base, member, inspected)?;
                        if !base
                            .join(member)
                            .try_exists()
                            .map_err(|e| Failure::io(&base.join(member), e))?
                            && !base.join(member).is_symlink()
                        {
                            continue;
                        }
                        invalid = true;
                    }
                    members = true;
                    invalid |= linked.contains(member.as_str());
                }
            }
        }
        match policy::link(duplicate, exact, chain, directory, target, members, invalid) {
            Link::Duplicate => {
                return Err(Failure::invalid(
                    "Sequence contains more than one matching element",
                ));
            }
            Link::Mismatch => {
                return Err(reject(
                    name,
                    "symlink target must exactly match its FILEMAP declaration",
                ));
            }
            Link::Chain => {
                return Err(reject(
                    name,
                    "symlink target must have no symlink ancestors or chains",
                ));
            }
            Link::File => {
                return Err(reject(
                    name,
                    "plain target file must be present in the same snapshot",
                ));
            }
            Link::Directory => return Err(reject(name, DIRECTORY)),
            Link::Accept => {}
        }
    }
    Ok(())
}
