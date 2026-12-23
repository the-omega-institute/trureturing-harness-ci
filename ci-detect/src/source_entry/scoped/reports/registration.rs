//! Dependency registrations extend the module lookup table, not the report roots.
use super::Result;
use crate::{
    admission_plane::Pattern,
    policy::lean_plan::{Registration, dependency_registration},
    source_entry::materials,
};
use indexmap::IndexMap;
use serde_json::value::RawValue;
use std::collections::HashSet;

const MANIFEST: &str = crate::report_sources::REGISTRATIONS[3];
const PATH_SET: &str = "StrataLint.Engine.LeanReportDependencySources+PathSet";
const INCLUDE: &str = "StrataLint.Engine.LeanReportDependencySources+Include";

#[derive(Default)]
struct PathSet {
    include: Option<Vec<Option<Include>>>,
    exclude: Option<Vec<Option<String>>>,
}

#[derive(Default)]
struct Include {
    pattern: Option<String>,
    optional: bool,
}

fn invalid(detail: String) -> String {
    format!("invalid {MANIFEST} dependency_sources: {detail}")
}

pub(super) fn select(files: &IndexMap<&str, Option<&[u8]>>) -> Result<HashSet<String>> {
    let mut selected = HashSet::new();
    let Some(bytes) = files.get(MANIFEST) else {
        return Ok(selected);
    };
    let text = std::str::from_utf8(bytes.unwrap_or_default())
        .map_err(|_| format!("Repository file must be strict UTF-8: {MANIFEST}."))?;
    let Some(set) = read(text).map_err(invalid)? else {
        return Ok(selected);
    };
    let (Some(includes), Some(excludes)) = (set.include, set.exclude) else {
        return Err("invalid dependency_sources path set".into());
    };
    // Deserialize the entire set first. Glob errors are evaluated later, in
    // exclusion order followed by one include and its matches at a time.
    let glob = |p: &str| Pattern::parse(p, true).map_err(invalid);
    let exclude = excludes
        .iter()
        .map(|p| glob(p.as_deref().unwrap_or_default()))
        .collect::<Result<Vec<_>>>()?;
    for include in includes {
        let include = include.ok_or("invalid dependency_sources include")?;
        let pattern = include.pattern.as_deref().unwrap_or_default();
        let matcher = glob(pattern)?;
        let matches: Vec<_> = files
            .keys()
            .copied()
            .filter(|path| matcher.matches(path) && !exclude.iter().any(|e| e.matches(path)))
            .collect();
        // Inventory-only entries have RawBytes = [] and ContentWasRead =
        // false. The scope checks ContentWasRead when visiting the path.
        let lean: Vec<_> = matches.iter().map(|path| path.ends_with(".lean")).collect();
        match dependency_registration(include.optional, &lean) {
            Registration::EmptyRequired => {
                return Err(format!(
                    "required dependency_sources registration has no files: {pattern}"
                ));
            }
            Registration::Invalid(index) => {
                let path = matches.get(index).ok_or(super::INVALID)?;
                return Err(format!(
                    "dependency_sources must contain readable Lean source: {path}"
                ));
            }
            Registration::Accepted => selected.extend(matches.into_iter().map(str::to_owned)),
        }
    }
    Ok(selected)
}

// JsonSerializer.Deserialize<JsonElement> rejects duplicate keys throughout
// the document, including objects unrelated to dependency_sources.
fn check_names(raw: &RawValue, document: &str) -> Result<()> {
    match raw.get().as_bytes()[0] {
        b'{' => {
            let fields: materials::Members<'_, &RawValue> =
                serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
            let mut seen = HashSet::new();
            for (key, value) in fields.0 {
                let name = materials::document_string(key.get().as_bytes())
                    .map_err(|_| {
                        let line = document.bytes().filter(|&b| b == b'\n').count();
                        let column = document.rsplit('\n').next().unwrap_or_default().len();
                        format!("The JSON value could not be converted to System.Text.Json.JsonElement. Path: $ | LineNumber: {line} | BytePositionInLine: {column}.")
                    })?
                    .ok_or("invalid JSON property name")?;
                if seen.contains(&name) {
                    let units: Vec<_> = name.encode_utf16().collect();
                    let label = if units.len() > 15 {
                        format!("{}...", String::from_utf16_lossy(&units[..15]))
                    } else {
                        name
                    };
                    return Err(format!(
                        "Duplicate property '{label}' encountered during deserialization."
                    ));
                }
                seen.insert(name);
                check_names(value, document)?;
            }
        }
        b'[' => {
            let items: Vec<&RawValue> =
                serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
            for item in items {
                check_names(item, document)?;
            }
        }
        _ => {}
    }
    Ok(())
}

