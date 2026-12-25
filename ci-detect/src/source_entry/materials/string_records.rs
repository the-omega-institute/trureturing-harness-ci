//! Read a serializer array of records with required nullable string fields.
//! Unlike JsonDocument, a typed error must stop before any later token.
//! Unknown values are skipped, and a repeated known field replaces its value.
use super::{Prefix, Result, Shape, document_string, document_text};

pub(in crate::source_entry) fn string_records<const N: usize>(
    bytes: &[u8],
    kind: &'static str,
    names: [&str; N],
) -> Result<Option<Vec<[Option<String>; N]>>> {
    let text = document_text(bytes);
    let mut r = Prefix {
        evidence: false,
        text: &text,
        rest: &text,
        original: Some(bytes),
        formula_path: None,
        base_declarations: false,
        probe: None,
    };
    let mut path = String::from("$");
    let mut read = || {
        r.whitespace();
        let mut result = None;
        if let Some(rest) = r.rest.strip_prefix('[') {
            r.rest = rest;
            let mut items = Vec::new();
            loop {
                path = format!("$[{}]", items.len());
                if !r.more(!items.is_empty(), false)? {
                    break;
                }
                let mut fields = [const { None }; N];
                if let Some(rest) = r.rest.strip_prefix('{') {
                    r.rest = rest;
                    let mut seen = [false; N];
                    let mut any = false;
                    let parent = path.clone();
                    loop {
                        path.clone_from(&parent);
                        if !r.more(any, true)? {
                            break;
                        }
                        let key = r.field_name(bytes, &path)?;
                        path = if key
                            .contains(['.', ' ', '\'', '"', '[', ']', '/', '\\', '\n', '\r', '\t'])
                        {
                            format!("{parent}['{key}']")
                        } else {
                            format!("{parent}.{key}")
                        };
                        if let Some(i) = names.iter().position(|name| *name == key) {
                            r.whitespace();
                            let start = bytes.len() - r.rest.len();
                            r.value(Shape::Text(kind), &path, 2)?;
                            let token = &bytes[start..bytes.len() - r.rest.len()];
                            fields[i] = document_string(token).map_err(|_| {
                                r.at(
                                    &path,
                                    &format!("The JSON value could not be converted to {kind}."),
                                )
                            })?;
                            seen[i] = true;
                        } else {
                            r.value(Shape::Skip, &path, 2)?;
                        }
                        any = true;
                    }
                    let missing = names
                        .iter()
                        .zip(seen)
                        .filter(|(_, present)| !*present)
                        .map(|(key, _)| format!("'{key}'"))
                        .collect::<Vec<_>>();
                    if !missing.is_empty() {
                        return Err(format!(
                            "JSON deserialization for type '{kind}' was missing required properties including: {}.",
                            missing.join(", ")
                        ));
                    }
                } else {
                    // A null element is retained until the caller checks the count.
                    r.value(Shape::Record(kind), &path, 1)?;
                }
                items.push(fields);
            }
            result = Some(items);
        } else {
            r.value(Shape::Array(kind), &path, 0)?;
        }
        r.whitespace();
        if !r.rest.is_empty() {
            return Err(r.unexpected("is invalid after a single JSON value. Expected end of data."));
        }
        Ok(result)
    };
    read().map_err(|e| {
        // Token-level faults shared with JsonDocument omit the serializer path.
        if let Some((reason, at)) = e.rsplit_once(" LineNumber: ")
            && !reason.ends_with(" |")
        {
            return format!("{reason} Path: {path} | LineNumber: {at}");
        }
        e
    })
}

impl Prefix<'_> {
    fn more(&mut self, comma: bool, object: bool) -> Result<bool> {
        self.whitespace();
        let close = if object { '}' } else { ']' };
        if let Some(after) = self.rest.strip_prefix(close) {
            self.rest = after;
            return Ok(false);
        }
        if self.rest.starts_with(['}', ']']) {
            return Err(self.unexpected("is invalid without a matching open."));
        }
        if comma && !self.rest.is_empty() {
            let Some(after) = self.rest.strip_prefix(',') else {
                return Err(
                    self.unexpected("is invalid after a value. Expected either ',', '}', or ']'.")
                );
            };
            if !after.is_empty() {
                self.rest = after;
                self.whitespace();
            }
            if after.is_empty() || self.rest.is_empty() {
                return Err(self.at(
                    "",
                    "Expected start of a property name or value, but instead reached end of data.",
                ));
            }
            if self.rest.starts_with(close) {
                let kind = if object { "object" } else { "array" };
                return Err(self.at("",&format!("The JSON {kind} contains a trailing comma at the end which is not supported in this mode. Change the reader options.")));
            }
        }
        Ok(true)
    }

    fn field_name(&mut self, bytes: &[u8], path: &str) -> Result<String> {
        if !self.rest.is_empty() && !self.rest.starts_with('"') {
            return Err(self.unexpected("is an invalid start of a property name. Expected a '\"'."));
        }
        let start = bytes.len() - self.rest.len();
        self.value(Shape::Skip, path, 2)?;
        let raw = &bytes[start..bytes.len() - self.rest.len()];
        self.whitespace();
        if self.rest.is_empty() {
            return Err(self.at(path, "Expected a value, but instead reached end of data."));
        }
        self.rest = self
            .rest
            .strip_prefix(':')
            .ok_or_else(|| self.unexpected("is invalid after a property name. Expected a ':'."))?;
        Ok(document_string(raw)?.unwrap_or_default())
    }
}
