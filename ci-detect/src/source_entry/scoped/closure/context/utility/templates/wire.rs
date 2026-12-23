//! Borrow tokens from the authenticated report. Preserve duplicate fields,
//! raw number spellings, and last-value lookup during owner projection.
use super::{Result, invalid};
use crate::source_entry::{managed_json, materials};
use serde::Serialize;

#[derive(Clone, Copy)]
pub(super) struct Json<'a>(pub &'a [u8]);

impl<'a> Json<'a> {
    pub fn object(self) -> bool {
        self.0.starts_with(b"{")
    }
    pub fn list(self) -> bool {
        self.0.starts_with(b"[")
    }
    pub fn members(self) -> Result<Vec<(String, Self)>> {
        materials::document_members(self.0)?
            .into_iter()
            .map(|(k, v)| Ok((materials::document_string(k)?.unwrap_or_default(), Self(v))))
            .collect()
    }
    pub fn fields(self, names: &[&str]) -> Result<()> {
        if self.object() {
            let mut keys = self
                .members()?
                .into_iter()
                .map(|(k, _)| k)
                .collect::<Vec<_>>();
            let mut expected = names.to_vec();
            keys.sort();
            expected.sort();
            if keys == expected {
                return Ok(());
            }
        }
        invalid("missing, duplicate or unknown fields")
    }
    pub fn find(self, name: &str) -> Result<Option<Self>> {
        Ok(self
            .members()?
            .into_iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v))
    }
    pub fn get(self, name: &str) -> Result<Self> {
        self.find(name)?
            .ok_or_else(|| "The given key was not present in the dictionary.".to_owned())
    }
    pub fn items(self) -> Result<Vec<Self>> {
        Ok(materials::document_array(self.0)?
            .into_iter()
            .map(Self)
            .collect())
    }
    pub fn array(self, field: &str) -> Result<Vec<Self>> {
        let v = self.get(field)?;
        if !v.list() {
            return invalid(&format!("array required: {field}"));
        }
        v.items()
    }
    pub fn text(self) -> Result<Option<String>> {
        if !self.0.starts_with(b"\"") {
            return Ok(None);
        }
        materials::document_string(self.0)
    }
    pub fn address(self, field: &str) -> Result<Option<String>> {
        if self.object()
            && let Some(v) = self.find(field)?
        {
            return Ok(v.text()?.filter(|s| !s.is_empty()));
        }
        Ok(None)
    }
    pub fn string(self, field: &str) -> Result<String> {
        match self.address(field)? {
            Some(text) => Ok(text),
            None => invalid(&format!("nonempty string required: {field}")),
        }
    }
    pub fn optional(self, field: &str) -> Result<Option<String>> {
        if self.get(field)?.0 == b"null" {
            Ok(None)
        } else {
            self.string(field).map(Some)
        }
    }
    pub fn name(self, field: &str) -> Result<String> {
        name(self.string(field)?)
    }
    pub fn hash(self, field: &str) -> Result<String> {
        hash(self.string(field)?)
    }
}

pub(super) fn encode(value: &impl Serialize) -> Result<String> {
    String::from_utf8(managed_json::encode(value)?).map_err(|e| e.to_string())
}

pub(super) fn hash(value: String) -> Result<String> {
    if !crate::policy::release_hex(value.as_bytes(), true) {
        return invalid("lowercase hash required");
    }
    Ok(value)
}

pub(super) fn plain(s: &str) -> bool {
    fn first(c: char) -> bool {
        matches!(c as u32,0x61..=0x7a|0x41..=0x5a|0x5f|0x3b1..=0x3c9|0x391..=0x3a9|0x3ca..=0x3fb|0x1f00..=0x1ffe|0x2100..=0x214f|0x1d49c..=0x1d59f|0xc0..=0x17f)
            && !matches!(c as u32, 0x3bb | 0x3a0 | 0x3a3 | 0xd7 | 0xf7)
    }
    let mut chars = s.chars();
    chars.next().is_some_and(first)
        && chars.all(|c| {
            first(c)
                || c.is_ascii_digit()
                || matches!(c, '\'' | '!' | '?')
                || matches!(c as u32,0x2080..=0x2089|0x2090..=0x209c|0x1d62..=0x1d6a|0x2c7c)
        })
}

pub(super) fn name(s: String) -> Result<String> {
    if s.is_empty() || s.len() > 1024 {
        return invalid("noncanonical Name");
    }
    let mut part = s.as_str();
    loop {
        let rest = if let Some(quoted) = part.strip_prefix('«') {
            let Some((item, tail)) = quoted.split_once('»') else {
                return invalid("noncanonical quoted Name");
            };
            if plain(item) {
                return invalid("noncanonical quoted Name");
            }
            tail
        } else {
            let item = part.split('.').next().unwrap_or_default();
            let number = !item.is_empty()
                && item.bytes().all(|b| b.is_ascii_digit())
                && (item.len() == 1 || !item.starts_with('0'));
            if !plain(item) && !number {
                return invalid("noncanonical Name component");
            }
            &part[item.len()..]
        };
        if rest.is_empty() {
            return Ok(s);
        }
        let Some(tail) = rest.strip_prefix('.').filter(|v| !v.is_empty()) else {
            return invalid("noncanonical Name separator");
        };
        part = tail;
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
pub(super) struct Key {
    pub root: String,
    pub registration_module: String,
    pub theorem: String,
    pub object_arena: String,
    pub catalog: String,
}
impl Key {
    pub fn read(value: Json<'_>) -> Result<Self> {
        value.fields(&[
            "root",
            "registration_module",
            "theorem",
            "object_arena",
            "catalog",
        ])?;
        Ok(Self {
            root: value.name("root")?,
            registration_module: value.name("registration_module")?,
            theorem: value.name("theorem")?,
            object_arena: value.name("object_arena")?,
            catalog: value.name("catalog")?,
        })
    }
    pub fn missing(&self) -> String {
        format!(
            concat!(
                "IE-C050 ClosedTruthReadout key={}/{}/{} reason=unclassified_form rule=dtr.missing_declaration site=\"\" readout=\"\" ",
                "provenance={{\"argument_inputs\":[],\"extraction_inputs\":[],\"plan_identity\":null,\"rule\":\"dtr.missing_declaration\",\"site\":\"\",\"template_key\":null}}"
            ),
            self.root, self.catalog, self.theorem
        )
    }
}
