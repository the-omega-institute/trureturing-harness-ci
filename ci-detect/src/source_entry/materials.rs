use super::{Result, Snapshot, process};
use crate::{admission_plane::Pattern, engineering, policy, rule_build_inputs::RuleBuildInputs};
use serde::{
    Deserialize,
    de::{MapAccess, Visitor},
};
use serde_json::{Value, json, value::RawValue};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::Arc,
};
const REGISTRY: &str = "Meta/ci-checks.json";
const RELEASE_REGISTRY: &str = "tools/ci/ci-checks.json";
pub(super) fn registry(snapshot: &Snapshot) -> &'static str {
    if !snapshot.files.contains_key(REGISTRY) && snapshot.files.contains_key(RELEASE_REGISTRY) {
        RELEASE_REGISTRY
    } else {
        REGISTRY
    }
}
const ANALYZER: &str = "Meta/ReportProducers/managed-analyzer-inputs.json";
const ANALYZERS: [&str; 3] = [
    "tools/Architecture/BannedSymbols.txt",
    "tools/Architecture/BannedSymbols.Determinism.txt",
    "tools/Architecture/BannedSymbols.Guid.txt",
];
const PUBLISHED: [&str; 6] = [
    "tools/StrataLint.Cli/packages.lock.json",
    "tools/StrataLint.Engine/packages.lock.json",
    "tools/StrataLint.Lean/packages.lock.json",
    "tools/StrataLint.Scribe/packages.lock.json",
    "tools/Trureturing.Truth/packages.lock.json",
    "tools/TOWER.yaml",
];
pub(super) enum Failure {
    Invalid(String),
    Infrastructure(String),
}
impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}
fn member(managed: &Path, path: &str, hash: &str, analyzer: bool) -> Result<Arc<[u8]>> {
    let missing = "missing, empty or non-regular published member";
    let read = || -> Result<_> {
        if !managed.is_absolute() {
            return Err("application directory must be absolute".into());
        }
        let relative = if analyzer {
            format!("Scripting/{}", path.rsplit('/').next().ok_or(missing)?)
        } else {
            format!("CheckMaterials/{path}")
        };
        let mut target = managed.to_path_buf();
        let mut parts = relative.split('/').peekable();
        while let Some(part) = parts.next() {
            target.push(part);
            let info = fs::symlink_metadata(&target).map_err(|_| missing)?;
            if if parts.peek().is_some() {
                !info.is_dir()
            } else {
                !info.is_file() || info.len() == 0
            } {
                return Err(missing.into());
            }
        }
        let raw = fs::read(target).map_err(|e| e.to_string())?;
        let digest = Sha256::digest(&raw)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if digest != hash {
            return Err("published member SHA-256 mismatch".into());
        }
        process::strict(&raw)?;
        Ok(Arc::from(raw))
    };
    let label = if analyzer {
        "published analyzer material"
    } else {
        "published material"
    };
    read().map_err(|e| format!("invalid {label}: {path}: {e}"))
}
fn patterns(items: Option<Vec<Option<String>>>) -> Result<(Vec<String>, Vec<Pattern>)> {
    patterns_for(items, "SL-003")
}
fn patterns_for(
    items: Option<Vec<Option<String>>>,
    id: &str,
) -> Result<(Vec<String>, Vec<Pattern>)> {
    let invalid = format!("missing or duplicate registered execution/build inputs: {id}");
    let items = items.ok_or_else(|| invalid.clone())?;
    let mut seen = HashSet::new();
    if items.iter().any(|item| !seen.insert(item)) {
        return Err(invalid);
    }
    let mut names = Vec::new();
    let mut globs = Vec::new();
    for item in items {
        let p = item.ok_or_else(|| format!("invalid registered input: {id}: "))?;
        if p.contains(':') {
            return Err(format!("invalid registered input: {id}: {p}"));
        }
        globs.push(Pattern::parse(&p, true)?);
        names.push(p);
    }
    Ok((names, globs))
}
fn digest(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
// JsonDocument enumerates object members in declaration order, including
// duplicate names. Do not deserialize the evidence into a last-wins map.
pub(super) struct Members<'a, K = String>(pub(super) Vec<(K, &'a RawValue)>);

impl<'de, K: Deserialize<'de>> Deserialize<'de> for Members<'de, K> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Properties<K>(std::marker::PhantomData<K>);
        impl<'de, K: Deserialize<'de>> Visitor<'de> for Properties<K> {
            type Value = Members<'de, K>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                let mut rows = vec![];
                while let Some(pair) = map.next_entry()? {
                    rows.push(pair);
                }
                Ok(Members(rows))
            }
        }
        d.deserialize_map(Properties(std::marker::PhantomData))
    }
}

fn analyzer_digests(members: Members<'_>) -> Result<HashMap<String, String>> {
    let mut result = HashMap::new();
    for (key, raw) in members.0 {
        let invalid = || format!("invalid or duplicate analyzer digest: {key}");
        if !ANALYZERS.contains(&key.as_str()) || result.contains_key(&key) {
            return Err(invalid());
        }
        let hash = serde_json::from_str::<String>(raw.get())
            .ok()
            .filter(|s| digest(s))
            .ok_or_else(invalid)?;
        result.insert(key, hash);
    }
    if result.len() != ANALYZERS.len() {
        return Err("expected all three analyzer digests".into());
    }
    Ok(result)
}

fn published_hashes(text: &str) -> std::result::Result<HashMap<String, String>, Failure> {
    let root: Members = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut values = root
        .0
        .into_iter()
        .filter(|(name, _)| name == "published_materials");
    let Some((_, raw)) = values.next() else {
        return Ok(HashMap::new());
    };
    if values.next().is_some() {
        return Err(Failure::Invalid(
            "duplicate published_materials declaration".into(),
        ));
    }
    formula::published_digests(raw.get().as_bytes())
}

fn analyzer_hashes(text: &str) -> Result<HashMap<String, String>> {
    let invalid = "expected managed-analyzer-inputs-v1 with files";
    let root: Members = serde_json::from_str(text).map_err(|e| {
        truncated_error(text, Shape::Skip, &e).unwrap_or_else(|| {
            if e.is_data() {
                invalid.to_owned()
            } else {
                e.to_string()
            }
        })
    })?;
    let get = |key| {
        root.0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.get())
            .ok_or(invalid)
    };
    if root.0.len() != 2
        || serde_json::from_str::<String>(get("schema")?)
            .ok()
            .as_deref()
            != Some("managed-analyzer-inputs-v1")
    {
        return Err(invalid.into());
    }
    let rows = serde_json::from_str(get("files")?).map_err(|_| invalid)?;
    analyzer_digests(rows)
}

// Named records have required constructor arguments, including nullable ones.
// Serde's positional struct form would let arrays impersonate declarations.
const MANIFEST: &str = "StrataLint.Engine.RegisteredCheckMaterials+Manifest";
const DECLARATION: &str = "StrataLint.Engine.RegisteredCheckMaterials+MaterialDeclaration";
const BASE: &str = "StrataLint.Engineering.EngineeringProjectSchema+BaseDeclarations";
const BASE_ROW: &str = "StrataLint.Engineering.EngineeringProjectDeclaration";
const TOP: &str = "StrataLint.Engineering.EngineeringProjectManifest";
const ROW: &str = "StrataLint.Engineering.EngineeringProjectRegistration";
const OWNER: &str = "StrataLint.Engineering.EngineeringProjectOwner";

fn location(prefix: &str, path: &str) -> String {
    let line = prefix.bytes().filter(|b| *b == b'\n').count();
    let column = prefix.rsplit('\n').next().unwrap_or_default().len();
    let path = if path.is_empty() {
        String::new() // JsonDocument has no serializer path.
    } else {
        format!("Path: {path} | ")
    };
    format!("{path}LineNumber: {line} | BytePositionInLine: {column}.")
}

pub(super) fn conversion(text: &str, raw: &RawValue, kind: &str, path: &str) -> String {
    // raw is a borrowed JSON token in text. Arrays and objects fail at the
    // opening token, scalar tokens at the end of the value.
    let token = raw.get();
    let start = token.as_ptr().addr() - text.as_ptr().addr();
    let end = start
        + if token.starts_with(['[', '{']) {
            1
        } else {
            token.len()
        };
    format!(
        "The JSON value could not be converted to {kind}. {}",
        location(&text[..end], path)
    )
}

fn required(kind: &str) -> &'static [&'static str] {
    match kind {
        MANIFEST => &["schema", "checks"],
        DECLARATION => &["id", "materials", "material_excludes"],
        BASE => &["version", "projects"],
        BASE_ROW => &[
            "path",
            "assembly",
            "role",
            "references",
            "owner",
            "owned_test_assembly",
            "test_partition",
        ],
        TOP => &[
            "version",
            "projects",
            "historical_projects",
            "rule_build_inputs",
        ],
        // The serializer visits the derived record before its base declaration.
        ROW => &[
            "include",
            "exclude",
            "root_namespace",
            "namespace_exclude",
            "global_namespace_exceptions",
            "path",
            "assembly",
            "role",
            "references",
            "owner",
            "owned_test_assembly",
            "test_partition",
        ],
        OWNER => &["path", "assembly"],
        _ => &[],
    }
}

fn known_field(kind: &str, name: &str, duplicate: bool) -> Result<bool> {
    if !required(kind).contains(&name) {
        if matches!(kind, TOP | ROW | OWNER) {
            return Err(format!(
                "The JSON property '{name}' could not be mapped to any .NET member contained in type '{kind}'."
            ));
        }
        return Ok(false);
    }
    if duplicate {
        let kind = if kind == ROW && required(BASE_ROW).contains(&name) {
            BASE_ROW
        } else {
            kind
        };
        return Err(format!(
            "Duplicate property '{name}' encountered during deserialization of type '{kind}'."
        ));
    }
    Ok(true)
}

fn check_required(kind: &str, has: impl Fn(&str) -> bool) -> Result<()> {
    let mut missing = String::new();
    for name in required(kind).iter().filter(|name| !has(name)) {
        if !missing.is_empty() {
            missing.push_str(", ");
        }
        missing.push_str(&format!("'{name}'"));
        // System.Text.Json stops listing names once the list reaches 60 characters.
        if missing.len() >= 60 {
            break;
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "JSON deserialization for type '{kind}' was missing required properties including: {missing}."
        ));
    }
    Ok(())
}

