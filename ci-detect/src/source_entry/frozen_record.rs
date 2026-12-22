//! FrozenStateRecordLoader and Scribe's annotation-only comparison.
use super::Result;
use crate::policy;
use serde::Serialize;
use serde_json::ser::{CharEscape, Formatter};
use std::io;

mod read;
#[cfg(test)]
mod tests;

const KINDS: [&str; 8] = [
    "axiom",
    "constructor",
    "def",
    "inductive",
    "opaque",
    "quotient",
    "recursor",
    "theorem",
];
const AXIOMS: [&str; 3] = ["Classical.choice", "Quot.sound", "propext"];
const IDENTITY: &str = "strict_omega declaration identity must match its official declaration";

#[derive(Serialize)]
struct Record {
    statement_id: String,
    declarations: Vec<Declaration>,
}

#[derive(Serialize)]
struct Declaration {
    declaration_name_key: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    libraries: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    axioms: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    strict_omega: Option<StrictOmega>,
}

#[derive(Serialize)]
struct StrictOmega {
    declaration_name_key: String,
    kind: String,
    statement_type_address: String,
    official_statement_type_address: String,
    libraries: Vec<String>,
    axioms: Vec<String>,
}

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

fn ordinal(a: &str, b: &str) -> i32 {
    policy::finding::ordinal(&units(a), &units(b))
}

// ComponentsPrefix accepts numeric components of arbitrary width. Only
// string atom lengths must fit Int32 and land on a UTF-8 scalar boundary.
fn name_key(mut rest: &str) -> Option<()> {
    let mut tags = Vec::new();
    while !rest.starts_with("n0") {
        if tags.len() == 256 {
            return None;
        }
        if let Some(next) = rest.strip_prefix("ns(") {
            tags.push(true);
            rest = next;
        } else {
            tags.push(false);
            rest = rest.strip_prefix("nn(")?;
        }
    }
    if tags.is_empty() {
        return None;
    }
    rest = &rest[2..];
    for atom in tags.into_iter().rev() {
        rest = rest.strip_prefix(',')?;
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        let decimal = &rest[..n];
        if n == 0 || (n > 1 && decimal.starts_with('0')) {
            return None;
        }
        rest = &rest[n..];
        if atom {
            let length = decimal.parse::<i32>().ok()? as usize;
            rest = rest.strip_prefix(':')?.get(length..)?;
        }
        rest = rest.strip_prefix(')')?;
    }
    rest.is_empty().then_some(())
}

fn validate_set(values: &[String], label: &str) -> Result<()> {
    let mut previous: Option<Vec<u16>> = None;
    for value in values {
        let current = units(value);
        if !policy::lean_closure::nonblank(&current)
            || value.chars().any(char::is_control)
            || previous
                .as_ref()
                .is_some_and(|prev| policy::finding::ordinal(prev, &current) >= 0)
        {
            return Err(format!(
                "{label} must be an Ordinal sorted unique array of nonempty strings"
            ));
        }
        previous = Some(current);
    }
    Ok(())
}

impl StrictOmega {
    fn validate(&self, name: &str, kind: &str) -> Result<()> {
        if self.declaration_name_key.is_empty()
            || self.declaration_name_key != name
            || self.kind != kind
        {
            return Err(IDENTITY.into());
        }
        if !KINDS.contains(&kind) {
            return Err("Truth export declaration kind is unsupported.".into());
        }
        for (key, value) in [
            ("statement_type_address", &self.statement_type_address),
            (
                "official_statement_type_address",
                &self.official_statement_type_address,
            ),
        ] {
            if !value
                .strip_prefix("sha256:")
                .is_some_and(|v| policy::release_hex(v.as_bytes(), true))
            {
                return Err(format!(
                    "Truth export strict_omega {key} must be exactly 'sha256:' followed by 64 lowercase hex characters."
                ));
            }
        }
        validate_set(&self.libraries, "strict_omega libraries")?;
        validate_set(&self.axioms, "strict_omega axioms")?;
        if self.axioms.iter().any(|s| !AXIOMS.contains(&s.as_str())) {
            return Err("strict_omega axioms must be admitted Lean axioms".into());
        }
        Ok(())
    }
}

impl Declaration {
    fn identity(&self) -> (&str, &str) {
        (&self.declaration_name_key, &self.kind)
    }

    fn validate(&self, previous: Option<&Self>) -> Result<()> {
        let (name, kind) = self.identity();
        if name_key(name).is_none() || !KINDS.contains(&kind) {
            return Err(
                "declarations must contain canonical declaration_name_key and report kind".into(),
            );
        }
        if let Some(libraries) = &self.libraries {
            validate_set(libraries, "libraries")?;
        }
        if let Some(axioms) = &self.axioms {
            validate_set(axioms, "axioms")?;
            if axioms.iter().any(|s| !AXIOMS.contains(&s.as_str()))
                || (axioms.len() == AXIOMS.len() && self.libraries.is_none())
            {
                return Err("axioms must be standard Lean axioms and a full measured set requires libraries".into());
            }
        }
        if let Some(strict) = &self.strict_omega {
            if self.libraries.is_none() || self.axioms.is_none() {
                return Err("strict_omega requires measured official libraries and axioms".into());
            }
            strict.validate(name, kind)?;
        }
        if let Some(prev) = previous {
            let order = ordinal(&prev.declaration_name_key, name);
            if order > 0 || order == 0 && ordinal(&prev.kind, kind) >= 0 {
                return Err(
                    "declarations must be Ordinal sorted and unique by name key and kind".into(),
                );
            }
        }
        Ok(())
    }
}

// System.Text.Json default encoder, including uppercase UTF-16 escapes.
struct JsonFormat;

impl Formatter for JsonFormat {
    fn write_string_fragment<W: io::Write + ?Sized>(
        &mut self,
        out: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        for unit in fragment.encode_utf16() {
            if policy::stage_json::escape_width(unit) == 1 {
                out.write_all(&[unit as u8])?;
            } else {
                write!(out, "\\u{unit:04X}")?;
            }
        }
        Ok(())
    }

    fn write_char_escape<W: io::Write + ?Sized>(
        &mut self,
        out: &mut W,
        escape: CharEscape,
    ) -> io::Result<()> {
        match escape {
            CharEscape::Quote => out.write_all(br"\u0022"),
            CharEscape::AsciiControl(c) => write!(out, "\\u{c:04X}"),
            other => serde_json::ser::CompactFormatter.write_char_escape(out, other),
        }
    }
}

impl Record {
    fn rows(&self) -> Vec<(&[u8], &[u8])> {
        self.declarations
            .iter()
            .map(|d| {
                let (name, kind) = d.identity();
                (name.as_bytes(), kind.as_bytes())
            })
            .collect()
    }

    fn encode(&self) -> Result<Vec<u8>> {
        let mut previous = None;
        for declaration in &self.declarations {
            declaration.validate(previous)?;
            previous = Some(declaration);
        }
        let mut bytes = Vec::new();
        self.serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes, JsonFormat,
        ))
        .map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

// The caller already established that both bodies were read and differ.
pub(super) fn annotation_only(path: &str, before: &[u8], after: &[u8]) -> Result<bool> {
    let old = read::load(path, before)?;
    let new = read::load(path, after)?;
    Ok(
        policy::frozen::pin_matches(&units(&old.statement_id), &units(&new.statement_id))
            && policy::frozen::inventory_matches(&old.rows(), &new.rows()),
    )
}
