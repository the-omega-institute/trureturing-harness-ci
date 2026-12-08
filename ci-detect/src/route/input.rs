use std::{
    collections::{BTreeMap, HashSet},
    fmt, str,
};

use serde::{
    Deserialize,
    de::{self, MapAccess, Visitor},
};
use serde_json::value::RawValue;
use yaml_rust2::parser::{Event, Parser};

use super::{RouteResult, semantic::Manifest};

pub(super) fn utf8(bytes: &[u8]) -> RouteResult<&str> {
    str::from_utf8(bytes).map_err(|error| {
        let offset = error.valid_up_to();
        let end = error.error_len().map_or(bytes.len(), |len| offset + len);
        let invalid: String = bytes[offset..end].iter().map(|byte| format!("[{byte:02X}]")).collect();
        format!("Unable to translate bytes {invalid} at index {offset} from specified code page to Unicode.")
    })
}

impl Manifest {
    pub(super) fn parse(bytes: &[u8]) -> RouteResult<Self> {
        const REQUIRED: [&str; 8] = [
            "artifact",
            "domain",
            "generality",
            "module",
            "plane",
            "selector",
            "tag",
            "theory",
        ];
        let text = utf8(bytes)?;
        let mut values = if text.trim_start().starts_with('{') {
            let json: JsonFields =
                serde_json::from_str(text).map_err(|error| json_error(text, error, "manifest"))?;
            let mut values = BTreeMap::new();
            for (key, raw) in json.0 {
                let value = serde_json::from_str::<String>(raw.get());
                match value {
                    Ok(value) if !values.contains_key(&key) => {
                        values.insert(key, value);
                    }
                    _ => {
                        return Err(format!(
                            "manifest has a duplicate key or non-string value: {key}"
                        ));
                    }
                }
            }
            values
        } else {
            const INVALID: &str = "manifest has duplicate/non-scalar keys or a merge key";
            let Yaml::Map(fields) = yaml(text, YamlInput::Manifest)? else {
                return Err("manifest YAML must be one mapping".into());
            };
            let mut values = BTreeMap::new();
            for (key, value) in fields {
                let (Yaml::Scalar(key), Yaml::Scalar(value)) = (key, value) else {
                    return Err(INVALID.into());
                };
                if key == "<<" {
                    return Err(INVALID.into());
                }
                values.insert(key, value);
            }
            values
        };
        if REQUIRED.iter().any(|key| !values.contains_key(*key))
            || values
                .keys()
                .any(|key| key != "subdomain" && !REQUIRED.contains(&key.as_str()))
        {
            return Err(format!(
                "manifest keys must be exactly: {}",
                REQUIRED.join(", ")
            ));
        }

        let mut take = |key| values.remove(key).expect("validated manifest keys");
        let manifest = Self {
            theory: take("theory"),
            plane: take("plane"),
            domain: take("domain"),
            module: take("module"),
            generality: take("generality"),
            selector: take("selector"),
            artifact: take("artifact"),
            tag: take("tag"),
            subdomain: values.remove("subdomain"),
        };
        manifest.check_subdomain()?;
        Ok(manifest)
    }
}

struct JsonFields<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for JsonFields<'de> {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = JsonFields<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut fields = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    fields.push(entry);
                }
                Ok(JsonFields(fields))
            }
        }
        deserializer.deserialize_map(Object)
    }
}

pub(super) fn json_error(text: &str, error: serde_json::Error, label: &str) -> String {
    let message = error.to_string();
    let reason = message.split(" at line ").next().unwrap_or(&message);
    let line = error.line().saturating_sub(1);
    let byte = error.column();
    if error.is_eof() {
        let reason = if reason == "EOF while parsing a string" {
            "Expected end of string, but instead reached end of data."
        } else {
            "Expected depth to be zero at the end of the JSON payload. There is an open JSON object or array that should be closed."
        };
        return format!("{reason} LineNumber: {line} | BytePositionInLine: {byte}.");
    }
    let byte = byte.saturating_sub(1);
    let actual = text
        .split('\n')
        .nth(line)
        .and_then(|line| line.as_bytes().get(byte))
        .copied();
    let character = actual.filter(u8::is_ascii_graphic).map_or_else(
        || actual.map_or_else(|| "end of data".into(), |byte| format!("0x{byte:02X}")),
        |byte| char::from(byte).to_string(),
    );
    let historical = match reason {
        "key must be a string" => {
            format!("'{character}' is an invalid start of a property name. Expected a '\"'.")
        }
        "expected `:`" => {
            format!("'{character}' is invalid after a property name. Expected a ':'.")
        }
        "expected value" => format!("'{character}' is an invalid start of a value."),
        "trailing characters" => {
            format!("'{character}' is invalid after a single JSON value. Expected end of data.")
        }
        _ => return format!("{label} JSON: {message}"),
    };
    format!("{historical} LineNumber: {line} | BytePositionInLine: {byte}.")
}