fn fields<'a>(
    text: &str,
    raw: &'a RawValue,
    kind: &str,
    path: &str,
) -> Result<HashMap<String, &'a RawValue>> {
    let members: Members =
        serde_json::from_str(raw.get()).map_err(|_| conversion(text, raw, kind, path))?;
    let mut result = HashMap::new();
    for (name, value) in members.0 {
        if known_field(kind, &name, result.contains_key(&name))? {
            result.insert(name, value);
        }
    }
    check_required(kind, |name| result.contains_key(name))?;
    Ok(result)
}

// JsonSerializer can reject an earlier field before reading the missing
// suffix. Serde determines completeness and supplies scalar tokens.
#[derive(Clone, Copy)]
enum Shape {
    Record(&'static str),
    Array(&'static str),
    Text(&'static str),
    Version,
    Integer,
    Boolean,
    Skip,
}

impl Shape {
    fn field(kind: &'static str, name: &str) -> Self {
        match name {
            "checks" => Self::Array(DECLARATION),
            "projects" if kind == BASE => Self::Array(BASE_ROW),
            "projects" | "historical_projects" => Self::Array(ROW),
            "owner" => Self::Record(OWNER),
            "version" => Self::Version,
            "materials"
            | "material_excludes"
            | "rule_build_inputs"
            | "include"
            | "exclude"
            | "references"
            | "namespace_exclude"
            | "global_namespace_exceptions" => Self::Array("System.String"),
            _ => Self::Text(kind),
        }
    }
}

fn raw_document(text: &str, shape: Shape) -> Result<&RawValue> {
    serde_json::from_str(text)
        .map_err(|e| truncated_error(text, shape, &e).unwrap_or_else(|| e.to_string()))
}

// JsonDocument tokenizes strings before GetString transcodes them. Use a
// byte-aligned view for syntax and retain the original bytes of each token.
fn document_text(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(std::iter::repeat_n('?', chunk.invalid().len()));
    }
    text.into()
}

fn original_token<'a>(bytes: &'a [u8], text: &str, raw: &RawValue) -> &'a [u8] {
    let token = raw.get();
    let start = token.as_ptr().addr() - text.as_ptr().addr();
    &bytes[start..start + token.len()]
}

pub(super) fn document_array(bytes: &[u8]) -> Result<Vec<&[u8]>> {
    let text = document_text(bytes);
    let raw = document_tokens(&text, bytes)?;
    if !raw.get().starts_with('[') {
        return Err(element_type("Array", raw.get().as_bytes()));
    }
    let array: Vec<&RawValue> = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
    Ok(array
        .into_iter()
        .map(|item| original_token(bytes, &text, item))
        .collect())
}

// EnumerateObject preserves duplicate properties and defers string
// transcoding until each property is read.
pub(super) fn document_members(bytes: &[u8]) -> Result<Vec<(&[u8], &[u8])>> {
    let text = document_text(bytes);
    let root = document_tokens(&text, bytes)?;
    if !root.get().starts_with('{') {
        return Err(element_type("Object", root.get().as_bytes()));
    }
    let fields: Members<'_, &RawValue> =
        serde_json::from_str(root.get()).map_err(|e| e.to_string())?;
    Ok(fields
        .0
        .into_iter()
        .map(|(k, v)| {
            (
                original_token(bytes, &text, k),
                original_token(bytes, &text, v),
            )
        })
        .collect())
}

pub(super) fn document_property<'a>(bytes: &'a [u8], name: &str) -> Result<&'a [u8]> {
    let text = document_text(bytes);
    let raw = document_tokens(&text, bytes)?;
    if !raw.get().starts_with('{') {
        return Err(element_type("Object", raw.get().as_bytes()));
    }
    let members: Members = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
    let (_, raw) = members
        .0
        .into_iter()
        .rev()
        .find(|(key, _)| key == name)
        .ok_or("The given key was not present in the dictionary.")?;
    Ok(original_token(bytes, &text, raw))
}

pub(super) fn document(text: &str) -> Result<&RawValue> {
    document_tokens(text, text.as_bytes())
}

fn document_tokens<'a>(text: &'a str, bytes: &[u8]) -> Result<&'a RawValue> {
    read_document(text, bytes, false)
}

pub(super) fn evidence_document(text: &str) -> Result<&RawValue> {
    read_document(text, text.as_bytes(), true)
}

fn read_document<'a>(text: &'a str, bytes: &[u8], evidence: bool) -> Result<&'a RawValue> {
    let mut reader = Prefix {
        evidence,
        text,
        rest: text,
        original: Some(bytes),
        formula_path: None,
        base_declarations: false,
        probe: None,
    };
    reader.value(Shape::Skip, "", 0)?;
    reader.whitespace();
    if !reader.rest.is_empty() {
        return Err(
            reader.unexpected("is invalid after a single JSON value. Expected end of data.")
        );
    }
    raw_document(text, Shape::Skip)
}

// JSON string decoding happens on access. Skip escaped backslashes so
// literal text such as "\\udfff" does not become a UTF-16 failure.
fn surrogate_error(token: &str, evidence: bool) -> Option<String> {
    let mut chars = token.strip_prefix('"')?.chars();
    let mut high = false;
    while let Some(c) = chars.next() {
        if c == '"' {
            break;
        }
        if c != '\\' || chars.next()? != 'u' {
            if high {
                break;
            }
            continue;
        }
        let mut unit = 0;
        for _ in 0..4 {
            unit = unit * 16 + chars.next()?.to_digit(16)?;
        }
        if high != (0xdc00..=0xdfff).contains(&unit) {
            let width = if evidence { 2 } else { 1 };
            return Some(format!(
                "Cannot read invalid UTF-16 JSON text as string. Invalid surrogate value: '0x{unit:0width$X}'."
            ));
        }
        high = (0xd800..=0xdbff).contains(&unit);
    }
    high.then(|| {
        "Cannot read incomplete UTF-16 JSON text as string with missing low surrogate.".into()
    })
}

pub(super) fn document_string(raw: &[u8]) -> Result<Option<String>> {
    decoded_string(raw, false)
}

pub(super) fn evidence_string(raw: &[u8]) -> Result<Option<String>> {
    decoded_string(raw, true)
}

fn decoded_string(raw: &[u8], evidence: bool) -> Result<Option<String>> {
    match raw {
        b"null" => Ok(None),
        [b'"', ..] => {
            let text = std::str::from_utf8(raw)
                .map_err(|_| "Cannot transcode invalid UTF-8 JSON text to UTF-16 string.")?;
            serde_json::from_str::<String>(text)
                .map(Some)
                .map_err(|error| {
                    surrogate_error(text, evidence).unwrap_or_else(|| error.to_string())
                })
        }
        _ => Err(element_type("String", raw)),
    }
}

pub(super) fn element_type(expected: &str, token: &[u8]) -> String {
    let actual = match token[0] {
        b'[' => "Array",
        b'{' => "Object",
        b'"' => "String",
        b't' => "True",
        b'f' => "False",
        b'n' => "Null",
        _ => "Number",
    };
    format!(
        "The requested operation requires an element of type '{expected}', but the target element has type '{actual}'."
    )
}

fn truncated_error(text: &str, shape: Shape, error: &serde_json::Error) -> Option<String> {
    // RawValue reports a truncated exponent as syntax, and Members can reject
    // a non-object before JsonDocument would have finished reading it.
    if !error.is_eof() && !serde_json::from_str::<Value>(text).is_err_and(|e| e.is_eof()) {
        return None;
    }
    let path = if matches!(shape, Shape::Skip) {
        ""
    } else {
        "$"
    };
    Prefix {
        evidence: false,
        text,
        rest: text,
        original: None,
        formula_path: None,
        base_declarations: matches!(shape, Shape::Record(BASE)),
        probe: None,
    }
    .value(shape, path, 0)
    .err()
}

mod document;
mod formula;
mod string_records;
mod tower;
pub(super) use formula::{formula_document, formula_inputs};
pub(super) use string_records::string_records;
pub(super) use tower::published_tower;

// Utf8JsonReader exposes a property only after its colon. A malformed
// workflow scalar can expose a key before its value fails to parse.
struct KeyProbe {
    matches: fn(&str) -> bool,
    result: Option<Result<bool>>,
}

pub(super) fn has_document_key(text: &str, matches: fn(&str) -> bool) -> Result<bool> {
    let mut probe = KeyProbe {
        matches,
        result: None,
    };
    let mut reader = Prefix {
        evidence: false,
        text,
        rest: text,
        original: Some(text.as_bytes()),
        formula_path: None,
        base_declarations: false,
        probe: Some(&mut probe),
    };
    // Syntax failures end the probe. Errors decoding an exposed key are
    // distinct from malformed JSON and must escape to the rule catalog.
    let _ = reader.value(Shape::Skip, "", 0);
    probe.result.unwrap_or(Ok(false))
}

struct Prefix<'a> {
    evidence: bool,
    text: &'a str,
    rest: &'a str,
    original: Option<&'a [u8]>,
    // Older declarations ignore fields outside the topology contract, including owner extensions.
    base_declarations: bool,
    // SL-015 uses the serializer's current property or next array index.
    // A document-only read has an empty path.
    formula_path: Option<String>,
    probe: Option<&'a mut KeyProbe>,
}

