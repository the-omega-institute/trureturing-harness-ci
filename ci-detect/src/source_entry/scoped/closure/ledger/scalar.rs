//! Serialized strings can contain several JSON documents. The verified
//! reader owns offsets and ordering. A nested scan owns its own node stack.
use super::{Result, Scan, Slot, materials, record};
use crate::policy::ledger_scan::{self, ScalarReader, ScalarStep};
use regex::Regex;
use serde_json::value::RawValue;
use std::sync::LazyLock;

fn unescape(text: &str) -> String {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\u([0-9A-Fa-f]{4})").unwrap());
    let mut units = Vec::new();
    let mut start = 0;
    for m in ESCAPE.find_iter(text) {
        units.extend(text[start..m.start()].encode_utf16());
        units.push(u16::from_str_radix(&m.as_str()[2..], 16).unwrap());
        start = m.end();
    }
    units.extend(text[start..].encode_utf16());
    // Isolated surrogates cannot match a marker, whitespace or an ASCII
    // bearing word. This string is never used in the emitted diagnostic.
    String::from_utf16_lossy(&units)
}

const INVALID: &str = "invalid native embedded ledger scan";

struct Scalar<'a, 'b> {
    owner: &'a mut Scan<'b>,
    text: &'a str,
    location: &'a str,
    pending: Option<&'a RawValue>,
    opaque: String,
    error: Option<String>,
}

impl Scalar<'_, '_> {
    fn reply(&mut self, step: ScalarStep, index: usize, cursor: usize) -> Result<i32> {
        match step {
            ScalarStep::Parse => {
                let mut reader = serde_json::Deserializer::from_str(&self.text[index..])
                    .into_iter::<&RawValue>();
                self.pending = reader
                    .next()
                    .and_then(|r| r.ok())
                    .filter(|v| materials::document(v.get()).is_ok());
                let consumed = self.pending.map_or(0, |v| v.get().len());
                return i32::try_from(consumed).map_err(|_| INVALID.into());
            }
            ScalarStep::Probe => {
                return materials::has_document_key(&self.text[index..], record::schema)
                    .map(i32::from);
            }
            ScalarStep::Visit => {
                let doc = self.pending.take().ok_or(INVALID)?;
                self.opaque.push_str(&self.text[cursor..index]);
                self.opaque.push('\n');
                self.owner
                    .walk(doc.get().as_bytes(), self.location, Slot::None, true, false)?;
            }
            ScalarStep::Suffix => {
                self.opaque.push_str(&self.text[cursor..]);
                self.opaque = unescape(&self.opaque);
            }
            ScalarStep::Bearing => return Ok(i32::from(record::bearing(&self.opaque))),
            ScalarStep::Schema => {
                static KEY: LazyLock<Regex> = LazyLock::new(|| {
                    Regex::new(r#""(?:kind|type|category|record_type)"\s*:"#).unwrap()
                });
                return Ok(i32::from(KEY.is_match(&self.opaque)));
            }
        }
        Ok(1)
    }
}

impl ScalarReader for Scalar<'_, '_> {
    fn read(&mut self, step: ScalarStep, index: usize, cursor: usize) -> i32 {
        match self.reply(step, index, cursor) {
            Ok(n) => n,
            Err(e) => {
                self.error = Some(e);
                -1
            }
        }
    }
}

impl Scan<'_> {
    pub(super) fn serialized(&mut self, value: &str, location: &str, slot: Slot) -> Result<()> {
        let normalized = value.replace('\u{feff}', "");
        let text = normalized.trim();
        if text.is_empty() {
            return Ok(());
        }
        if text.len() > i32::MAX as usize {
            return Err(INVALID.into());
        }
        let mut reader = Scalar {
            owner: self,
            text,
            location,
            pending: None,
            opaque: String::new(),
            error: None,
        };
        let report = ledger_scan::embedded(text.as_bytes(), slot, &mut reader);
        if let Some(e) = reader.error {
            return Err(e);
        }
        if reader.pending.is_some() || !matches!(report, 0 | 1) {
            return Err(INVALID.into());
        }
        if report == 1 {
            self.report(&format!("unknown anomaly-bearing schema at {location}"));
        }
        Ok(())
    }
}
