use super::{RegistryError, Result, entry::Pattern, facts, ordinal};
use crate::policy;
use serde::{Deserialize, Deserializer};
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

const SCOPE_TYPE: &str = "StrataLint.FileMap.FileMapInspectionScope";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeDocument {
    #[serde(default, deserialize_with = "present")]
    paths: Option<Option<Vec<Option<String>>>>,
    #[serde(default, deserialize_with = "present")]
    actors: Option<bool>,
    related_patterns: Option<Vec<Option<String>>>,
    #[serde(default)]
    inventory: bool,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

pub(super) struct Scope {
    pub paths: Option<HashSet<String>>,
    pub actors: bool,
    related: Vec<Pattern>,
    inventory: bool,
}

impl Scope {
    pub const WHOLE_TREE: Self = Self {
        paths: None,
        actors: true,
        related: Vec::new(),
        inventory: true,
    };

    pub fn read(path: &str) -> Result<Self> {
        // Resolve dot segments before opening the scope file, as Path.GetFullPath does.
        let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
        let mut normalized = PathBuf::new();
        for component in absolute.components() {
            if component == Component::ParentDir {
                normalized.pop();
            } else {
                normalized.push(component);
            }
        }
        if path.ends_with('/') {
            normalized.push(Path::new(""));
        }
        Self::parse(&facts::read_text(normalized)?)
    }

    fn parse(text: &str) -> Result<Self> {
        let mut json = serde_json::Deserializer::from_str(text);
        // Serde struct visitors also accept sequences. The scope contract has object members.
        let leading = text.len() - text.trim_start_matches([' ', '\t', '\r', '\n']).len();
        if text.as_bytes().get(leading) == Some(&b'[') {
            return Err(conversion(SCOPE_TYPE, "$", text, leading + 1));
        }
        let document: Option<ScopeDocument> = serde_path_to_error::deserialize(&mut json)
            .map_err(|error| json_error(text, &error.path().to_string(), error.inner()))?;
        if let Some(document) = &document {
            let missing: Vec<_> = [
                (document.paths.is_none(), "'paths'"),
                (document.actors.is_none(), "'actors'"),
            ]
            .into_iter()
            .filter_map(|(missing, name)| missing.then_some(name))
            .collect();
            if !missing.is_empty() {
                return Err(format!(
                    "JSON deserialization for type '{SCOPE_TYPE}' was missing required properties including: {}.",
                    missing.join(", ")
                ));
            }
        }
        json.end().map_err(|error| json_error(text, ".", &error))?;
        let document = document.ok_or("missing filemap inspection scope")?;
        let paths = document.paths.unwrap();
        let actors = document.actors.unwrap();
        if !policy::filemap_scope_valid(paths.is_some(), actors)
            || paths.as_ref().is_some_and(|paths| {
                paths
                    .iter()
                    .any(|path| !path.as_deref().is_some_and(facts::repo_path))
                    || !sorted_unique(paths)
            })
        {
            return Err("invalid filemap inspection scope".into());
        }
        let related = document.related_patterns.unwrap_or_default();
        if !sorted_unique(&related) {
            return Err("invalid filemap related scope".into());
        }
        let related = related
            .iter()
            .map(|pattern| {
                Pattern::parse(pattern.as_deref().unwrap_or_default()).map_err(
                    |error| match error {
                        RegistryError::Finding { message, .. }
                        | RegistryError::Infrastructure(message) => message,
                    },
                )
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            paths: paths.map(|paths| paths.into_iter().flatten().collect()),
            actors,
            related,
            inventory: document.inventory,
        })
    }

    pub fn includes(&self, path: &str) -> bool {
        self.paths.as_ref().is_none_or(|paths| paths.contains(path))
    }

    pub fn includes_generated(&self, path: &str) -> bool {
        let inventory = self.whole_inventory();
        let selected = !inventory && self.includes(path);
        let related = !inventory && !selected && self.related.iter().any(|glob| glob.matches(path));
        policy::filemap_scope_generated(inventory, selected, related)
    }

    fn whole_inventory(&self) -> bool {
        policy::filemap_scope_inventory(self.paths.is_some(), self.inventory)
    }

    pub fn description(&self) -> String {
        let (scope, paths) = match &self.paths {
            None => ("whole-tree", "null".to_owned()),
            Some(paths) => ("delta", paths.len().to_string()),
        };
        let actors = self.actors;
        let inventory = self.whole_inventory();
        format!(
            r#"{{"scope":"{scope}","paths":{paths},"actors":{actors},"inventory":{inventory}}}"#
        )
    }
}

fn sorted_unique(values: &[Option<String>]) -> bool {
    // Ordinal comparison sorts null before any string.
    values.windows(2).all(|pair| match (&pair[0], &pair[1]) {
        (None, Some(_)) => true,
        (Some(left), Some(right)) => ordinal(left, right).is_lt(),
        (_, None) => false,
    })
}

fn at(message: &str, path: &str, text: &str, offset: usize) -> String {
    let prefix = &text.as_bytes()[..offset.min(text.len())];
    let line = prefix.iter().filter(|&&byte| byte == b'\n').count();
    let byte = prefix.rsplit(|&byte| byte == b'\n').next().unwrap().len();
    format!("{message} Path: {path} | LineNumber: {line} | BytePositionInLine: {byte}.")
}

fn conversion(kind: &str, path: &str, text: &str, offset: usize) -> String {
    at(
        &format!("The JSON value could not be converted to {kind}."),
        path,
        text,
        offset,
    )
}

fn json_error(text: &str, path: &str, error: &serde_json::Error) -> String {
    let detail = error.to_string();
    let message = detail
        .rsplit_once(" at line ")
        .map_or(detail.as_str(), |(message, _)| message);
    if let Some(name) = message
        .strip_prefix("unknown field ")
        .and_then(|field| field.rsplit_once(", expected "))
    {
        let name = name
            .0
            .strip_prefix('\x60')
            .and_then(|s| s.strip_suffix('\x60'))
            .unwrap_or(name.0);
        return format!(
            "The JSON property '{name}' could not be mapped to any .NET member contained in type '{SCOPE_TYPE}'."
        );
    }
    if let Some(name) = message
        .strip_prefix("duplicate field ")
        .and_then(|field| field.strip_prefix('\x60'))
        .and_then(|field| field.strip_suffix('\x60'))
    {
        return format!(
            "Duplicate property '{name}' encountered during deserialization of type '{SCOPE_TYPE}'."
        );
    }
    let mut path = if matches!(path, "." | "?") {
        "$".into()
    } else {
        format!("$.{path}")
    };
    let line_start: usize = text
        .split_inclusive('\n')
        .take(error.line().saturating_sub(1))
        .map(str::len)
        .sum();
    let end = line_start + error.column();
    if message.starts_with("invalid type:") || message.starts_with("invalid value: number") {
        let kind = match path.as_str() {
            "$.paths" | "$.related_patterns" => "System.String[]",
            _ if path.ends_with(']') => "System.String",
            _ => SCOPE_TYPE,
        };
        // Serde reports a container type mismatch before consuming its opener.
        let end = end + usize::from(matches!(text.as_bytes().get(end), Some(b'{' | b'[')));
        return conversion(kind, &path, text, end);
    }
    let position = if error.is_eof() {
        text.len()
    } else {
        end.saturating_sub(1)
    };
    let token = text
        .get(position..)
        .and_then(|tail| tail.chars().next())
        .unwrap_or_default();
    let source = text.as_bytes();
    if message == "expected ident" {
        let start = source[..position]
            .iter()
            .rposition(|byte| !byte.is_ascii_alphabetic())
            .map_or(0, |i| i + 1);
        if let Some(literal) = match source.get(start) {
            Some(b't') => Some("true"),
            Some(b'f') => Some("false"),
            Some(b'n') => Some("null"),
            _ => None,
        } {
            let detail = format!(
                "'{}' is an invalid JSON literal. Expected the literal '{literal}'.",
                &text[start..]
            );
            return at(&detail, &path, text, position);
        }
    }
    if path.ends_with(']')
        && matches!(
            message,
            "unexpected end of hex escape" | "lone leading surrogate in hex escape"
        )
    {
        // The reference reader reports a string conversion at its closing quote.
        let mut escaped = false;
        for (index, &byte) in source.iter().enumerate().skip(position) {
            if !escaped && byte == b'"' {
                return conversion("System.String", &path, text, index + 1);
            }
            escaped = !escaped && byte == b'\\';
        }
    }
    if message == "trailing comma" && token == ']' {
        // Scope arrays contain strings or null. Quoted punctuation is data.
        static TOKENS: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r#""(?:[^"\\]|\\.)*"|[\[\],]"#).unwrap());
        let mut count = None;
        for token in TOKENS.find_iter(&text[..position]) {
            match token.as_str() {
                "[" => count = Some(0),
                "]" => count = None,
                "," => {
                    if let Some(n) = &mut count {
                        *n += 1;
                    }
                }
                _ => {}
            }
        }
        if let Some(count) = count {
            path.push_str(&format!("[{count}]"));
        }
    }
    let message = match message {
        "EOF while parsing a value" if text.trim_matches([' ', '\t', '\r', '\n']).is_empty() => {
            "The input does not contain any JSON tokens. Expected the input to start with a valid JSON token, when isFinalBlock is true.".into()
        }
        "EOF while parsing a string" => "Expected end of string, but instead reached end of data.".into(),
        _ if error.is_eof() => "Expected depth to be zero at the end of the JSON payload. There is an open JSON object or array that should be closed.".into(),
        "expected value" => format!("'{token}' is an invalid start of a value."),
        "key must be a string" => format!("'{token}' is an invalid start of a property name. Expected a '\"'."),
        "expected `:`" => format!("'{token}' is invalid after a property name. Expected a ':'."),
        "expected `,` or `}`" | "expected `,` or `]`" => {
            format!("'{token}' is invalid after a value. Expected either ',', '}}', or ']'.")
        }
        "trailing characters" => format!("'{token}' is invalid after a single JSON value. Expected end of data."),
        "trailing comma" => {
            let container = if token == '}' { "object" } else { "array" };
            format!("The JSON {container} contains a trailing comma at the end which is not supported in this mode. Change the reader options.")
        }
        _ => return detail,
    };
    at(&message, &path, text, position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_values_report_the_original_field_and_byte_position() {
        let cases = [
            (
                r#"{"paths":tru}"#,
                "'tru}' is an invalid JSON literal. Expected the literal 'true'. Path: $.paths | LineNumber: 0 | BytePositionInLine: 12.",
            ),
            (
                r#"{"paths":["A",],"actors":false}"#,
                "The JSON array contains a trailing comma at the end which is not supported in this mode. Change the reader options. Path: $.paths[1] | LineNumber: 0 | BytePositionInLine: 14.",
            ),
            (
                r#"{"paths":["\ud800"],"actors":false}"#,
                "The JSON value could not be converted to System.String. Path: $.paths[0] | LineNumber: 0 | BytePositionInLine: 18.",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(Scope::parse(text).err().as_deref(), Some(expected));
        }
    }

    #[test]
    fn selection_distinguishes_explicit_paths_from_generated_inventory() {
        let scope = Scope::parse(
            r#"{"paths":["Gone.md","😀","\uE000"],"actors":false,"related_patterns":["Blueprint/**/*.md"]}"#,
        )
        .unwrap();
        assert!(!scope.actors);
        assert!(scope.includes("Gone.md"));
        assert!(!scope.includes("gone.md"));
        assert!(!scope.includes("Blueprint/Other.md"));
        assert!(scope.includes_generated("Gone.md"));
        assert!(scope.includes_generated("Blueprint/Other.md"));
        assert!(scope.includes_generated("Blueprint/Nested/Other.md"));
        assert!(!scope.includes_generated("Blueprint/Other.lean"));
        assert_eq!(
            scope.description(),
            r#"{"scope":"delta","paths":3,"actors":false,"inventory":false}"#
        );

        let scope = Scope::parse(r#"{"paths":[],"actors":true,"inventory":true}"#).unwrap();
        assert!(scope.actors && !scope.includes("Outside") && scope.includes_generated("Outside"));
        let scope =
            Scope::parse(r#"{"paths":null,"actors":true,"related_patterns":null}"#).unwrap();
        assert!(scope.includes("Outside") && scope.includes_generated("Outside"));
        assert_eq!(
            scope.description(),
            r#"{"scope":"whole-tree","paths":null,"actors":true,"inventory":true}"#
        );
    }

    #[test]
    fn rejects_invalid_paths_and_related_patterns_in_reference_order() {
        for (input, diagnostic) in [
            (
                r#"{"paths":null,"actors":false,"related_patterns":["?"]}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":[""],"actors":false}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":[null],"actors":false}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":["a/../b"],"actors":false}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":["a//b"],"actors":false}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":["a\\b"],"actors":false}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":["a\u0000b"],"actors":false}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":["a","a"],"actors":false}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":["\uE000","😀"],"actors":false}"#,
                "invalid filemap inspection scope",
            ),
            (
                r#"{"paths":[],"actors":false,"related_patterns":["z","?"]}"#,
                "invalid filemap related scope",
            ),
            (
                r#"{"paths":[],"actors":false,"related_patterns":["?","?"]}"#,
                "invalid filemap related scope",
            ),
            (
                r#"{"paths":[],"actors":false,"related_patterns":["../**"]}"#,
                "unsafe FILEMAP pattern: ../**",
            ),
            (
                r#"{"paths":[],"actors":false,"related_patterns":[null]}"#,
                "unsafe FILEMAP pattern: ",
            ),
        ] {
            assert_eq!(
                Scope::parse(input).err().as_deref(),
                Some(diagnostic),
                "{input}"
            );
        }
    }
}