impl Prefix<'_> {
    fn at(&self, path: &str, message: &str) -> String {
        let path = if path.is_empty() {
            self.formula_path.as_deref().unwrap_or(path)
        } else {
            path
        };
        let prefix = &self.text[..self.text.len() - self.rest.len()];
        format!("{message} {}", location(prefix, path))
    }

    fn unexpected(&self, reason: &str) -> String {
        let offset = self.text.len() - self.rest.len();
        let byte = self.original.unwrap_or(self.text.as_bytes())[offset];
        let display = if byte.is_ascii_graphic() || byte == b' ' {
            (byte as char).to_string()
        } else {
            format!("0x{byte:02X}")
        };
        self.at("", &format!("'{display}' {reason}"))
    }

    fn whitespace(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\n', '\r', '\t']);
    }

    fn value(&mut self, shape: Shape, path: &str, depth: usize) -> Result<()> {
        if let Some(current) = &mut self.formula_path {
            path.clone_into(current);
        }
        self.whitespace();
        let Some(first) = self.rest.as_bytes().first() else {
            let message = if depth == 0 {
                "The input does not contain any JSON tokens. Expected the input to start with a valid JSON token, when isFinalBlock is true."
            } else {
                "Expected depth to be zero at the end of the JSON payload. There is an open JSON object or array that should be closed."
            };
            return Err(self.at(path, message));
        };
        if self.original.is_some()
            && !matches!(
                first,
                b'{' | b'[' | b'"' | b't' | b'f' | b'n' | b'-' | b'0'..=b'9'
            )
        {
            return Err(self.unexpected("is an invalid start of a value."));
        }
        let container = matches!(first, b'{' | b'[');
        if container && depth == 64 {
            let kind = if *first == b'{' { "object" } else { "array" };
            return Err(self.at(path, &format!("The maximum configured depth of 64 has been exceeded. Cannot read next JSON {kind}.")));
        }
        let token = if container {
            &self.rest[..1]
        } else if let Some(literal) = ["true", "false", "null"]
            .into_iter()
            .find(|word| word.as_bytes().first() == Some(first))
        {
            // JsonDocument quotes the entire remaining input, but locates
            // the error at the first byte that differs from the literal.
            if !self.rest.starts_with(literal) {
                let matched = self
                    .rest
                    .bytes()
                    .zip(literal.bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                let token = self.rest;
                self.rest = &token[matched..];
                return Err(self.at(
                    path,
                    &format!(
                        "'{token}' is an invalid JSON literal. Expected the literal '{literal}'."
                    ),
                ));
            }
            literal
        } else if self.original.is_some() && *first != b'"' {
            self.number_token(depth)?
        } else {
            let mut tokens = serde_json::Deserializer::from_str(self.rest).into_iter::<&RawValue>();
            let Some(Ok(raw)) = tokens.next() else {
                return Err(self.unfinished(path));
            };
            let token = raw.get();
            if depth > 0
                && token.len() == self.rest.len()
                && token.ends_with(|c: char| c.is_ascii_digit())
            {
                let digit = &token[token.len() - 1..];
                self.rest = "";
                return Err(self.at(
                    path,
                    &format!("'{digit}' is an invalid end of a number. Expected a delimiter."),
                ));
            }
            token
        };
        self.rest = &self.rest[token.len()..];
        if token == "null" && !matches!(shape, Shape::Version | Shape::Integer | Shape::Boolean) {
            return Ok(());
        }
        let kind = match shape {
            Shape::Skip if !container => return Ok(()),
            Shape::Skip => return self.children(shape, path, depth + 1, token == "{"),
            Shape::Record(_) if token == "{" => return self.children(shape, path, depth + 1, true),
            Shape::Array(_) if token == "[" => return self.children(shape, path, depth + 1, false),
            Shape::Text(_) if serde_json::from_str::<String>(token).is_ok() => return Ok(()),
            Shape::Boolean if matches!(token, "false" | "true") => return Ok(()),
            Shape::Boolean => "System.Boolean".into(),
            Shape::Integer if token.parse::<i32>().is_ok() => return Ok(()),
            Shape::Integer => "System.Int32".into(),
            Shape::Version if token.parse::<i32>().is_ok() => return Ok(()),
            Shape::Record(name) | Shape::Text(name) => name.to_owned(),
            Shape::Array(name) => format!("{name}[]"),
            Shape::Version if self.base_declarations => BASE.to_owned(),
            Shape::Version => TOP.to_owned(),
        };
        Err(self.at(
            path,
            &format!("The JSON value could not be converted to {kind}."),
        ))
    }

    fn unfinished(&mut self, path: &str) -> String {
        let token = self.rest;
        if self.original.is_some()
            && token.starts_with('"')
            && let Some(error) = self.invalid_string()
        {
            return error;
        }
        self.rest = "";
        if token.starts_with('"') {
            self.at(
                path,
                "Expected end of string, but instead reached end of data.",
            )
        } else {
            self.at(
                path,
                "Expected a digit ('0'-'9'), but instead reached end of data.",
            )
        }
    }

    fn children(&mut self, shape: Shape, path: &str, depth: usize, object: bool) -> Result<()> {
        let mut seen = HashSet::new();
        let mut index = 0;
        loop {
            self.whitespace();
            let mut child = match shape {
                Shape::Array(_) => format!("{path}[{index}]"),
                _ => path.to_owned(),
            };
            if let Some(current) = &mut self.formula_path {
                child.clone_into(current);
            }
            if self.rest.starts_with(['}', ']']) {
                if self.original.is_some() && self.rest.starts_with(if object { ']' } else { '}' })
                {
                    // At the start of a container JsonDocument is still
                    // expecting its first property or value.
                    if self.evidence && index == 0 {
                        return Err(self.unexpected(if object {
                            "is an invalid start of a property name. Expected a '\"'."
                        } else {
                            "is an invalid start of a value."
                        }));
                    }
                    return Err(self.unexpected("is invalid without a matching open."));
                }
                self.rest = &self.rest[1..];
                if let Shape::Record(kind) = shape {
                    check_required(kind, |key| seen.contains(key))?;
                }
                return Ok(());
            }
            if self.original.is_some()
                && index > 0
                && !self.rest.is_empty()
                && !self.rest.starts_with(',')
            {
                return Err(
                    self.unexpected("is invalid after a value. Expected either ',', '}', or ']'.")
                );
            }
            if let Some(after) = self.rest.strip_prefix(',') {
                if self.original.is_some() && index == 0 {
                    return Err(self.unexpected(if object {
                        "is an invalid start of a property name. Expected a '\"'."
                    } else {
                        "is an invalid start of a value."
                    }));
                }
                // A comma at EOF is reported at its own byte, unless the
                // reader has already advanced into following whitespace.
                if !after.is_empty() {
                    self.rest = after;
                    self.whitespace();
                }
                if after.is_empty() || self.rest.is_empty() {
                    return Err(self.at(&child, "Expected start of a property name or value, but instead reached end of data."));
                }
                if self.original.is_some() && self.rest.starts_with(if object { '}' } else { ']' })
                {
                    let kind = if object { "object" } else { "array" };
                    return Err(self.at("", &format!("The JSON {kind} contains a trailing comma at the end which is not supported in this mode. Change the reader options.")));
                }
            }
            let mut next = Shape::Skip;
            if object && !self.rest.is_empty() {
                if self.original.is_some() && !self.rest.starts_with('"') {
                    return Err(
                        self.unexpected("is an invalid start of a property name. Expected a '\"'.")
                    );
                }
                // JsonDocument validates escapes first. Property.Name is decoded
                // only on enumeration of the selected object.
                let start = self.rest;
                let key = if self.original.is_some() {
                    let mut keys =
                        serde_json::Deserializer::from_str(self.rest).into_iter::<&RawValue>();
                    let Some(Ok(_)) = keys.next() else {
                        return Err(self.unfinished(path));
                    };
                    self.rest = &self.rest[keys.byte_offset()..];
                    String::new()
                } else {
                    let mut keys =
                        serde_json::Deserializer::from_str(self.rest).into_iter::<String>();
                    let Some(Ok(key)) = keys.next() else {
                        return Err(self.unfinished(path));
                    };
                    self.rest = &self.rest[keys.byte_offset()..];
                    key
                };
                self.whitespace();
                if self.original.is_some() && !self.rest.is_empty() && !self.rest.starts_with(':') {
                    return Err(
                        self.unexpected("is invalid after a property name. Expected a ':'.")
                    );
                }
                self.rest = self.rest.strip_prefix(':').ok_or_else(|| {
                    self.at(path, "Expected a value, but instead reached end of data.")
                })?;
                if let Some(probe) = self.probe.as_mut() {
                    let token = start[..start.len() - self.rest.len() - 1].trim_end();
                    match document_string(token.as_bytes()) {
                        Ok(Some(name)) if (probe.matches)(&name) => probe.result = Some(Ok(true)),
                        Err(e) => probe.result = Some(Err(e)),
                        _ => (),
                    }
                    if probe.result.is_some() {
                        return Ok(());
                    }
                }
                if let Shape::Record(kind) = shape {
                    let key = if self.original.is_some() {
                        let token = start[..start.len() - self.rest.len() - 1].trim_end();
                        serde_json::from_str::<String>(token).map_err(|_| {
                            self.at(
                                path,
                                &format!("The JSON value could not be converted to {kind}."),
                            )
                        })?
                    } else {
                        key
                    };
                    if key.contains(['.', ' ', '\'', '"', '[', ']', '/', '\\', '\n', '\r', '\t']) {
                        child = format!("{path}['{key}']");
                    } else {
                        child = format!("{path}.{key}");
                    }
                    if (!self.base_declarations || required(kind).contains(&key.as_str()))
                        && known_field(kind, &key, seen.contains(&key))?
                    {
                        next = Shape::field(kind, &key);
                        seen.insert(key);
                    }
                }
            } else if let Shape::Array(item) = shape {
                next = match item {
                    "System.String" => Shape::Text(item),
                    "System.Int32" => Shape::Integer,
                    _ => Shape::Record(item),
                };
            }
            self.value(next, &child, depth)?;
            if self.probe.as_ref().is_some_and(|p| p.result.is_some()) {
                return Ok(());
            }
            index += 1;
        }
    }
}

struct Declaration {
    materials: Option<Vec<Option<String>>>,
    material_excludes: Option<Vec<Option<String>>>,
}

fn declaration(text: &str, path: &str) -> Result<Declaration> {
    declaration_for(text, path, "SL-003")
}

