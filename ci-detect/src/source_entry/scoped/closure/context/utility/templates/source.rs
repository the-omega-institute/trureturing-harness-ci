//! Structural checks for source-equivalence precede the import and raw
//! material checks. The last captured coordinate constrains every readout.
use super::{
    Result, invalid,
    record::Dependency,
    wire::{Json, Key},
};
use crate::policy::template_binding;
use std::collections::HashSet;

pub(super) struct Definition {
    pub name: String,
    pub negated: bool,
    pub reference: String,
    pub levels: u32,
}
pub(super) struct Binding {
    pub owner: String,
    pub definition: Option<Definition>,
    pub projections: Vec<(String, String)>,
}

fn bounded(value: Json<'_>, max: u32) -> Result<u32> {
    if let Ok(n) = serde_json::from_slice::<u32>(value.0)
        && n <= max
        && n.to_string().as_bytes() == value.0
    {
        return Ok(n);
    }
    invalid("source coordinate bounds")
}

fn path(value: Json<'_>) -> Result<Vec<String>> {
    if !value.list() {
        return invalid("source occurrence path");
    }
    let steps = value.items()?;
    if !(1..=256).contains(&steps.len()) {
        return invalid("source occurrence path");
    }
    let mut out = Vec::new();
    for step in steps {
        let s = step.text()?.unwrap_or_default();
        if !matches!(
            s.as_str(),
            "fn" | "arg" | "domain" | "body" | "type" | "value"
        ) {
            return invalid("source occurrence path");
        }
        out.push(s);
    }
    Ok(out)
}

fn roles(binding: Json<'_>) -> Result<HashSet<Vec<String>>> {
    let coords = binding
        .array("coordinates")?
        .into_iter()
        .map(|n| bounded(n, 255))
        .collect::<Result<Vec<_>>>()?;
    let anchors = binding
        .array("coordinate_paths")?
        .into_iter()
        .map(path)
        .collect::<Result<Vec<_>>>()?;
    if coords.len() > 64 || anchors.len() != coords.len() {
        return invalid("source coordinate count");
    }
    if coords.windows(2).any(|w| w[0] >= w[1]) {
        return invalid("source coordinate order");
    }
    let last = coords.last().map_or(-1, |n| *n as i32);
    let rows = binding.array("readouts")?;
    if !(1..=64).contains(&rows.len()) {
        return invalid("source role count");
    }
    let mut paths = HashSet::new();
    for row in rows {
        let function = row.find("function_operand")?;
        let operand = row.find("state_operand")?;
        let mut fields = vec![
            "path",
            "state_binder",
            "scope_size",
            "scope_paths",
            "occurrence_identity",
        ];
        if function.is_some() {
            fields.push("function_operand");
        } else if operand.is_some() {
            fields.extend(["state_operand", "boolean_predicate"]);
        }
        row.fields(&fields)?;
        if function.is_some_and(|v| v.0 != b"true") {
            return invalid("invalid function operand mode");
        }
        if let Some(op) = operand
            && (path(op)?
                .iter()
                .any(|s| !matches!(s.as_str(), "fn" | "arg"))
                || !matches!(row.get("boolean_predicate")?.0, b"true" | b"false"))
        {
            return invalid("invalid state operand abstraction");
        }
        let scope = bounded(row.get("scope_size")?, 256)?;
        let binder = bounded(row.get("state_binder")?, 255)?;
        if !template_binding::state_scope(
            function.is_some() || operand.is_some(),
            binder,
            scope,
            last,
        ) {
            return invalid("source state scope");
        }
        row.hash("occurrence_identity")?;
        let p = path(row.get("path")?)?;
        if !paths.insert(p.clone()) {
            return invalid("source occurrence path");
        }
        let scopes = row
            .array("scope_paths")?
            .into_iter()
            .map(path)
            .collect::<Result<Vec<_>>>()?;
        if scopes.len() != scope as usize {
            return invalid("source lexical scope size");
        }
        for (i, anchor) in scopes.iter().enumerate() {
            if anchor.last().is_none_or(|t| t != "body")
                || !p.starts_with(anchor)
                || i > 0
                    && (scopes[i - 1].len() >= anchor.len() || !anchor.starts_with(&scopes[i - 1]))
            {
                return invalid("source lexical ancestor");
            }
        }
        for (&n, a) in coords.iter().zip(&anchors) {
            if scopes.get(n as usize) != Some(a) {
                return invalid("source captured coordinate");
            }
        }
    }
    Ok(paths)
}

