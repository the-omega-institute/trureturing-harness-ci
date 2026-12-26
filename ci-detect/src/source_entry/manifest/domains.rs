//! Validate the whole vocabulary's syntax before identity and canonicalization.
use super::{
    Result, VocabularySyntax, decisions, ordinal, policy,
    yaml::{Document, Node},
};
use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};

fn scalar<'a>(value: &'a Node, at: &str) -> Result<&'a str> {
    match value {
        Node::Scalar(s) => Ok(s),
        _ => Err(format!("{at} must be a scalar.")),
    }
}
fn mapping<'a>(
    doc: &'a Document,
    node: &Node,
    at: &str,
    expected: &[&str],
) -> Result<IndexMap<&'a str, &'a Node>> {
    let Node::Map(items) = node else {
        return Err(format!("{at} must be a mapping."));
    };
    let mut result = IndexMap::new();
    for &(k, v) in items {
        let key = scalar(&doc.nodes[k], &format!("{at} key"))?;
        if key == "<<" {
            return Err(format!("YAML merge key is forbidden at {at}."));
        }
        if result.insert(key, &doc.nodes[v]).is_some() {
            return Err(format!("Duplicate key {key} at {at}."));
        }
    }
    if !expected.is_empty() {
        let extra: Vec<_> = result
            .keys()
            .copied()
            .filter(|k| !expected.contains(k))
            .collect();
        let missing: Vec<_> = expected
            .iter()
            .copied()
            .filter(|k| !result.contains_key(k))
            .collect();
        if !extra.is_empty() || !missing.is_empty() {
            return Err(format!(
                "{at} has unknown keys [{}] or missing keys [{}].",
                extra.join(", "),
                missing.join(", ")
            ));
        }
    }
    Ok(result)
}

#[cfg(test)]
pub(super) fn parse(text: &str) -> Result<HashMap<String, i32>> {
    parse_with_bytes(text, VocabularySyntax::Admission).map(|(domains, _)| domains)
}

pub(super) fn parse_with_bytes(
    text: &str,
    syntax: VocabularySyntax,
) -> Result<(HashMap<String, i32>, Vec<u8>)> {
    let doc = Document::parse(text, syntax)?;
    let root = mapping(
        &doc,
        &doc.nodes[doc.root],
        "domain vocabulary root",
        &["domains"],
    )?;
    let mut rows = Vec::new();
    for (name, value) in mapping(&doc, root["domains"], "domains", &[])? {
        let at = format!("domain {name}");
        let fields = mapping(&doc, value, &at, &["stratum", "definition"])?;
        let level = scalar(fields["stratum"], &format!("{at} stratum"))?;
        let def = scalar(fields["definition"], &format!("{at} definition"))?;
        rows.push((name, level, def));
    }
    let mut seen = HashSet::new();
    let mut result = HashMap::new();
    for &(name, level, definition) in &rows {
        // The DomainId regex '$' accepts one final LF without trimming the key.
        let id = name.strip_suffix('\n').unwrap_or(name);
        let n = match level.as_bytes() {
            [b'S', d @ b'0'..=b'9'] => i32::from(*d - b'0'),
            _ => -1,
        };
        if !decisions::domain_valid(
            policy::coordinate_segment(id.as_bytes(), true),
            n,
            !definition.trim().is_empty(),
        ) {
            return Err(format!("Invalid domain entry: {name}."));
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(format!("Duplicate or case-colliding domain: {name}."));
        }
        result.insert(name.to_owned(), n);
    }
    if result.is_empty() {
        return Err("Domain vocabulary must not be empty.".into());
    }
    rows.sort_by(|a, b| ordinal(a.0, b.0));
    let mut text = String::from("domains:\n");
    for (name, level, def) in rows {
        if !decisions::plain(
            def.trim() == def,
            def.contains(['\r', '\n', ':', '#']),
            matches!(def, "null" | "~" | "[]"),
        ) {
            return Err(format!(
                "Domain {name} definition is not a canonical plain scalar."
            ));
        }
        text.push_str(&format!(
            "  {name}:\n    stratum: {level}\n    definition: {def}\n"
        ));
    }
    Ok((result, text.into_bytes()))
}