fn declaration_for(text: &str, path: &str, wanted: &str) -> Result<Declaration> {
    let invalid = || format!("invalid check material registration: {path}: {wanted}");
    let root = raw_document(text, Shape::Record(MANIFEST))?;
    if root.get() == "null" {
        return Err(invalid());
    }
    let doc = fields(text, root, MANIFEST, "$")?;
    let schema: Option<String> = serde_json::from_str(doc["schema"].get())
        .map_err(|_| conversion(text, doc["schema"], MANIFEST, "$.schema"))?;
    let checks: Option<Vec<Option<&RawValue>>> = serde_json::from_str(doc["checks"].get())
        .map_err(|_| conversion(text, doc["checks"], &format!("{DECLARATION}[]"), "$.checks"))?;
    let mut valid = schema.as_deref() == Some("ci-check-input-registration-v2");
    let mut seen = HashSet::new();
    let mut selected = None;
    for (index, item) in checks.ok_or_else(invalid)?.into_iter().enumerate() {
        let Some(raw) = item else {
            valid = false;
            continue;
        };
        let at = format!("$.checks[{index}]");
        let row = fields(text, raw, DECLARATION, &at)?;
        let id: Option<String> = serde_json::from_str(row["id"].get())
            .map_err(|_| conversion(text, row["id"], DECLARATION, &format!("{at}.id")))?;
        let list = |key: &str| -> Result<Option<Vec<Option<String>>>> {
            let values: Option<Vec<&RawValue>> =
                serde_json::from_str(row[key].get()).map_err(|_| {
                    conversion(text, row[key], "System.String[]", &format!("{at}.{key}"))
                })?;
            values
                .map(|items| {
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(i, v)| {
                            serde_json::from_str(v.get()).map_err(|_| {
                                conversion(text, v, "System.String", &format!("{at}.{key}[{i}]"))
                            })
                        })
                        .collect()
                })
                .transpose()
        };
        let check = Declaration {
            materials: list("materials")?,
            material_excludes: list("material_excludes")?,
        };
        if id.as_deref() == Some(wanted) {
            selected = Some(check);
        }
        valid &= id.is_some_and(|s| !s.trim().is_empty() && seen.insert(s));
    }
    if !valid {
        return Err(invalid());
    }
    selected.ok_or_else(|| format!("missing check material registration: {path}: {wanted}"))
}

fn published(
    snapshot: &Snapshot,
    managed: &Path,
    literals: &[String],
    hashes: &HashMap<String, String>,
) -> Result<indexmap::IndexMap<String, Arc<[u8]>>> {
    // Any observed analyzer excludes the published group. For individual
    // lock files only a real index entry reserves a missing local path.
    let enabled = literals.iter().any(|s| ANALYZERS.contains(&s.as_str()))
        && !snapshot.files.contains_key(super::git::PIN)
        && snapshot.files.contains_key(ANALYZER)
        && !ANALYZERS
            .iter()
            .any(|&p| snapshot.inventory.contains_key(p) || snapshot.files.contains_key(p));
    let mut result = indexmap::IndexMap::new();
    if !enabled && hashes.is_empty() {
        return Ok(result);
    }
    let mut analyzers = None;
    for p in literals.iter().filter(|p| !p.contains('*')) {
        let source = policy::material_source(
            snapshot.files.contains_key(p),
            snapshot.index_mode(p).is_some(),
            enabled && ANALYZERS.contains(&p.as_str()),
            hashes.contains_key(p),
        );
        let hash = match source {
            0 => continue,
            1 => {
                if analyzers.is_none() {
                    analyzers =
                        Some(analyzer_hashes(snapshot.text(ANALYZER)?).map_err(|e| {
                            format!("invalid analyzer declaration: {ANALYZER}: {e}")
                        })?);
                }
                analyzers
                    .as_ref()
                    .and_then(|a| a.get(p))
                    .ok_or("missing analyzer digest")?
            }
            2 => &hashes[p],
            _ => return Err(format!("registered input is absent: SL-003: {p}")),
        };
        result.insert(p.clone(), member(managed, p, hash, source == 1)?);
    }
    Ok(result)
}

type Materials = Vec<(String, Arc<[u8]>)>;
pub(super) fn read(snapshot: &Snapshot, managed: &Path) -> std::result::Result<Materials, Failure> {
    let path = registry(snapshot);
    let text = snapshot.text(path).map_err(|_| {
        Failure::Invalid(format!(
            "missing check material registration: {path}: SL-003"
        ))
    })?;
    select(snapshot, managed, path, text).map_err(|error| match error {
        Failure::Invalid(message) => Failure::Invalid(format!(
            "invalid check material registration: {path}: SL-003: {message}"
        )),
        other => other,
    })
}

fn selected_paths(bytes: &[u8]) -> std::result::Result<Vec<String>, Failure> {
    let selected: Option<Vec<Option<String>>> = serde_json::from_slice(bytes).map_err(|_| {
        Failure::Infrastructure("registered check material selector returned invalid JSON".into())
    })?;
    let invalid = || {
        Failure::Infrastructure(
            "registered check material selector returned an invalid path array".into(),
        )
    };
    let paths = selected
        .and_then(|values| values.into_iter().collect::<Option<Vec<_>>>())
        .ok_or_else(invalid)?;
    if !paths
        .windows(2)
        .all(|pair| pair[0].encode_utf16().cmp(pair[1].encode_utf16()).is_lt())
    {
        return Err(invalid());
    }
    Ok(paths)
}

fn select(
    snapshot: &Snapshot,
    managed: &Path,
    path: &str,
    text: &str,
) -> std::result::Result<Materials, Failure> {
    let check = declaration(text, path)?;
    select_registered(snapshot, managed, path, text, check, "SL-003")
}

// Both readers validate the complete declaration before consulting installed
// materials. Only SL-015 authenticates TOWER membership under a physical pin.
fn select_registered(
    snapshot: &Snapshot,
    managed: &Path,
    path: &str,
    text: &str,
    check: Declaration,
    id: &str,
) -> std::result::Result<Materials, Failure> {
    let (includes, include) = patterns_for(check.materials, id)?;
    let (excludes, exclude) = patterns_for(check.material_excludes, id)?;
    for path in includes.iter().filter(|p| !p.contains('*')) {
        if exclude.iter().any(|e| e.matches(path)) {
            return Err(format!(
                "conflicting required registered input and exclusion: {id}: {path}"
            )
            .into());
        }
    }
    let issued = if id == "SL-015" {
        formula::members(snapshot, managed, path, text, &includes)?
    } else {
        let hashes = if path == REGISTRY
            && policy::rule_material_lookup(
                snapshot.files.contains_key(super::git::PIN),
                snapshot.index_mode(super::git::PIN).is_some(),
            ) {
            published_hashes(text)?
        } else {
            HashMap::new()
        };
        published(snapshot, managed, &includes, &hashes)?
    };
    let available = snapshot.files.keys().chain(issued.keys());
    let paths = if let Ok(selector) = std::env::var("TRURETURING_CHECK_MATERIALS")
        && !selector.is_empty()
    {
        if !Path::new(&selector).is_absolute() {
            return Err(Failure::Infrastructure(
                "registered check material selector needs an absolute executable path".into(),
            ));
        }
        let data = json!({"paths":available.collect::<Vec<_>>(),"materials":includes,"material_excludes":excludes});
        let request = if id == "SL-015" {
            super::managed_json::encode(&data).map_err(Failure::Infrastructure)?
        } else {
            data.to_string().into_bytes()
        };
        let result = process::helper(
            &managed.join(""),
            &selector,
            &["registered-check-materials", id],
            &request,
            process::GIT_LIMIT,
        )
        .map_err(Failure::Infrastructure)?;
        let err = String::from_utf8_lossy(&result.error);
        if result.code == 1 {
            return Err(err.strip_suffix('\n').unwrap_or(&err).to_owned().into());
        }
        if result.code != 0 {
            return Err(Failure::Infrastructure(format!(
                "registered check material selector failed ({}): {}",
                result.code,
                err.trim_end()
            )));
        }
        selected_paths(&result.data)?
    } else {
        for name in includes.iter().filter(|p| !p.contains('*')) {
            if !snapshot.files.contains_key(name) && !issued.contains_key(name) {
                return Err(format!("registered input is absent: {id}: {name}").into());
            }
        }
        let mut selected: Vec<_> = available
            .filter(|p| {
                include.iter().any(|i| i.matches(p)) && !exclude.iter().any(|e| e.matches(p))
            })
            .cloned()
            .collect();
        selected.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        selected
    };
    paths
        .into_iter()
        .map(|path| {
            let body = if let Some(file) = snapshot.files.get(&path) {
                file.body.clone().unwrap_or_default()
            } else {
                issued.get(&path).cloned().ok_or_else(|| {
                    Failure::Infrastructure(
                        "registered check material selector returned an invalid path array".into(),
                    )
                })?
            };
            Ok((path, body))
        })
        .collect()
}

pub(super) const ENGINEERING: &str = "Meta/engineering-projects.json";
const BINDING: &str = "Meta/ReportProducers/source-rule-build-inputs.json";
const PROFILE: &str = "Meta/current-admission/mise.toml";
// Walk properties in wire order. A bad value in a declaration can precede
// an absent required field in its parent. Base data skips unconsumed fields.
fn read_engineering(text: &str, kind: &'static str) -> Result<Value> {
    let shape = Shape::Record(kind);
    raw_document(text, shape)?;
    Prefix {
        evidence: false,
        text,
        rest: text,
        original: None,
        formula_path: None,
        base_declarations: kind == BASE,
        probe: None,
    }
    .value(shape, "$", 0)?;
    serde_json::from_str(text).map_err(|e| e.to_string())
}

fn engineering_document(text: &str) -> Result<Value> {
    read_engineering(text, TOP)
}

fn source_patterns(value: &Value, project: &str) -> Result<()> {
    let invalid = || format!("missing or duplicate registered source patterns: {project}");
    let items = value.as_array().ok_or_else(invalid)?;
    let mut seen = HashSet::new();
    if items.iter().any(|item| !seen.insert(item.as_str())) {
        return Err(invalid());
    }
    for item in items {
        let p = item.as_str().unwrap_or_default();
        if !p.ends_with(".cs") || p.contains(':') {
            return Err(format!("invalid registered source pattern: {project}: {p}"));
        }
        Pattern::parse(p, true)
            .map_err(|e| format!("invalid engineering project registration: {e}"))?;
    }
    Ok(())
}