pub(super) enum Yaml {
    Scalar(String),
    Map(Vec<(Yaml, Yaml)>),
    Sequence,
}

#[derive(Clone, Copy)]
pub(super) enum YamlInput {
    Manifest,
    Domains,
}

fn alias_message(input: YamlInput) -> &'static str {
    match input {
        YamlInput::Manifest => "manifest aliases are forbidden",
        YamlInput::Domains => "YAML alias is forbidden in domains.yaml.",
    }
}

pub(super) fn yaml(text: &str, input: YamlInput) -> RouteResult<Yaml> {
    let mut parser = Parser::new_from_str(text);
    let mut documents = Vec::new();
    let mut stack = Vec::new();
    let mut duplicate = None;
    loop {
        let (event, _) = parser.next_token().map_err(|error| {
            let reason = error.to_string();
            if reason.starts_with("while parsing node, found unknown anchor") {
                return alias_message(input).into();
            }
            // Preserve the historical parser's missing flow-node diagnostic.
            if reason.starts_with("while parsing a node, did not find expected node content")
                || reason.starts_with("while parsing a flow")
            {
                "While parsing a node, did not find expected node content.".into()
            } else {
                reason
            }
        })?;
        let (anchor, tag) = match &event {
            Event::Scalar(_, _, anchor, tag)
            | Event::MappingStart(anchor, tag)
            | Event::SequenceStart(anchor, tag) => (*anchor, tag.as_ref()),
            Event::Alias(_) => return Err(alias_message(input).into()),
            _ => (0, None),
        };
        let custom_tag = tag
            .is_some_and(|tag| !tag.handle.is_empty() || !matches!(tag.suffix.as_str(), "!" | "?"));
        if anchor != 0 || custom_tag {
            return Err(match (input, anchor != 0) {
                (YamlInput::Manifest, _) => "manifest anchors and custom tags are forbidden",
                (YamlInput::Domains, true) => "YAML anchor is forbidden in domains.yaml.",
                (YamlInput::Domains, false) => "YAML custom tag is forbidden in domains.yaml.",
            }
            .into());
        }
        let node = match event {
            Event::StreamEnd => break,
            Event::MappingStart(..) => {
                stack.push(Some(Vec::new()));
                continue;
            }
            Event::SequenceStart(..) => {
                stack.push(None);
                continue;
            }
            Event::Scalar(value, ..) => Yaml::Scalar(value),
            Event::SequenceEnd => {
                stack.pop();
                Yaml::Sequence
            }
            Event::MappingEnd => {
                let mut children = stack
                    .pop()
                    .flatten()
                    .expect("parser has a balanced mapping");
                let mut pairs = Vec::with_capacity(children.len() / 2);
                let mut keys = HashSet::new();
                let mut children = children.drain(..);
                while let Some(key) = children.next() {
                    let value = children
                        .next()
                        .expect("parser emits values for mapping keys");
                    if let Yaml::Scalar(name) = &key
                        && !keys.insert(name.clone())
                    {
                        duplicate.get_or_insert(name.clone());
                    }
                    pairs.push((key, value));
                }
                Yaml::Map(pairs)
            }
            _ => continue,
        };
        match stack.last_mut() {
            Some(Some(parent)) => parent.push(node),
            Some(None) => {}
            None => documents.push(node),
        }
    }
    if let Some(key) = duplicate {
        return Err(format!("Duplicate key {key}"));
    }
    if documents.len() != 1 {
        return Err(match input {
            YamlInput::Manifest => "manifest YAML must be one mapping",
            YamlInput::Domains => "domain vocabulary must contain exactly one mapping document.",
        }
        .into());
    }
    Ok(documents.pop().unwrap())
}