// Both records have required constructor parameters. Check each value at
// its position in the object, then diagnose missing members at the end.
fn record(
    text: &str,
    raw: &RawValue,
    kind: &str,
    path: &str,
    keys: [&str; 2],
    mut field: impl FnMut(&str, &RawValue) -> Result<()>,
) -> Result<()> {
    let members: materials::Members = serde_json::from_str(raw.get())
        .map_err(|_| materials::conversion(text, raw, kind, path))?;
    let mut missing = keys.to_vec();
    for (key, value) in members.0 {
        if !keys.contains(&key.as_str()) {
            return Err(format!(
                "The JSON property '{key}' could not be mapped to any .NET member contained in type '{kind}'."
            ));
        }
        missing.retain(|&k| k != key);
        field(&key, value)?;
    }
    if !missing.is_empty() {
        let names = missing.join("', '");
        return Err(format!(
            "JSON deserialization for type '{kind}' was missing required properties including: '{names}'."
        ));
    }
    Ok(())
}

fn include(text: &str, raw: &RawValue, index: usize) -> Result<Option<Include>> {
    if raw.get() == "null" {
        return Ok(None);
    }
    let mut row = Include::default();
    let path = format!("$.include[{index}]");
    record(
        text,
        raw,
        INCLUDE,
        &path,
        ["pattern", "optional"],
        |key, value| {
            let error = || materials::conversion(text, value, INCLUDE, &format!("{path}.{key}"));
            if key == "pattern" {
                row.pattern =
                    materials::document_string(value.get().as_bytes()).map_err(|_| error())?;
            } else {
                row.optional = serde_json::from_str(value.get()).map_err(|_| error())?;
            }
            Ok(())
        },
    )?;
    Ok(Some(row))
}

fn read(text: &str) -> Result<Option<PathSet>> {
    let root = materials::document(text).map_err(|error| {
        // The serializer, unlike JsonDocument.Parse, includes the root path.
        match error.rsplit_once(" LineNumber: ") {
            Some((message, at)) => format!("{message} Path: $ | LineNumber: {at}"),
            None => error,
        }
    })?;
    check_names(root, text.trim_end_matches([' ', '\t', '\r', '\n']))?;
    if !root.get().starts_with('{') {
        return Err(materials::element_type("Object", root.get().as_bytes()));
    }
    let fields: materials::Members = serde_json::from_str(root.get()).map_err(|e| e.to_string())?;
    let Some((_, raw)) = fields
        .0
        .into_iter()
        .find(|(key, _)| key == "dependency_sources")
    else {
        return Ok(None);
    };
    let mut set = PathSet::default();
    if raw.get() == "null" {
        return Ok(Some(set));
    }
    // JsonElement.Deserialize starts counting byte positions at the element.
    let text = raw.get();
    record(
        text,
        raw,
        PATH_SET,
        "$",
        ["include", "exclude"],
        |key, value| {
            if value.get() == "null" {
                return Ok(());
            }
            let items: Vec<&RawValue> = serde_json::from_str(value.get()).map_err(|_| {
                let kind = if key == "include" {
                    INCLUDE
                } else {
                    "System.String"
                };
                materials::conversion(text, value, &format!("{kind}[]"), &format!("$.{key}"))
            })?;
            if key == "include" {
                set.include = Some(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(i, raw)| include(text, raw, i))
                        .collect::<Result<_>>()?,
                );
            } else {
                set.exclude = Some(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(i, raw)| {
                            materials::document_string(raw.get().as_bytes()).map_err(|_| {
                                materials::conversion(
                                    text,
                                    raw,
                                    "System.String",
                                    &format!("$.exclude[{i}]"),
                                )
                            })
                        })
                        .collect::<Result<_>>()?,
                );
            }
            Ok(())
        },
    )?;
    Ok(Some(set))
}

#[cfg(test)]
mod tests;
