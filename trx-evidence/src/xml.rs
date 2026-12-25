//! XML decoding for test evidence. Positions in diagnostics count UTF-16 units.
mod diagnostics;
mod encoding;
use crate::Result;
use roxmltree::{Document, Node, ParsingOptions};
use std::borrow::Cow;

fn location(text: &str) -> (usize, usize) {
    let lines = text.replace("\r\n", "\n").replace('\r', "\n");
    (
        lines.lines().count().max(1) + usize::from(lines.ends_with('\n')),
        lines
            .rsplit('\n')
            .next()
            .unwrap_or("")
            .encode_utf16()
            .count()
            + 1,
    )
}

fn at(message: impl std::fmt::Display, before: &str) -> String {
    let (line, column) = location(before);
    format!("{message} Line {line}, position {column}.")
}

fn invalid(before: &str) -> String {
    at("Invalid character in the given encoding.", before)
}

pub fn decode(bytes: &[u8]) -> Result<Cow<'_, str>> {
    encoding::decode(bytes)
}

pub fn message(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| {
            let value = n.text()?;
            if value.trim_matches([' ', '\n', '\r', '\t']).is_empty()
                && !n.document().input_text()[n.range()].starts_with("<![CDATA[")
                && n.ancestors()
                    .find_map(|n| n.attribute(("http://www.w3.org/XML/1998/namespace", "space")))
                    != Some("preserve")
            {
                return None;
            }
            Some(value)
        })
        .collect()
}

pub fn parse(text: &str) -> Result<Document<'_>> {
    let doc = Document::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| diagnostics::diagnostic(text, e))?;
    validate_markup(text)?;
    if text.contains("xml:space") {
        for attr in doc
            .descendants()
            .filter_map(|n| n.attribute_node(("http://www.w3.org/XML/1998/namespace", "space")))
        {
            if !matches!(attr.value().trim(), "preserve" | "default") {
                return Err(at(
                    format!("'{}' is an invalid xml:space value.", attr.value()),
                    &text[..attr.range().start],
                ));
            }
        }
    }
    Ok(doc)
}

// roxmltree resolves character references before the application sees them.
// Inspect raw references in attribute and text tokens only. Markup in CDATA,
// comments, instructions and DTD literals must not become executable XML.
fn references(text: &str, input: &str, start: usize) -> Result<()> {
    for (index, _) in input.match_indices("&#") {
        let number = &input[index + 2..];
        let (digits, radix, skip) = number
            .strip_prefix('x')
            .map_or((number, 10, 2), |s| (s, 16, 3));
        let Some((digits, _)) = digits.split_once(';') else {
            continue;
        };
        let Ok(value) = u32::from_str_radix(digits, radix) else {
            return Err(at(
                "Invalid character reference.",
                &text[..start + index + skip],
            ));
        };
        if char::from_u32(value).is_none() {
            // The original decoder reports the first offending UTF-16 unit.
            let unit = if value > 0xffff {
                (0xd800 + ((value - 0x10000) >> 10)) & 0xffff
            } else {
                value
            };
            let ch = char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER);
            return Err(at(
                format!("'{ch}', hexadecimal value 0x{unit:02X}, is an invalid character."),
                &text[..start + index + skip],
            ));
        }
    }
    Ok(())
}

fn validate_markup(text: &str) -> Result<()> {
    use quick_xml::{Reader, events::Event};
    if !["&#", "xmlns:", "<:"]
        .iter()
        .any(|needle| text.contains(needle))
    {
        return Ok(());
    }
    let mut reader = Reader::from_str(text);
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| e.to_string())?;
        let end = reader.buffer_position() as usize;
        match event {
            Event::Start(node) | Event::Empty(node) => {
                if node.name().as_ref().starts_with(":") {
                    return Err(at(
                        "Name cannot begin with the ':' character, hexadecimal value 0x3A.",
                        &text[..start + 1],
                    ));
                }
                for attr in node.attributes().with_checks(false) {
                    let attr = attr.map_err(|e| e.to_string())?;
                    let key = attr.key.as_ref();
                    if key.starts_with("xmlns:") && attr.value.is_empty() {
                        let offset =
                            start + text[start..end].find(key).unwrap_or_default() + key.len();
                        let offset = text[offset..end]
                            .find(['\'', '"'])
                            .map_or(offset, |i| offset + i);
                        return Err(at("Invalid namespace declaration.", &text[..offset]));
                    }
                }
                references(text, &text[start..end], start)?;
            }
            Event::GeneralRef(_) => references(text, &text[start..end], start)?,
            Event::Eof => return Ok(()),
            _ => (),
        }
    }
}