fn validate_declarations(rows: &[&Value]) -> Result<()> {
    let projects: Vec<_> = rows.iter().map(|row| {
        if row.is_null() {return Value::Null;}
        let owner = &row["owner"];
        let owner = if owner.is_null() {Value::Null} else {
            json!({"Path":owner["path"],"Assembly":owner["assembly"]})
        };
        json!({
            "Path":row["path"], "Assembly":row["assembly"], "Role":row["role"],
            "References":row["references"], "Owner":owner,
            "OwnedTestAssembly":row["owned_test_assembly"], "TestPartition":row["test_partition"]
        })
    }).collect();
    let wire = Value::Array(projects)
        .to_string()
        .encode_utf16()
        .collect::<Vec<_>>();
    let result = engineering::evaluate(2, &wire);
    if result != 0 {
        let row = rows
            .get((result >> 8) as usize)
            .ok_or("invalid engineering declaration decision")?;
        let reason = match result & 255 {
            1 => "invalid or duplicate engineering project registration",
            2 => "invalid engineering identity or role",
            3 => "invalid registered owned test identity",
            4 => "invalid registered production owner",
            5 => "invalid registered test partition",
            6 => "invalid or duplicate registered project reference",
            _ => return Err("unknown engineering declaration decision".into()),
        };
        return Err(format!(
            "{reason}: {}",
            row["path"].as_str().unwrap_or_default()
        ));
    }
    Ok(())
}

/// Parse only the declaration fields consumed by the protected snapshot.
/// The installed reader allows older or newer non-topology fields here.
pub(super) fn base_declarations(text: &str) -> Result<Vec<Value>> {
    let mut doc = read_engineering(text, BASE)
        .map_err(|e| format!("invalid base engineering declaration: {e}"))?;
    let invalid = "invalid base engineering declaration version or projects";
    if doc["version"] != 1 {
        return Err(invalid.into());
    }
    let rows = doc["projects"].as_array_mut().ok_or(invalid)?;
    validate_declarations(&rows.iter().collect::<Vec<_>>())?;
    Ok(std::mem::take(rows))
}

fn validate(doc: &Value) -> Result<()> {
    let invalid = "invalid engineering project registration version or projects";
    if doc["version"] != 1 || !doc["projects"].is_array() || !doc["historical_projects"].is_array()
    {
        return Err(invalid.into());
    }
    let inputs = doc["rule_build_inputs"]
        .to_string()
        .encode_utf16()
        .collect::<Vec<_>>();
    if engineering::evaluate(1, &inputs) != 0 {
        return Err("invalid or duplicate input registration: rule_build_inputs".into());
    }
    let rows: Vec<_> = ["projects", "historical_projects"]
        .iter()
        .flat_map(|key| doc[*key].as_array().into_iter().flatten())
        .collect();
    validate_declarations(&rows)?;
    for row in rows {
        let path = row["path"].as_str().ok_or(invalid)?;
        source_patterns(&row["include"], path)?;
        source_patterns(&row["exclude"], path)?;
        let namespace = row["root_namespace"].as_str().unwrap_or_default();
        if !namespace.split('.').all(|part| {
            let mut bytes = part.bytes();
            bytes
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        }) {
            return Err(format!(
                "invalid registered root_namespace: {path}: {namespace}"
            ));
        }
        source_patterns(&row["namespace_exclude"], path)?;
        let exceptions = &row["global_namespace_exceptions"];
        source_patterns(exceptions, path)?;
        if exceptions
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| p.as_str().is_some_and(|s| s.contains('*')))
        {
            return Err(format!(
                "registered global namespace exceptions must be exact source paths: {path}"
            ));
        }
    }
    Ok(())
}
pub(super) fn engineering_manifest(snapshot: &Snapshot) -> Result<Value> {
    let text = snapshot
        .text(ENGINEERING)
        .map_err(|_| format!("missing engineering project registration: {ENGINEERING}"))?;
    let doc = engineering_document(text)
        .map_err(|e| format!("invalid engineering project registration: {e}"))?;
    validate(&doc)?;
    Ok(doc)
}

