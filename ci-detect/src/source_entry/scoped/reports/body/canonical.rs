//! Match the canonical writer as it emits each fragment. Do not pre-encode
//! later values: their conversion errors must not mask an earlier mismatch.
mod number;

use super::{INVALID, Result, materials};
use crate::{gate_authority::Canonical, policy::lean_report};
use serde::Serialize;
use serde_json::value::RawValue;

struct Writer<'a> {
    original: &'a [u8],
    offset: usize,
}

fn byte(b: Option<&u8>) -> String {
    b.map_or_else(|| "end-of-file".into(), |b| format!("0x{b:02x}"))
}

impl Writer<'_> {
    fn mismatch(&self, at: usize, expected: Option<&u8>) -> String {
        format!(
            "Raw Lean report bytes are not canonical JSON at byte {at}: expected {}, actual {}.",
            byte(expected),
            byte(self.original.get(at))
        )
    }
}

impl JsonSink for Writer<'_> {
    type Error = String;

    fn read_string(&self, token: &[u8]) -> Result<String> {
        materials::document_string(token)?.ok_or_else(|| INVALID.into())
    }

    fn emit(&mut self, expected: &[u8]) -> Result<()> {
        let n = lean_report::matched(expected, &self.original[self.offset..]);
        self.offset += n;
        if n != expected.len() {
            return Err(self.mismatch(self.offset, expected.get(n)));
        }
        Ok(())
    }
}

// Raw reports compare as they stream. Evidence must finish writing the
// entire value before its first byte comparison, including later errors.
pub(in crate::source_entry::scoped) trait JsonSink {
    type Error: From<String>;

    fn read_string(&self, token: &[u8]) -> std::result::Result<String, Self::Error>;
    fn emit(&mut self, expected: &[u8]) -> std::result::Result<(), Self::Error>;

    fn string(&mut self, text: &str) -> std::result::Result<(), Self::Error> {
        let mut buf = Vec::new();
        text.serialize(&mut serde_json::Serializer::with_formatter(
            &mut buf, Canonical,
        ))
        .map_err(|e| e.to_string())?;
        self.emit(&buf)
    }

    fn value(&mut self, raw: &RawValue) -> std::result::Result<(), Self::Error> {
        let token = raw.get().as_bytes();
        match token[0] {
            b'{' => {
                let rows: materials::Members<'_, &RawValue> =
                    serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
                let mut entries = rows
                    .0
                    .into_iter()
                    .map(|(key, value)| {
                        let key = self.read_string(key.get().as_bytes())?;
                        Ok((key, value))
                    })
                    .collect::<std::result::Result<Vec<_>, Self::Error>>()?;
                entries.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
                if entries.windows(2).any(|w| w[0].0 == w[1].0) {
                    return Err("JSON object contains duplicate keys.".to_owned().into());
                }
                self.emit(b"{")?;
                for (i, (name, value)) in entries.into_iter().enumerate() {
                    if i > 0 {
                        self.emit(b", ")?;
                    }
                    self.string(&name)?;
                    self.emit(b": ")?;
                    self.value(value)?;
                }
                self.emit(b"}")
            }
            b'[' => {
                self.emit(b"[")?;
                let items: Vec<&RawValue> =
                    serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
                for (i, item) in items.into_iter().enumerate() {
                    if i > 0 {
                        self.emit(b", ")?;
                    }
                    self.value(item)?;
                }
                self.emit(b"]")
            }
            b'"' => self.string(&self.read_string(token)?),
            b't' | b'f' | b'n' => self.emit(token),
            _ => self.emit(number::render(raw.get())?.as_bytes()),
        }
    }
}

pub(super) fn require(root: &RawValue, bytes: &[u8]) -> Result<()> {
    let mut writer = Writer {
        original: bytes,
        offset: 0,
    };
    writer.value(root)?;
    writer.emit(b"\n")?;
    if writer.offset != bytes.len() {
        return Err(writer.mismatch(writer.offset, None));
    }
    Ok(())
}
