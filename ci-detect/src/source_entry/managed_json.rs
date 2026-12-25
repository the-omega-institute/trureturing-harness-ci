use super::Result;
use crate::policy;
use serde::Serialize;
use serde_json::ser::{CharEscape, Formatter};
use std::io;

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

pub(super) fn encode(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes, JsonFormat,
        ))
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}