pub(super) fn build_inputs(snapshot: &Snapshot, managed: &Path) -> Result<HashSet<String>> {
    let retirement = policy::use_rule_binding(
        snapshot.files.contains_key(super::git::PIN),
        snapshot.inventory.contains_key(BINDING),
    );
    let regular = |p: &str| {
        snapshot
            .files
            .get(p)
            .is_some_and(|f| matches!(f.mode, "100644" | "100755") && f.body.is_some())
    };
    if retirement && !regular(BINDING) {
        return Err(format!(
            "invalid protected rule build input binding: {BINDING}"
        ));
    }
    if retirement
        && !snapshot
            .files
            .get(ENGINEERING)
            .is_some_and(|f| f.body.is_some())
    {
        return Err(format!(
            "missing engineering project registration: {ENGINEERING}"
        ));
    }
    let doc = engineering_manifest(snapshot)?;
    if retirement && (!regular(PROFILE) || snapshot.index_mode(PROFILE) != Some("100644")) {
        return Err(format!(
            "registered admission profile is absent or not a tracked regular file: {PROFILE}"
        ));
    }
    let binding = if retirement {
        // Never substitute a packaged material for an unread file. The
        // snapshot may include files outside the tracked inventory.
        let inventoried: Vec<_> = snapshot
            .inventory
            .keys()
            .chain(snapshot.files.keys())
            .collect();
        json!({"binding":snapshot.text(BINDING)?,"inventoried":inventoried})
    } else {
        Value::Null
    };
    let paths: Vec<_> = snapshot
        .files
        .keys()
        .filter(|p| !retirement || regular(p))
        .collect();
    let request: RuleBuildInputs = serde_json::from_value(
        json!({"inputs":doc["rule_build_inputs"],"paths":paths,"retirement":binding}),
    )
    .map_err(|e| e.to_string())?;
    let selected = request.select(managed.parent().ok_or("missing installation directory")?)?;
    let set: HashSet<_> = selected.iter().cloned().collect();
    if retirement {
        let expected = doc["rule_build_inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain([ENGINEERING, BINDING, PROFILE])
            .collect::<HashSet<_>>();
        if set.len() != selected.len()
            || set.len() != expected.len()
            || !expected.iter().all(|&p| set.contains(p))
        {
            return Err("rule build input selector returned an invalid selection".into());
        }
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{report_sources::sha256_hex, source_entry::snapshot::Entry};
    use std::os::unix::fs::symlink;

    const OPEN: &str = "Expected depth to be zero at the end of the JSON payload. There is an open JSON object or array that should be closed.";

    #[test]
    fn document_token_errors_keep_offsets_and_defer_value_transcoding() {
        let diagnostic = document(r#"{"a":"\q"}"#).unwrap_err();
        assert_eq!(
            diagnostic,
            "'q' is an invalid escapable character within a JSON string. The string should be correctly escaped. LineNumber: 0 | BytePositionInLine: 7."
        );
        assert!(document(r#"{"ignored":"\ud800"}"#).is_ok());
        assert_eq!(
            document_string(br#""\\udfff""#).unwrap().as_deref(),
            Some(r"\udfff")
        );
        assert_eq!(
            document_string(br#""\ud83d\ude80""#).unwrap().as_deref(),
            Some("🚀")
        );
        assert_eq!(
            document_string(br#""\udfff""#).unwrap_err(),
            "Cannot read invalid UTF-16 JSON text as string. Invalid surrogate value: '0xDFFF'."
        );
        let missing =
            "Cannot read incomplete UTF-16 JSON text as string with missing low surrogate.";
        assert_eq!(document_string(br#""\ud801a""#).unwrap_err(), missing);
        assert!(document(r#"{"\ud800":1}"#).is_ok());
    }

    #[test]
    fn truncated_registration_keeps_the_finding_and_byte_position() {
        for path in [REGISTRY, RELEASE_REGISTRY] {
            let mut snapshot = Snapshot::default();
            snapshot.files.insert(
                path.into(),
                super::super::snapshot::Entry {
                    body: Some(Arc::from(&b"{"[..])),
                    identity: None,
                    mode: "100644",
                },
            );
            let Err(Failure::Invalid(error)) = read(&snapshot, Path::new("")) else {
                panic!("expected a blocking SL-003 finding");
            };
            assert_eq!(
                error,
                format!(
                    "invalid check material registration: {path}: SL-003: {OPEN} Path: $ | LineNumber: 0 | BytePositionInLine: 1."
                )
            );
        }
        for (input, path, line, column) in [
            ("{\r\n  ", "$", 1, 2),
            (r#"{"schema":"中""#, "$", 0, 15),
            (r#"{"checks":[{"id":"SL-003""#, "$.checks[0]", 0, 25),
            (
                r#"{"checks":[{"materials":["a""#,
                "$.checks[0].materials[1]",
                0,
                28,
            ),
            (r#"{"a":[{"n":"#, "$.a", 0, 11),
        ] {
            assert_eq!(
                declaration(input, REGISTRY).err().unwrap(),
                format!("{OPEN} Path: {path} | LineNumber: {line} | BytePositionInLine: {column}.")
            );
        }
    }

    #[test]
    fn truncated_registration_respects_the_first_unreadable_token() {
        for (input, expected) in [
            (
                r#"{"checks":[null,"#,
                "Expected start of a property name or value, but instead reached end of data. Path: $.checks[1] | LineNumber: 0 | BytePositionInLine: 15.",
            ),
            (
                r#"{"schema":"a"#,
                "Expected end of string, but instead reached end of data. Path: $.schema | LineNumber: 0 | BytePositionInLine: 12.",
            ),
            (
                r#"{"schema""#,
                "Expected a value, but instead reached end of data. Path: $ | LineNumber: 0 | BytePositionInLine: 9.",
            ),
            (
                r#"{"schema":tru"#,
                "'tru' is an invalid JSON literal. Expected the literal 'true'. Path: $.schema | LineNumber: 0 | BytePositionInLine: 13.",
            ),
            (
                r#"{"schema":1"#,
                "'1' is an invalid end of a number. Expected a delimiter. Path: $.schema | LineNumber: 0 | BytePositionInLine: 11.",
            ),
            (
                r#"{"schema":1e-"#,
                "Expected a digit ('0'-'9'), but instead reached end of data. Path: $.schema | LineNumber: 0 | BytePositionInLine: 13.",
            ),
            (
                r#"{"schema":1,"#,
                "The JSON value could not be converted to StrataLint.Engine.RegisteredCheckMaterials+Manifest. Path: $.schema | LineNumber: 0 | BytePositionInLine: 11.",
            ),
            (
                r#"{"schema":null,"schema":"#,
                "Duplicate property 'schema' encountered during deserialization of type 'StrataLint.Engine.RegisteredCheckMaterials+Manifest'.",
            ),
            (
                r#"{"checks":[{}"#,
                "JSON deserialization for type 'StrataLint.Engine.RegisteredCheckMaterials+MaterialDeclaration' was missing required properties including: 'id', 'materials', 'material_excludes'.",
            ),
        ] {
            assert_eq!(
                declaration(input, REGISTRY).err().unwrap(),
                expected,
                "{input}"
            );
        }
        let valid = r#"{"schema":"ci-check-input-registration-v2","checks":[{"id":"SL-003","materials":[],"material_excludes":[]}]}"#;
        assert!(declaration(valid, REGISTRY).is_ok());
    }

    #[test]
    fn analyzer_document_omits_the_serializer_path_but_engineering_keeps_it() {
        assert_eq!(
            analyzer_hashes(r#"{"files":{"#).unwrap_err(),
            format!("{OPEN} LineNumber: 0 | BytePositionInLine: 10.")
        );
        assert_eq!(
            engineering_document(r#"{"projects":[{"owner":{"path":"hey""#).unwrap_err(),
            format!("{OPEN} Path: $.projects[0].owner | LineNumber: 0 | BytePositionInLine: 35.")
        );
        assert_eq!(
            engineering_document(r#"{"projects":[{}"#).unwrap_err(),
            format!(
                "JSON deserialization for type '{ROW}' was missing required properties including: 'include', 'exclude', 'root_namespace', 'namespace_exclude', 'global_namespace_exceptions'."
            )
        );
    }

    #[test]
    fn registration_is_an_object_and_nullable_members_are_required() {
        let text = r#"{"schema":"ci-check-input-registration-v2","checks":[["SL-003",[],[]]]}"#;
        let error = declaration(text, REGISTRY).err().unwrap();
        assert!(error.contains("Path: $.checks[0]"));
        let missing = r#"{"schema":"ci-check-input-registration-v2","checks":[{"id":"SL-003","materials":[]}]}"#;
        assert!(
            declaration(missing, REGISTRY)
                .err()
                .unwrap()
                .ends_with("including: 'material_excludes'.")
        );
        let null = missing.replace(
            "\"materials\":[]",
            "\"materials\":[],\"material_excludes\":null",
        );
        assert!(
            declaration(&null, REGISTRY)
                .unwrap()
                .material_excludes
                .is_none()
        );
    }

    const CLI_LOCK: &str = "tools/StrataLint.Cli/packages.lock.json";

    fn entry(body: &[u8]) -> Entry {
        Entry {
            body: Some(body.into()),
            mode: "100644",
            identity: None,
        }
    }

    fn capacity_materials(snapshot: &Snapshot, managed: &Path) -> Result<Materials> {
        read(snapshot, managed).map_err(|e| match e {
            Failure::Invalid(m) => m,
            Failure::Infrastructure(m) => panic!("{m}"),
        })
    }

    #[test]
    fn globs_do_not_issue_members_and_missing_literals_keep_declaration_order() {
        let engine = "tools/StrataLint.Engine/packages.lock.json";
        let package = tempfile::tempdir().unwrap();
        let managed = package.path();
        let lock = managed.join("CheckMaterials").join(CLI_LOCK);
        fs::create_dir_all(lock.parent().unwrap()).unwrap();
        let raw = b"{}\n";
        fs::write(&lock, raw).unwrap();
        let select = |paths: &[&str], local: bool| {
            let mut now = Snapshot::default();
            now.files.insert(ANALYZER.into(), entry(b"bad declaration"));
            let registry = json!({
                "schema":"ci-check-input-registration-v2",
                "checks":[{"id":"SL-003","materials": paths,"material_excludes":[]}],
                "published_materials":{(CLI_LOCK):sha256_hex(raw)}
            });
            now.files
                .insert(REGISTRY.into(), entry(registry.to_string().as_bytes()));
            if local {
                now.files.insert(engine.into(), entry(b"local"));
            }
            capacity_materials(&now, managed)
        };
        let glob = "tools/*/packages.lock.json";
        let analyzers = "tools/Architecture/*.txt";
        let items = select(&[glob, analyzers], true).unwrap();
        assert_eq!(items, [(engine.into(), Arc::from(b"local".as_slice()))]);
        let items = select(&[glob, analyzers, CLI_LOCK], false).unwrap();
        assert_eq!(items, [(CLI_LOCK.into(), Arc::from(raw.as_slice()))]);

        fs::write(&lock, b"corrupt").unwrap();
        for missing in [engine, "tools/TOWER.yaml", "tools/Architecture/Other.txt"] {
            assert_eq!(
                select(&[missing, CLI_LOCK, ANALYZERS[0]], false).unwrap_err(),
                format!(
                    "invalid check material registration: {REGISTRY}: SL-003: registered input is absent: SL-003: {missing}"
                )
            );
        }
        assert_eq!(
            select(&[CLI_LOCK, engine], false).unwrap_err(),
            format!(
                "invalid check material registration: {REGISTRY}: SL-003: invalid published material: {CLI_LOCK}: published member SHA-256 mismatch"
            )
        );
    }

    #[test]
    fn local_and_published_locks_are_selected_independently() {
        use crate::source_entry::git::PIN;
        let engine = "tools/StrataLint.Engine/packages.lock.json";
        let package = tempfile::tempdir().unwrap();
        let managed = package.path();
        let lock = managed.join("CheckMaterials").join(engine);
        fs::create_dir_all(lock.parent().unwrap()).unwrap();
        let raw = b"{}\r\n";
        fs::write(lock, raw).unwrap();
        let snapshot = |paths: &[&str]| {
            let registry = json!({
                "schema":"ci-check-input-registration-v2",
                "checks":[{"id":"SL-003","materials":paths,"material_excludes":[]}],
                "published_materials":{(CLI_LOCK):"0".repeat(64),(engine):sha256_hex(raw)}
            });
            let mut now = Snapshot::default();
            now.files
                .insert(REGISTRY.into(), entry(registry.to_string().as_bytes()));
            now
        };
        let mut tracked = snapshot(&[CLI_LOCK, engine]);
        tracked.files.insert(CLI_LOCK.into(), entry(b"tracked\n"));
        let files = capacity_materials(&tracked, managed).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].0, CLI_LOCK);
        assert!(Arc::ptr_eq(
            &files[0].1,
            tracked.files[CLI_LOCK].body.as_ref().unwrap()
        ));
        assert_eq!(files[0].1.as_ref(), b"tracked\n");
        assert_eq!(files[1].0, engine);
        assert_eq!(std::str::from_utf8(&files[1].1).unwrap(), "{}\r\n");
        assert!(!tracked.files.contains_key(engine));
        assert!(tracked.inventory.is_empty());

        let mut now = snapshot(&[engine]);
        let missing = format!(
            "invalid check material registration: {REGISTRY}: SL-003: registered input is absent: SL-003: {engine}"
        );
        now.inventory.insert(engine.into(), Some("100644".into()));
        assert_eq!(capacity_materials(&now, managed).unwrap_err(), missing);
        now.inventory.clear();
        now.files.insert(PIN.into(), entry(b"{}"));
        assert_eq!(capacity_materials(&now, managed).unwrap_err(), missing);
        now.files.insert(engine.into(), entry(b"historical\n"));
        let files = capacity_materials(&now, managed).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, engine);
        assert!(Arc::ptr_eq(
            &files[0].1,
            now.files[engine].body.as_ref().unwrap()
        ));
        assert_eq!(files[0].1.as_ref(), b"historical\n");
    }

    const ENGINE_LOCK: &str = "tools/StrataLint.Engine/packages.lock.json";

    fn restored_rule_build_snapshot(managed: &Path) -> Snapshot {
        let mut doc = engineering_fixture();
        doc["rule_build_inputs"] = json!(["Meta/tools-release.json", ".editorconfig", ENGINE_LOCK]);
        let registration = doc.to_string();
        let mut now = Snapshot::default();
        for (path, text) in [
            (ENGINEERING, registration.as_str()),
            (BINDING, r#"{"schema":"source-rule-build-inputs-v1"}"#),
            (PROFILE, "test profile"),
            (".editorconfig", "root = true"),
        ] {
            now.files.insert(path.into(), entry(text.as_bytes()));
            now.inventory.insert(path.into(), Some("100644".into()));
        }
        let profile = now.files[PROFILE].body.take();
        assert_eq!(
            build_inputs(&now, managed).unwrap_err(),
            format!(
                "registered admission profile is absent or not a tracked regular file: {PROFILE}"
            )
        );
        now.files[PROFILE].body = profile;
        now
    }

    fn check_rule_changes(inputs: &HashSet<String>) {
        use crate::{coordinates, git_release};

        let expected = [
            "Meta/tools-release.json",
            ".editorconfig",
            ENGINE_LOCK,
            "Meta/engineering-projects.json",
            "Meta/ReportProducers/source-rule-build-inputs.json",
            "Meta/current-admission/mise.toml",
        ];
        assert_eq!(inputs, &HashSet::from(expected.map(str::to_owned)));
        for (status, kind) in [("A", 0), ("M", 1)] {
            for path in expected.into_iter().chain([
                "Meta/local-gate/mise.toml",
                "Meta/inspector-manifests/mise.toml",
            ]) {
                let raw = format!("{status}\0{path}\0");
                let changes = git_release::status(raw.as_bytes()).unwrap();
                assert_eq!(changes.get(path), Some(&kind));
                let mask = changes.keys().fold(0, |mask, name| {
                    coordinates::source_impact(name, mask, inputs.contains(name))
                });
                assert_eq!(mask & 1 != 0, expected.contains(&path), "{status} {path}");
            }
        }
    }

    fn check_inventoried_engine_lock(mut now: Snapshot, managed: &Path) {
        now.inventory
            .insert(ENGINE_LOCK.into(), Some("100644".into()));
        now.files.insert(ENGINE_LOCK.into(), entry(b"{}"));
        let local = build_inputs(&now, managed).unwrap();
        check_rule_changes(&local);

        let absent = format!(
            "registered rule build input is absent: {ENGINE_LOCK} (registration {ENGINEERING})"
        );
        let lock = now.files.shift_remove(ENGINE_LOCK).unwrap();
        assert_eq!(build_inputs(&now, managed).unwrap_err(), absent);
        now.files.insert(ENGINE_LOCK.into(), lock);
        assert_eq!(build_inputs(&now, managed).unwrap(), local);

        let body = now.files[ENGINE_LOCK].body.take();
        assert_eq!(build_inputs(&now, managed).unwrap_err(), absent);
        now.files[ENGINE_LOCK].body = body;
        assert_eq!(build_inputs(&now, managed).unwrap(), local);
    }

    #[test]
    fn unread_admission_profile_precedes_published_lock_verification() {
        let package = tempfile::tempdir().unwrap();
        let managed = package.path().join("managed");
        let lock = managed.join("RuleBuildInputs/packages.lock.json");
        fs::create_dir_all(lock.parent().unwrap()).unwrap();
        fs::write(lock, b"wrong lock").unwrap();

        let now = restored_rule_build_snapshot(&managed);
        assert_eq!(
            build_inputs(&now, &managed).unwrap_err(),
            format!("invalid published rule build input: {ENGINE_LOCK}: SHA-256 mismatch")
        );
        check_inventoried_engine_lock(now, &managed);
    }

    // The two registrations are unmodified inputs from trureturing 5d8e06d4.
    // Compare the bytes with the independent release, not the staging directory.
    #[test]
    #[ignore = "requires the installed admission package"]
    fn installed_registered_materials_contract() {
        use crate::source_entry::{git::PIN, rules};
        use std::path::PathBuf;
        let root = PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap());
        let managed = root.join("installed/managed");
        let reference = root.join("reference/managed");
        let mut now = Snapshot::default();
        let mut put = |path: &str, body: &[u8]| {
            now.files.insert(path.into(), entry(body));
        };
        put(
            REGISTRY,
            include_bytes!("../../tests/fixtures/ci-checks.json"),
        );
        put(
            ANALYZER,
            include_bytes!("../../tests/fixtures/managed-analyzer-inputs.json"),
        );
        for name in [
            "global.json",
            "Directory.Build.props",
            "Directory.Packages.props",
            ".editorconfig",
            ".config/mise/conf.d/reg-interface.toml",
            ".config/mise/conf.d/reg-workspace.toml",
            "Reg/lakefile.toml",
            "Reg/lake-manifest.json",
            "Meta/domains.yaml",
        ] {
            put(name, format!("{name}\r\n").as_bytes());
        }
        let verify = |snapshot: &Snapshot| {
            for (formula, result) in [
                (false, read(snapshot, &managed)),
                (true, formula_inputs(snapshot, &managed)),
            ] {
                let entries = result.unwrap_or_else(|e| match e {
                    Failure::Invalid(m) | Failure::Infrastructure(m) => panic!("{m}"),
                });
                let mut expected: Vec<&str> = snapshot
                    .files
                    .keys()
                    .map(String::as_str)
                    .filter(|path| {
                        formula
                            || !path.starts_with(".config/") && ![REGISTRY, ANALYZER].contains(path)
                    })
                    .chain(ANALYZERS)
                    .chain(
                        PUBLISHED
                            .into_iter()
                            .filter(|p| formula || *p != "tools/TOWER.yaml"),
                    )
                    .collect();
                expected.sort_unstable();
                assert_eq!(expected.len(), if formula { 20 } else { 15 });
                assert_eq!(
                    entries.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
                    expected
                );
                for (path, body) in entries {
                    if let Some(local) = snapshot.files.get(&path) {
                        assert_eq!(body.as_ref(), local.bytes(), "{path}");
                    } else {
                        let member = if ANALYZERS.contains(&path.as_str()) {
                            reference
                                .join("Scripting")
                                .join(Path::new(&path).file_name().unwrap())
                        } else {
                            reference.join("CheckMaterials").join(&path)
                        };
                        assert_eq!(body.as_ref(), fs::read(member).unwrap(), "{path}");
                    }
                }
            }
        };
        verify(&now);
        let expected = capacity_materials(&now, &managed).unwrap();
        assert!(rules::current_capacity(&now, &managed).unwrap().is_empty());
        let mut registration: Value = serde_json::from_str(now.text(REGISTRY).unwrap()).unwrap();
        let hashes = registration["published_materials"].as_object_mut().unwrap();
        assert!(hashes.remove("tools/TOWER.yaml").is_some());
        assert_eq!(hashes.len(), 5);
        let original = now
            .files
            .insert(REGISTRY.into(), entry(registration.to_string().as_bytes()))
            .unwrap();
        assert_eq!(capacity_materials(&now, &managed).unwrap(), expected);
        assert!(rules::current_capacity(&now, &managed).unwrap().is_empty());
        now.files.insert(REGISTRY.into(), original);
        now.inventory.insert(PIN.into(), None);
        now.inventory.insert(CLI_LOCK.into(), None);
        verify(&now);
        for key in [CLI_LOCK, PIN] {
            now.inventory.insert(key.into(), Some("100644".into()));
            assert!(matches!(read(&now,&managed),Err(Failure::Invalid(m))
                if m == format!("invalid check material registration: {REGISTRY}: SL-003: registered input is absent: SL-003: {CLI_LOCK}")));
            assert!(
                matches!(formula_inputs(&now,&managed),Err(Failure::Invalid(m))
                if m == format!("invalid check material registration: {REGISTRY}: SL-015: registered input is absent: SL-015: {CLI_LOCK}"))
            );
            now.inventory.insert(key.into(), None);
        }
        now.inventory.clear();
        // Bad analyzer declarations must fail through both actual consumers.
        let original = now.files[ANALYZER].body.clone();
        let declaration: Value = serde_json::from_str(now.text(ANALYZER).unwrap()).unwrap();
        let main = ANALYZERS[0];
        let valid = declaration.to_string();
        let hash = declaration["files"][main].as_str().unwrap();
        // Keep duplicate properties in the input to the declaration reader.
        let extra =
            |key: &str| valid.replace(r#""files":{"#, &format!(r#""files":{{"{key}":"{hash}","#));
        let invalid = format!("invalid or duplicate analyzer digest: {main}");
        let mut incomplete = declaration.clone();
        incomplete["files"].as_object_mut().unwrap().remove(main);
        for (document, reason) in [
            (
                valid.replace("inputs-v1", "inputs-v2"),
                "expected managed-analyzer-inputs-v1 with files",
            ),
            (
                valid.replace(hash, &hash.to_ascii_uppercase()),
                invalid.as_str(),
            ),
            (extra(main), invalid.as_str()),
            (
                extra("other.txt"),
                "invalid or duplicate analyzer digest: other.txt",
            ),
            (
                incomplete.to_string(),
                "expected all three analyzer digests",
            ),
        ] {
            now.files.get_mut(ANALYZER).unwrap().body = Some(document.into_bytes().into());
            for (id, result) in [
                ("SL-003", read(&now, &managed)),
                ("SL-015", formula_inputs(&now, &managed)),
            ] {
                let expected = format!(
                    "invalid check material registration: {REGISTRY}: {id}: invalid analyzer declaration: {ANALYZER}: {reason}"
                );
                assert!(
                    matches!(result, Err(Failure::Invalid(message)) if message == expected),
                    "{id}"
                );
            }
        }
        now.files.get_mut(ANALYZER).unwrap().body = original;
        verify(&now);
        assert_eq!(now.files.len(), 11);
        assert!(now.files.keys().all(|name| !name.starts_with("tools/")));

        let source = restored_rule_build_snapshot(&managed);
        check_rule_changes(&build_inputs(&source, &managed).unwrap());
        check_inventoried_engine_lock(source, &managed);
    }

    #[test]
    fn published_lock_rejects_missing_empty_and_linked_members_then_recovers() {
        let package = tempfile::tempdir().unwrap();
        let root = package.path();
        let file = root.join("CheckMaterials").join(CLI_LOCK);
        let dir = file.parent().unwrap();
        fs::create_dir_all(dir).unwrap();
        let bytes = b"{}\r\n";
        let hash = sha256_hex(bytes);
        let read = || member(root, CLI_LOCK, &hash, false);
        let missing = format!(
            "invalid published material: {CLI_LOCK}: missing, empty or non-regular published member"
        );
        assert_eq!(read().unwrap_err(), missing);
        fs::write(&file, b"").unwrap();
        assert_eq!(read().unwrap_err(), missing);

        fs::write(&file, bytes).unwrap();
        let saved = root.join("saved");
        for target in [file.as_path(), dir] {
            fs::rename(target, &saved).unwrap();
            symlink(&saved, target).unwrap();
            assert_eq!(read().unwrap_err(), missing, "{}", target.display());
            fs::remove_file(target).unwrap();
            fs::rename(&saved, target).unwrap();
        }

        fs::write(&file, b"\xff").unwrap();
        assert_eq!(
            read().unwrap_err(),
            format!("invalid published material: {CLI_LOCK}: published member SHA-256 mismatch")
        );
        fs::write(&file, bytes).unwrap();
        assert_eq!(read().unwrap().as_ref(), bytes);
    }

    #[test]
    fn published_lock_reports_the_invalid_byte_after_digest_verification() {
        let package = tempfile::tempdir().unwrap();
        let file = package.path().join("CheckMaterials").join(CLI_LOCK);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let bytes = b"\xff";
        fs::write(file, bytes).unwrap();
        assert_eq!(
            member(package.path(), CLI_LOCK, &sha256_hex(bytes), false).unwrap_err(),
            format!(
                "invalid published material: {CLI_LOCK}: Unable to translate bytes [FF] at index 0 from specified code page to Unicode."
            )
        );
    }

    #[test]
    fn published_analyzer_reports_truncated_utf8_at_the_original_byte_offset() {
        let package = tempfile::tempdir().unwrap();
        let path = "tools/Architecture/BannedSymbols.txt";
        let file = package.path().join("Scripting/BannedSymbols.txt");
        fs::create_dir(file.parent().unwrap()).unwrap();
        let read = |bytes: &[u8]| {
            fs::write(&file, bytes).unwrap();
            member(package.path(), path, &sha256_hex(bytes), true)
        };
        assert_eq!(
            read(b"\xc3\xa9\xe2\x82").unwrap_err(),
            format!(
                "invalid published analyzer material: {path}: Unable to translate bytes [E2][82] at index 2 from specified code page to Unicode."
            )
        );
        let restored = b"\xc3\xa9\xe2\x82\xac\n";
        assert_eq!(read(restored).unwrap().as_ref(), restored);
    }

    #[test]
    fn published_members_keep_duplicates_and_the_first_error() {
        let invalid = |text: &str| match published_hashes(text) {
            Err(Failure::Invalid(message)) => message,
            _ => panic!("expected an invalid declaration: {text}"),
        };
        let first = r#"{"published_materials":{"z":false,"a":false}}"#;
        assert_eq!(invalid(first), "unknown published_materials path: z");
        assert_eq!(
            invalid(r#"{"published_materials":[]}"#),
            "published_materials must be an object"
        );
        let repeated = r#"{"published_materials":null,"published_materials":{}}"#;
        assert_eq!(
            invalid(repeated),
            "duplicate published_materials declaration"
        );
        let entry = format!(r#""{}":"{}""#, PUBLISHED[0], "0".repeat(64));
        let text = format!(r#"{{"published_materials":{{{entry},{entry}}}}}"#);
        assert_eq!(
            invalid(&text),
            format!(
                "invalid or duplicate published_materials digest: {}",
                PUBLISHED[0]
            )
        );
        let entry = format!(r#""{}":"{}""#, ANALYZERS[0], "a".repeat(64));
        let text =
            format!(r#"{{"schema":"managed-analyzer-inputs-v1","files":{{{entry},{entry}}}}}"#);
        assert_eq!(
            analyzer_hashes(&text).unwrap_err(),
            format!("invalid or duplicate analyzer digest: {}", ANALYZERS[0])
        );
    }

    #[test]
    fn selector_requires_non_null_strict_utf16_order() {
        for bytes in [
            &b"null"[..],
            b"[null]",
            br#"["x","x"]"#,
            br#"["\ue000","\ud800\udc00"]"#,
        ] {
            assert!(
                matches!(selected_paths(bytes),Err(Failure::Infrastructure(message)) if message.ends_with("invalid path array"))
            );
        }
        assert!(
            matches!(selected_paths(b"[3]"),Err(Failure::Infrastructure(message)) if message.ends_with("invalid JSON"))
        );
        assert!(selected_paths(br#"["\ud800\udc00","\ue000"]"#).is_ok());
    }

    #[test]
    fn engineering_schema_precedes_input_and_declaration_decisions() {
        let text = r#"{"version":1,"rule_build_inputs":[],"projects":[],"historical_projects":[]}"#;
        assert!(validate(&engineering_document(text).unwrap()).is_ok());
        let repeated = text.replace("\"version\":1", "\"version\":1,\"version\":1");
        assert!(
            engineering_document(&repeated)
                .unwrap_err()
                .contains("Duplicate property 'version'")
        );
        let unknown = text.replace("\"version\":1", "\"version\":1,\"extra\":null");
        assert!(engineering_document(&unknown).is_err());
        let invalid = text.replace(
            "\"rule_build_inputs\":[]",
            "\"rule_build_inputs\":[\"a\",\"a\"]",
        );
        assert_eq!(
            validate(&engineering_document(&invalid).unwrap()).unwrap_err(),
            "invalid or duplicate input registration: rule_build_inputs"
        );
    }

    fn engineering_fixture() -> Value {
        json!({
            "version": 1,
            "rule_build_inputs": [],
            "projects": [{
                "path": "odd/Program.csproj",
                "assembly": "Explicit.Checks",
                "role": "cross-cutting-test",
                "include": ["missing/Source.cs"],
                "exclude": [],
                "root_namespace": "Fixture",
                "namespace_exclude": [],
                "global_namespace_exceptions": [],
                "references": ["unavailable/Dependency.csproj"],
                "owner": null,
                "owned_test_assembly": null,
                "test_partition": "odd"
            }],
            "historical_projects": []
        })
    }

    fn current_engineering(text: &str) -> Result<Value> {
        let mut snapshot = Snapshot::default();
        snapshot.files.insert(
            ENGINEERING.into(),
            super::super::snapshot::Entry {
                body: Some(Arc::from(text.as_bytes())),
                identity: None,
                mode: "100644",
            },
        );
        engineering_manifest(&snapshot)
    }

    #[test]
    fn engineering_identity_needs_neither_source_inventory_nor_a_resolved_graph() {
        let text = engineering_fixture().to_string();
        let current = current_engineering(&text).unwrap();
        let base = base_declarations(&text).unwrap();
        for rows in [current["projects"].as_array().unwrap(), &base] {
            assert_eq!(rows.len(), 1);
            let row = &rows[0];
            assert_eq!(row["path"], "odd/Program.csproj");
            assert_eq!(row["assembly"], "Explicit.Checks");
            assert_eq!(row["role"], "cross-cutting-test");
            assert_eq!(row["test_partition"], "odd");
            assert_eq!(row["references"], json!(["unavailable/Dependency.csproj"]));
        }
    }

    #[test]
    fn engineering_identity_errors_name_the_offending_project_in_both_readers() {
        let identity = "invalid engineering identity or role";
        for (field, value, reason) in [
            ("assembly", Value::Null, identity),
            ("assembly", json!(" "), identity),
            (
                "path",
                json!("../Outside.csproj"),
                "invalid or duplicate engineering project registration",
            ),
            ("role", json!("test"), identity),
            (
                "references",
                json!(["a.csproj", "a.csproj"]),
                "invalid or duplicate registered project reference",
            ),
            (
                "owner",
                json!({"path":"p.csproj","assembly":"P"}),
                "invalid registered production owner",
            ),
            (
                "test_partition",
                Value::Null,
                "invalid registered test partition",
            ),
        ] {
            let mut doc = engineering_fixture();
            let row = &mut doc["projects"][0];
            row[field] = value;
            let expected = format!("{reason}: {}", row["path"].as_str().unwrap());
            let text = doc.to_string();
            assert_eq!(current_engineering(&text).unwrap_err(), expected, "{field}");
            assert_eq!(base_declarations(&text).unwrap_err(), expected, "{field}");
        }
    }

    #[test]
    fn engineering_required_fields_follow_the_consumed_declaration() {
        for field in [
            "assembly",
            "references",
            "root_namespace",
            "owner",
            "owned_test_assembly",
        ] {
            let mut doc = engineering_fixture();
            doc["projects"][0]
                .as_object_mut()
                .unwrap()
                .remove(field)
                .unwrap();
            let text = doc.to_string();
            let missing = format!("was missing required properties including: '{field}'.");
            assert_eq!(
                current_engineering(&text).unwrap_err(),
                format!(
                    "invalid engineering project registration: JSON deserialization for type '{ROW}' {missing}"
                )
            );
            if field == "root_namespace" {
                assert_eq!(base_declarations(&text).unwrap().len(), 1);
            } else {
                assert_eq!(
                    base_declarations(&text).unwrap_err(),
                    format!(
                        "invalid base engineering declaration: JSON deserialization for type '{BASE_ROW}' {missing}"
                    )
                );
            }
        }
    }

    #[test]
    fn engineering_duplicate_assembly_is_rejected_before_json_keys_can_collapse() {
        let duplicate = engineering_fixture().to_string().replacen(
            r#""assembly":"#,
            r#""assembly":"Other","assembly":"#,
            1,
        );
        let reason = format!(
            "Duplicate property 'assembly' encountered during deserialization of type '{BASE_ROW}'."
        );
        assert_eq!(
            current_engineering(&duplicate).unwrap_err(),
            format!("invalid engineering project registration: {reason}")
        );
        assert_eq!(
            base_declarations(&duplicate).unwrap_err(),
            format!("invalid base engineering declaration: {reason}")
        );
    }

    #[test]
    fn engineering_base_skips_unknown_fields_but_requires_the_consumed_identity() {
        let mut doc = engineering_fixture();
        doc["discovery"] = json!(true);
        let text = doc.to_string();
        assert_eq!(
            current_engineering(&text).unwrap_err(),
            format!(
                "invalid engineering project registration: The JSON property 'discovery' could not be mapped to any .NET member contained in type '{TOP}'."
            )
        );
        assert_eq!(base_declarations(&text).unwrap().len(), 1);

        let mut doc = engineering_fixture();
        doc["projects"][0]["ci"] = json!(true);
        let text = doc.to_string();
        assert_eq!(base_declarations(&text).unwrap().len(), 1);
        assert_eq!(
            current_engineering(&text).unwrap_err(),
            format!(
                "invalid engineering project registration: The JSON property 'ci' could not be mapped to any .NET member contained in type '{ROW}'."
            )
        );
        doc["projects"][0]
            .as_object_mut()
            .unwrap()
            .remove("assembly")
            .unwrap();
        assert_eq!(
            base_declarations(&doc.to_string()).unwrap_err(),
            format!(
                "invalid base engineering declaration: JSON deserialization for type '{BASE_ROW}' was missing required properties including: 'assembly'."
            )
        );
    }

    #[test]
    fn engineering_historical_duplicates_report_the_repeated_path() {
        let mut doc = engineering_fixture();
        doc["historical_projects"] = doc["projects"].clone();
        assert_eq!(
            current_engineering(&doc.to_string()).unwrap_err(),
            "invalid or duplicate engineering project registration: odd/Program.csproj"
        );
        doc["historical_projects"][0]["path"] = json!("old/Retired.csproj");
        let current = current_engineering(&doc.to_string()).unwrap();
        assert_eq!(current["historical_projects"], doc["historical_projects"]);
        let retired = doc["historical_projects"][0].clone();
        doc["historical_projects"]
            .as_array_mut()
            .unwrap()
            .push(retired);
        assert_eq!(
            current_engineering(&doc.to_string()).unwrap_err(),
            "invalid or duplicate engineering project registration: old/Retired.csproj"
        );
    }

    #[test]
    fn engineering_rule_inputs_are_unique_printable_relative_literals() {
        let mut doc = engineering_fixture();
        doc["rule_build_inputs"] = json!(["a.cs", "A.cs"]);
        let current = current_engineering(&doc.to_string()).unwrap();
        assert_eq!(current["rule_build_inputs"], json!(["a.cs", "A.cs"]));
        for input in ["a?", "b*", "../a", "a\tb", " a", "a ", "a:b", "a.cs"] {
            doc["rule_build_inputs"][1] = json!(input);
            assert_eq!(
                current_engineering(&doc.to_string()).unwrap_err(),
                "invalid or duplicate input registration: rule_build_inputs",
                "{input:?}"
            );
        }
    }
}