pub(super) fn read(
    binding: Json<'_>,
    key: &Key,
    statement: &str,
    realization: &str,
    inputs: &[Dependency],
) -> Result<Binding> {
    let mut fields = vec![
        "source_owner",
        "source_name",
        "source_type_identity",
        "telescope_size",
        "level_count",
        "coordinates",
        "coordinate_paths",
        "readouts",
        "registration_identity",
    ];
    let entry = binding.find("definition_entry")?;
    let projection = binding.find("finite_projection")?;
    if entry.is_some() {
        fields.push("definition_entry");
    }
    if projection.is_some() {
        fields.push("finite_projection");
    }
    binding.fields(&fields)?;
    let finite = if let Some(value) = projection {
        value.fields(&["family_arena", "bridge"])?;
        let family = value.name("family_arena")?;
        let bridge = value.name("bridge")?;
        if family == key.object_arena || family == bridge || bridge == key.theorem {
            return invalid("invalid finite source projection");
        }
        Some([family, bridge])
    } else {
        None
    };
    let owner = binding.name("source_owner")?;
    if !owner.starts_with("D5.")
        || binding.string("source_name")? != key.theorem
        || binding.hash("source_type_identity")? != statement
    {
        return invalid("source identity differs from occurrence");
    }
    binding.hash("registration_identity")?;
    bounded(binding.get("telescope_size")?, 64)?;
    let levels = bounded(binding.get("level_count")?, 64)?;
    let paths = roles(binding)?;
    let definition = if let Some(d) = entry {
        d.fields(&[
            "path",
            "reference_identity",
            "owner",
            "name",
            "type_identity",
            "body_identity",
        ])?;
        let p = d.array("path")?;
        if p.len() > 1 || p.len() == 1 && p[0].text()?.as_deref() != Some("arg") {
            return invalid("source definition path");
        }
        let negated = !p.is_empty();
        let reference = d.hash("reference_identity")?;
        if (reference == statement) == negated {
            return invalid("source definition reference/path mismatch");
        }
        if paths
            .iter()
            .any(|s| s.len() <= p.len() || negated && s[0] != "arg")
        {
            return invalid("source definition readout path");
        }
        if d.name("owner")? != owner {
            return invalid("source definition owner differs from theorem owner");
        }
        let name = d.name("name")?;
        d.hash("type_identity")?;
        d.hash("body_identity")?;
        Some(Definition {
            name,
            negated,
            reference,
            levels,
        })
    } else {
        None
    };
    let mut projections: Vec<(String, String)> = Vec::new();
    let required = [key.theorem.as_str(), realization, key.object_arena.as_str()];
    if let Some(names) = finite {
        for name in names {
            let Some(d) = inputs.iter().find(|d| d.name == name) else {
                return invalid("missing finite projection dependency");
            };
            if required.contains(&name.as_str()) {
                return invalid("missing finite projection dependency");
            }
            projections.push((name, d.owner.clone()));
        }
        for name in required {
            let Some(d) = inputs.iter().find(|d| d.name == name) else {
                return invalid("missing finite source dependency");
            };
            // The extraction list already has unique names. Several roles
            // may resolve to the very same (name, owner) pair.
            if !projections.iter().any(|(n, _)| n == name) {
                projections.push((name.into(), d.owner.clone()));
            }
        }
    }
    let extra = inputs
        .iter()
        .filter(|d| {
            !required.contains(&d.name.as_str()) && !projections.iter().any(|(n, _)| *n == d.name)
        })
        .collect::<Vec<_>>();
    if let Some(d) = entry {
        if extra.len() != 1
            || extra[0].name != d.string("name")?
            || extra[0].owner != d.string("owner")?
            || extra[0].ty != d.string("type_identity")?
            || extra[0].body != d.string("body_identity")?
        {
            return invalid("source definition dependency differs from entry");
        }
    } else if !extra.is_empty() {
        return invalid("missing source definition entry");
    }
    Ok(Binding {
        owner,
        definition,
        projections,
    })
}
