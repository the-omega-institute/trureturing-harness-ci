use super::{Result, TOOL};
use crate::policy::lean_closure;
use std::collections::BTreeMap;
use toml_edit::{Document, TableLike};

mod numbers;
mod syntax;

const MISSING: &str = "expected the released tool version and inspector_inputs_sha256";

pub(super) fn pin(text: &str) -> Result<(String, String)> {
    let data = parse(text.strip_prefix('\u{feff}').unwrap_or(text))?;
    let version = field(&data, &["tools", TOOL, "version"]).ok_or(MISSING)?;
    let pattern =
        regex::Regex::new(r"\A[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?\z")
            .map_err(|e| e.to_string())?;
    if !pattern.is_match(version) {
        return Err(MISSING.into());
    }
    let digest = field(&data, &["vars", "inspector_inputs_sha256"]).ok_or(MISSING)?;
    if !lean_closure::address(&digest.encode_utf16().collect::<Vec<_>>()) {
        return Err(MISSING.into());
    }
    Ok((version.into(), digest.into()))
}

type Fields = BTreeMap<String, Field>;
enum Field {
    Table(Fields, bool),
    Value(Option<String>),
}

fn field<'a>(fields: &'a Fields, keys: &[&str]) -> Option<&'a str> {
    let (name, rest) = keys.split_first()?;
    match fields.get(*name)? {
        Field::Table(t, _) => field(t, rest),
        Field::Value(s) if rest.is_empty() => s.as_deref(),
        _ => None,
    }
}

// Deserialize<TomlTable> reopens tables and assigns scalar values in
// source order. Keep each duplicate as a distinct key while parsing, then
// use its decoded name and original position when projecting the table.
struct Duplicate {
    key: String,
    start: usize,
    extra: usize,
}

fn parse(text: &str) -> Result<Fields> {
    let mut source = text.to_owned();
    let mut aliases = BTreeMap::new();
    let doc = loop {
        match Document::parse(source.as_str()) {
            Ok(doc) => break doc,
            Err(e)
                if matches!(
                    e.message(),
                    "integer number overflowed" | "floating-point number overflowed"
                ) =>
            {
                let span = e.span().ok_or(MISSING)?;
                let replacement = numbers::overflow(
                    &source,
                    span.start,
                    &source[span.clone()],
                    e.message().starts_with("floating-point"),
                )?;
                source.replace_range(span, &replacement);
            }
            Err(e) if e.message() == "duplicate key" => {
                let span = e.span().ok_or(MISSING)?;
                let name = source[span.clone()]
                    .parse::<toml_edit::Key>()
                    .map_err(|_| MISSING)?;
                let mut marker = format!("__duplicate_at_{}", span.start);
                while marker.len() < span.len() || source.contains(&marker) {
                    marker.push('_');
                }
                let extra = marker.len() - span.len();
                let start = span.start;
                source.replace_range(span, &marker);
                aliases.insert(
                    marker,
                    Duplicate {
                        key: name.get().into(),
                        start,
                        extra,
                    },
                );
            }
            Err(e) => return Err(syntax::error(&source, &e)),
        }
    };
    let mut fields = Fields::new();
    merge(&mut fields, doc.as_table(), &aliases, text, &source)?;
    Ok(fields)
}

fn merge(
    fields: &mut Fields,
    table: &dyn TableLike,
    aliases: &BTreeMap<String, Duplicate>,
    text: &str,
    source: &str,
) -> Result<()> {
    for (key, item) in table.iter() {
        let name = aliases
            .get(key)
            .filter(|d| {
                table
                    .key(key)
                    .and_then(|k| k.span())
                    .is_some_and(|r| r.start == d.start)
            })
            .map_or(key, |d| d.key.as_str());
        if let Some(nested) = item.as_table_like() {
            let inline = item.is_inline_table();
            let field = fields.entry(name.into()).or_insert(Field::Value(None));
            if let Field::Table(_, true) = field {
                let conflict = syntax::extension(name);
                if inline && let Some(span) = item.span() {
                    let extra: usize = aliases
                        .values()
                        .filter(|d| d.start < span.start)
                        .map(|d| d.extra)
                        .sum();
                    return Err(format!(
                        "{}{}",
                        syntax::at(text, span.start - extra),
                        conflict
                    ));
                }
                return Err(conflict);
            }
            if !matches!(field, Field::Table(_, _)) {
                *field = Field::Table(Fields::new(), inline);
            }
            if let Field::Table(children, _) = field {
                merge(children, nested, aliases, text, source)?;
            }
        } else {
            if let Some(v) = item.as_value() {
                numbers::check(source, v)?;
            }
            fields.insert(name.into(), Field::Value(item.as_str().map(String::from)));
        }
    }
    Ok(())
}
