use super::{Result, source_manifest};
use crate::tower::yaml::Value;
use indexmap::IndexMap;

pub(super) fn write(root: &Value) -> Result<Vec<u8>> {
    let mut out = String::new();
    match root {
        Value::Map(fields) => mapping(&mut out, fields, 0, false)?,
        Value::List(items) => sequence(&mut out, items, 0)?,
        _ => return Err("Canonical YAML root must be a mapping or sequence.".into()),
    }
    Ok(out.into_bytes())
}

fn mapping(
    out: &mut String,
    fields: &IndexMap<String, Value>,
    indent: usize,
    item: bool,
) -> Result<()> {
    if fields.is_empty() {
        return Err("Empty YAML mappings are outside the canonical subset.".into());
    }
    let mut keys: Vec<_> = fields.keys().collect();
    // The subset parser only accepts ASCII keys.
    keys.sort();
    for (i, key) in keys.into_iter().enumerate() {
        if item && i == 0 {
            out.push_str(&" ".repeat(indent - 2));
            out.push_str("- ");
        } else {
            out.push_str(&" ".repeat(indent));
        }
        out.push_str(key);
        out.push(':');
        match &fields[key] {
            Value::Map(map) => {
                out.push('\n');
                mapping(out, map, indent + 2, false)?;
            }
            Value::List(list) if list.is_empty() => out.push_str(" []\n"),
            Value::List(list) => {
                out.push('\n');
                sequence(out, list, indent + 2)?;
            }
            value => {
                out.push(' ');
                scalar(out, value)?;
                out.push('\n');
            }
        }
    }
    Ok(())
}

fn sequence(out: &mut String, items: &[Value], indent: usize) -> Result<()> {
    if items.is_empty() {
        return Err("An empty YAML sequence needs a mapping key in the canonical subset.".into());
    }
    for item in items {
        match item {
            Value::Map(fields) if !fields.is_empty() => mapping(out, fields, indent + 2, true)?,
            Value::List(_) | Value::Map(_) => {
                return Err("Nested YAML sequences are outside the canonical subset.".into());
            }
            value => {
                out.push_str(&" ".repeat(indent));
                out.push_str("- ");
                scalar(out, value)?;
                out.push('\n');
            }
        }
    }
    Ok(())
}

fn plain(text: &str) -> bool {
    // NumberStyles.None permits trailing NULs but neither sign nor padding.
    let digits = text.trim_end_matches('\0');
    let numeric = digits.bytes().all(|b| b.is_ascii_digit()) && digits.parse::<i32>().is_ok();
    source_manifest::plain(
        !text.is_empty() && text.trim() == text,
        text.contains(['\r', '\n', '\t', ':', '#']) || text.starts_with(['\'', '"']),
        matches!(text, "null" | "~" | "[]") || numeric,
    )
}

fn scalar(out: &mut String, value: &Value) -> Result<()> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Integer(n) => out.push_str(&n.to_string()),
        Value::Text(s) if plain(s) => out.push_str(s),
        Value::Text(s) if !s.contains(['"', '\\']) => {
            out.push('"');
            out.push_str(s);
            out.push('"');
        }
        Value::Text(_) => return Err("YAML string needs unsupported escaping.".into()),
        _ => return Err("YAML scalar type is outside the canonical subset.".into()),
    }
    Ok(())
}
