use super::{Declaration, Record, Result, StrictOmega, policy, units};
use crate::source_entry::{materials, process};
use serde_json::value::RawValue;
use std::collections::HashMap;

const ROOT_KEYS: &str = "record keys must be exactly {statement_id, declarations}";
const DECL_KEYS: &str = "declaration has missing, duplicate, or unexpected keys";
const STRICT_KEYS: &str = "strict_omega must contain exactly its six measurement fields";
const ID: &str = "statement_id must be sha256 followed by 64 lowercase hexadecimal digits";

// JsonElement.GetString throws InvalidOperationException for invalid UTF-16.
// FrozenStateRecordLoader wraps only format, UTF-8 and JSON syntax failures.
pub(super) enum Failure {
    Format(String),
    Decode(String),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Format(message)
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self::Format(message.to_owned())
    }
}

type Read<T> = std::result::Result<T, Failure>;
type Object<'a> = HashMap<String, &'a RawValue>;

fn object<'a>(
    json: &'a str,
    required: &[&str],
    optional: &[&str],
    error: &str,
) -> Read<Object<'a>> {
    let materials::Members(members): materials::Members<'_, &RawValue> =
        serde_json::from_str(json).map_err(|e| e.to_string())?;
    let count = members.len();
    let mut fields = Object::new();
    for (key, value) in members {
        fields.insert(string(key, error)?, value);
    }
    if fields.len() != count
        || !required.iter().all(|&key| fields.contains_key(key))
        || fields
            .keys()
            .any(|key| !required.contains(&key.as_str()) && !optional.contains(&key.as_str()))
    {
        return Err(error.into());
    }
    Ok(fields)
}

fn array<'a>(raw: &'a RawValue, label: &str) -> Read<Vec<&'a RawValue>> {
    if !raw.get().starts_with('[') {
        return Err(format!("{label} must be an array").into());
    }
    Ok(serde_json::from_str(raw.get()).map_err(|e| e.to_string())?)
}

fn string(raw: &RawValue, error: &str) -> Read<String> {
    if !raw.get().starts_with('"') {
        return Err(error.into());
    }
    materials::document_string(raw.get().as_bytes())
        .map_err(Failure::Decode)?
        .ok_or_else(|| error.into())
}

fn set(raw: &RawValue, label: &str) -> Read<Vec<String>> {
    let items = array(raw, label)?;
    let error = format!("{label} must contain strings");
    items.into_iter().map(|item| string(item, &error)).collect()
}

fn strict(raw: &RawValue) -> Read<StrictOmega> {
    if !raw.get().starts_with('{') {
        return Err(STRICT_KEYS.into());
    }
    let fields = object(
        raw.get(),
        &[
            "declaration_name_key",
            "kind",
            "statement_type_address",
            "official_statement_type_address",
            "libraries",
            "axioms",
        ],
        &[],
        STRICT_KEYS,
    )?;
    let text = |key: &str| string(fields[key], &format!("strict_omega {key} must be a string"));
    let measurement = StrictOmega {
        declaration_name_key: text("declaration_name_key")?,
        kind: text("kind")?,
        statement_type_address: text("statement_type_address")?,
        official_statement_type_address: text("official_statement_type_address")?,
        libraries: set(fields["libraries"], "strict_omega libraries")?,
        axioms: set(fields["axioms"], "strict_omega axioms")?,
    };
    // Read checks the measurement against itself before any outer declaration
    // semantics. Encode later checks it against its official declaration.
    measurement.validate(&measurement.declaration_name_key, &measurement.kind)?;
    Ok(measurement)
}

fn declaration(raw: &RawValue) -> Read<Declaration> {
    if !raw.get().starts_with('{') {
        return Err("declaration must be a JSON object".into());
    }
    let fields = object(
        raw.get(),
        &["declaration_name_key", "kind"],
        &["libraries", "axioms", "strict_omega"],
        DECL_KEYS,
    )?;
    let name = fields["declaration_name_key"];
    let kind = fields["kind"];
    const STRINGS: &str = "declaration fields must be strings";
    if !name.get().starts_with('"') || !kind.get().starts_with('"') {
        return Err(STRINGS.into());
    }
    Ok(Declaration {
        declaration_name_key: string(name, STRINGS)?,
        kind: string(kind, STRINGS)?,
        libraries: fields
            .get("libraries")
            .map(|v| set(v, "libraries"))
            .transpose()?,
        axioms: fields.get("axioms").map(|v| set(v, "axioms")).transpose()?,
        strict_omega: fields.get("strict_omega").map(|v| strict(v)).transpose()?,
    })
}

pub(super) fn parse(path: &str, bytes: &[u8]) -> Read<Record> {
    if crate::gid::semantic_path::frozen_owner(path).is_none() {
        return Err("path must encode exactly one canonical repository Lean module".into());
    }
    if bytes.starts_with(b"\xef\xbb\xbf") {
        return Err("UTF-8 BOM is forbidden".into());
    }
    let text = process::strict(bytes)?;
    let Some(line) = text
        .strip_suffix('\n')
        .filter(|s| !s.is_empty() && !s.contains(['\n', '\r']))
    else {
        return Err("record must be one JSON line terminated by exactly one LF".into());
    };

    // Validate the complete document before inspecting keys, including any
    // unselected JSON values. Members retains duplicates after unescaping.
    let root = materials::document(line)?;
    if !root.get().starts_with('{') {
        return Err("record must be a JSON object".into());
    }
    let fields = object(
        root.get(),
        &["statement_id", "declarations"],
        &[],
        ROOT_KEYS,
    )?;
    let statement_id = string(fields["statement_id"], ID)?;
    if !policy::lean_closure::address(&units(&statement_id)) {
        return Err(ID.into());
    }
    let declarations = array(fields["declarations"], "declarations")?
        .into_iter()
        .map(declaration)
        .collect::<Read<_>>()?;
    let record = Record {
        statement_id,
        declarations,
    };
    if !policy::report_bytes_equal(bytes, &record.encode()?) {
        return Err("record is not in canonical JSON byte form".into());
    }
    Ok(record)
}

pub(super) fn load(path: &str, bytes: &[u8]) -> Result<Record> {
    parse(path, bytes).map_err(|error| match error {
        Failure::Format(message) => format!("Frozen state {path}: {message}"),
        Failure::Decode(message) => message,
    })
}
