//! Each Collect call governs exactly one Reg owner. First project by
//! theorem and address, then validate the selected inventory and all records.
//! Failures are per assessment, not partial emissions.
use super::{
    Assessment, Fault, Files, Record, Result, definition, invalid, module_name,
    wire::{Json, Key},
};
use crate::{policy::template_binding, source_entry::scoped::AuthenticatedModule};
use std::collections::{HashMap, HashSet};

pub(super) fn closure<'a>(files: &'a Files, start: &'a str) -> Result<HashSet<&'a str>> {
    let mut modules = HashMap::new();
    for p in files.keys() {
        let module = module_name(p);
        if modules.insert(module.clone(), p.as_str()).is_some() {
            return Err(format!(
                "An item with the same key has already been added. Key: {module}"
            ));
        }
    }
    let mut seen = HashSet::new();
    let mut pending = vec![start];
    while let Some(next) = pending.pop() {
        if seen.insert(next)
            && let Some(f) = files.get(next)
        {
            for import in &f.row().imports {
                if let Some(&p) = modules.get(import) {
                    pending.push(p);
                }
            }
        }
    }
    Ok(seen)
}
fn key_of(item: Json<'_>) -> Result<Option<Json<'_>>> {
    if item.object() {
        item.find("key")
    } else {
        Ok(None)
    }
}
fn theorem_of(item: Json<'_>) -> Result<Option<String>> {
    if let Some(k) = key_of(item)? {
        k.address("theorem")
    } else {
        Ok(None)
    }
}
pub(super) fn mentions(raw: &[u8], theorem: &str) -> Result<bool> {
    let value = Json(raw);
    if !value.object() {
        return Ok(false);
    }
    for (name, items) in value.members()? {
        if !items.list() || !matches!(name.as_str(), "inventory" | "registered" | "records") {
            continue;
        }
        for row in items.items()? {
            let t = if name == "records" {
                theorem_of(row)?
            } else {
                row.address("theorem")?
            };
            if t.as_deref() == Some(theorem) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn keys(items: Json<'_>, theorem: Option<&str>) -> Result<HashSet<Key>> {
    if !items.list() {
        return invalid("key array required");
    }
    let mut seen = HashSet::new();
    for key in items.items()? {
        if theorem.is_some() && key.address("theorem")?.as_deref() != theorem {
            continue;
        }
        if !seen.insert(Key::read(key)?) {
            return invalid("duplicate key");
        }
    }
    Ok(seen)
}
fn selected(item: Json<'_>, owner: &str, theorem: Option<&str>) -> Result<bool> {
    if theorem.is_some() && theorem_of(item)?.as_deref() != theorem {
        return Ok(false);
    }
    let source = item.address("registration_source_path")?;
    let module = if let Some(key) = key_of(item)? {
        key.address("registration_module")?
    } else {
        None
    };
    Ok(template_binding::record(
        source.is_some(),
        module.is_some(),
        source.as_deref() == Some(owner),
        module.is_some_and(|name| name == module_name(owner)),
    ))
}

pub(super) fn read(raw: &[u8], owner: &str, theorem: Option<&str>) -> Result<Vec<Record>> {
    let value = Json(raw);
    value.fields(&["schema_version", "inventory", "records", "registered"])?;
    if value.get("schema_version")?.0 != b"1" {
        return invalid("unsupported schema_version");
    }
    let inventory = keys(value.get("inventory")?, theorem)?;
    let registered = keys(value.get("registered")?, theorem)?;
    let mut records = Vec::new();
    let mut seen = HashSet::new();
    for item in value.array("records")? {
        if selected(item, owner, theorem)? {
            let record = Record::read(item, owner, &mut seen)?;
            if record.registration == owner {
                records.push(record);
            }
        }
    }
    if inventory != registered
        || inventory.len() != records.len()
        || records.iter().any(|r| !inventory.contains(&r.key))
    {
        return invalid("command inventory, retained units and binding records differ");
    }
    Ok(records)
}

fn matches<'a>(
    files: &'a Files,
    imports: &HashSet<&'a str>,
    name: &str,
    kind: Option<&str>,
) -> Vec<(&'a str, &'a AuthenticatedModule, usize)> {
    let mut found = Vec::new();
    for &path in imports {
        if let Some(m) = files.get(path) {
            for (i, d) in m.row().declarations.iter().enumerate() {
                if d.name == name && kind.is_none_or(|k| k == d.kind) {
                    found.push((path, m, i));
                }
            }
        }
    }
    found
}

fn validate(
    files: &Files,
    owner: &str,
    module: &AuthenticatedModule,
    r: &Record,
) -> Assessment<()> {
    let imports = closure(files, owner)?;
    let units = module
        .row()
        .declarations
        .iter()
        .filter(|d| d.name == r.unit)
        .collect::<Vec<_>>();
    let realizations = matches(files, &imports, &r.realization, None);
    if units.len() != 1 || units[0].kind != "def" || realizations.len() != 1 {
        return Err(Fault::evidence(
            "retained unit/realization owner is missing or ambiguous",
        ));
    }
    if r.owners
        .iter()
        .any(|o| *o != module_name(realizations[0].0))
    {
        return Err(Fault::evidence(
            "realization dependency owner differs from declaration",
        ));
    }
    let Some(binding) = &r.binding else {
        return Ok(());
    };
    let sources = matches(files, &imports, &r.key.theorem, Some("theorem"));
    if sources.len() != 1
        || module_name(sources[0].0) != binding.owner
        || sources[0]
            .1
            .row()
            .declarations
            .iter()
            .filter(|d| d.name == r.key.theorem)
            .count()
            != 1
    {
        return Err(Fault::evidence(
            "source theorem owner is missing or ambiguous",
        ));
    }
    let (_, source, index) = sources[0];
    if let Some(def) = &binding.definition {
        let defs = source
            .row()
            .declarations
            .iter()
            .enumerate()
            .filter(|(_, d)| d.name == def.name)
            .collect::<Vec<_>>();
        if defs.len() != 1 || defs[0].1.kind != "def" {
            return Err(Fault::evidence(
                "source definition owner is missing or ambiguous",
            ));
        }
        definition::check(def, &r.statement, source, index, defs[0].0)?;
    }
    for (name, expected) in &binding.projections {
        let rows = matches(files, &imports, name, None);
        if rows.len() != 1 || module_name(rows[0].0) != *expected {
            return Err(Fault::evidence(
                "finite projection owner missing or ambiguous",
            ));
        }
    }
    Ok(())
}

pub(super) fn collect(
    files: &Files,
    owner: &str,
    source: Option<(&str, &str)>,
) -> Assessment<Vec<Record>> {
    let Some((module, raw)) = files
        .get(owner)
        .and_then(|m| Some((m, m.row().information_templates.as_deref()?)))
    else {
        return Err(Fault::evidence(&format!(
            "missing current producer for {owner}"
        )));
    };
    let records = read(raw, owner, source.map(|(_, t)| t))?;
    for r in &records {
        validate(files, owner, module, r)?;
    }
    if let Some((path, _)) = source {
        let imports = closure(files, owner)?;
        for r in &records {
            if !imports.contains(path)
                || matches(files, &imports, &r.key.theorem, Some("theorem")).len() != 1
            {
                return Err(Fault::evidence(
                    "registration does not import the unique theorem source owner",
                ));
            }
        }
    }
    Ok(records)
}
