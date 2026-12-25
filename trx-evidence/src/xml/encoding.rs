//! Detect the initial XML encoding, then apply any declared change to the
//! bytes following the declaration. Preserve the declaration for XML offsets.
use super::{at, invalid};
use crate::Result;
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Utf32Le,
    Utf32Be,
    Latin1,
    Ascii,
}

impl Encoding {
    fn detect(bytes: &[u8]) -> (Self, &[u8]) {
        match bytes {
            [0, 0, 0xfe, 0xff, rest @ ..] => (Self::Utf32Be, rest),
            [0xff, 0xfe, 0, 0, rest @ ..] => (Self::Utf32Le, rest),
            [0xfe, 0xff, rest @ ..] => (Self::Utf16Be, rest),
            [0xff, 0xfe, rest @ ..] => (Self::Utf16Le, rest),
            [0xef, 0xbb, 0xbf, rest @ ..] => (Self::Utf8, rest),
            [0, 0, 0, b'<', ..] => (Self::Utf32Be, bytes),
            [b'<', 0, 0, 0, ..] => (Self::Utf32Le, bytes),
            [0, b'<', 0, _, ..] => (Self::Utf16Be, bytes),
            [b'<', 0, _, 0, ..] => (Self::Utf16Le, bytes),
            _ => (Self::Utf8, bytes),
        }
    }

    fn declared(self, name: &str, before: &str) -> Result<Self> {
        if name.eq_ignore_ascii_case("utf-8") {
            return Ok(Self::Utf8);
        }
        match name.to_ascii_lowercase().as_str() {
            "utf-16" | "unicode" if matches!(self, Self::Utf16Le | Self::Utf16Be) => Ok(self),
            "utf-16" | "unicode" => {
                Err("There is no Unicode byte order mark. Cannot switch to Unicode.".into())
            }
            "utf-16le" => Ok(Self::Utf16Le),
            "utf-16be" => Ok(Self::Utf16Be),
            "utf-32" | "utf-32le" => Ok(Self::Utf32Le),
            "utf-32be" => Ok(Self::Utf32Be),
            "iso-8859-1" | "latin1" => Ok(Self::Latin1),
            "us-ascii" | "ascii" => Ok(Self::Ascii),
            _ => Err(at(
                format!("System does not support '{name}' encoding."),
                before,
            )),
        }
    }

    fn width(self) -> usize {
        match self {
            Self::Utf16Le | Self::Utf16Be => 2,
            Self::Utf32Le | Self::Utf32Be => 4,
            _ => 1,
        }
    }

    // The initial declaration uses ASCII in all supported byte orders. Stop
    // before interpreting any body bytes in a potentially different encoding.
    fn header_len(self, bytes: &[u8]) -> usize {
        let width = self.width();
        let big = matches!(self, Self::Utf16Be | Self::Utf32Be);
        let mut units = bytes.chunks_exact(width).map(|chunk| match chunk {
            [b] => *b,
            [0, b] | [0, 0, 0, b] if big => *b,
            [b, 0] | [b, 0, 0, 0] if !big => *b,
            _ => 0xff,
        });
        if !b"<?xml"
            .iter()
            .all(|&b| units.next().is_some_and(|c| c.eq_ignore_ascii_case(&b)))
        {
            return 0;
        }
        match units.next() {
            Some(b' ' | b'\t' | b'\r' | b'\n' | b'?') => (),
            _ => return 0,
        }
        units
            .position(|c| c == b'>')
            .map_or(bytes.len(), |i| (i + 7) * width)
    }

    fn append(self, bytes: &[u8], text: &mut String, switched: bool) -> Result<()> {
        match self {
            Self::Utf8 => text.push_str(utf8(bytes, text)?),
            Self::Latin1 => text.extend(bytes.iter().copied().map(char::from)),
            Self::Ascii => text.extend(
                bytes
                    .iter()
                    .map(|&b| if b.is_ascii() { b as char } else { '?' }),
            ),
            Self::Utf16Le | Self::Utf16Be => {
                let words = bytes.as_chunks::<2>().0.iter().map(|&p| {
                    if self == Self::Utf16Be {
                        u16::from_be_bytes(p)
                    } else {
                        u16::from_le_bytes(p)
                    }
                });
                let mut chars = char::decode_utf16(words);
                while let Some(c) = chars.next() {
                    match c {
                        Ok(ch) => text.push(ch),
                        Err(e) => {
                            let word = e.unpaired_surrogate();
                            // A high surrogate consumes a position before the
                            // XML reader checks the following low surrogate.
                            if word < 0xdc00
                                && let Some(next) = chars.next()
                            {
                                text.push(char::REPLACEMENT_CHARACTER);
                                return Err(bad_character(
                                    next.map_or_else(
                                        |e| u32::from(e.unpaired_surrogate()),
                                        u32::from,
                                    ),
                                    text,
                                ));
                            }
                            return Err(bad_character(u32::from(word), text));
                        }
                    }
                }
            }
            Self::Utf32Le | Self::Utf32Be => {
                let start = text.len();
                for &p in bytes.as_chunks::<4>().0 {
                    let value = if self == Self::Utf32Be {
                        u32::from_be_bytes(p)
                    } else {
                        u32::from_le_bytes(p)
                    };
                    match char::from_u32(value) {
                        Some(ch) => text.push(ch),
                        // Invalid first scalar after a switch exposes non-markup
                        // at the root. Never replace an invalid scalar in a payload.
                        None if switched && text[start..].trim_matches(SPACE).is_empty() => {
                            return Err(at("Data at the root level is invalid.", text));
                        }
                        None => return Err("Invalid character in the given encoding.".into()),
                    }
                }
            }
        }
        Ok(())
    }
}

fn bad_character(code: u32, before: &str) -> String {
    let shown = if code == 0 {
        '.'
    } else {
        char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
    };
    at(
        format!("'{shown}', hexadecimal value 0x{code:02X}, is an invalid character."),
        before,
    )
}

// The streaming reader buffers an incomplete final unit without flushing
// it at EOF. Malformed sequences with a known offending byte still fail.
fn utf8<'a>(data: &'a [u8], prefix: &str) -> Result<&'a str> {
    match std::str::from_utf8(data) {
        Ok(s) => Ok(s),
        Err(e) => {
            let valid = std::str::from_utf8(&data[..e.valid_up_to()]).expect("valid UTF-8 prefix");
            if e.error_len().is_none() {
                Ok(valid)
            } else if prefix.is_empty() {
                Err(invalid(valid))
            } else {
                Err(invalid(&format!("{prefix}{valid}")))
            }
        }
    }
}

const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

fn unexpected(tail: &str, expected: &str, before: &str) -> String {
    let token = tail
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '_' | '-' | ':'))
        .next()
        .unwrap_or_default();
    let token = if token.is_empty() {
        &tail[..tail.chars().next().map_or(0, char::len_utf8)]
    } else {
        token
    };
    at(
        format!("'{token}' is an unexpected token. The expected token is {expected}."),
        before,
    )
}

fn declaration(head: &str, initial: Encoding) -> Result<Encoding> {
    let target = &head[2..5];
    if target != "xml" {
        return Err(at(
            format!("'{target}' is an invalid name for processing instructions."),
            &head[..2],
        ));
    }
    let before = |tail: &str| &head[..head.len() - tail.len()];
    let syntax = |tail: &str| at("Syntax for an XML declaration is invalid.", before(tail));
    let mut tail = &head[5..];
    let mut encoding = initial;
    enum Field {
        Start,
        Version,
        Encoding,
        Standalone,
    }
    let mut previous = Field::Start;
    loop {
        let rest = tail.trim_start_matches(SPACE);
        if rest == "?>" {
            return if !matches!(previous, Field::Start) {
                Ok(encoding)
            } else {
                Err(syntax(rest))
            };
        }
        if rest.is_empty() {
            return Err(at("Unexpected end of file has occurred.", head));
        }
        if tail.len() == rest.len() {
            return Err(unexpected(rest, "'?>'", before(rest)));
        }
        let key = rest
            .split(|c| SPACE.contains(&c) || c == '=')
            .next()
            .unwrap_or_default();
        previous = match (previous, key) {
            (Field::Start, "version") => Field::Version,
            (Field::Version, "encoding") => Field::Encoding,
            (Field::Version | Field::Encoding, "standalone") => Field::Standalone,
            _ => return Err(syntax(rest)),
        };
        let eq = rest[key.len()..].trim_start_matches(SPACE);
        let quoted = eq
            .strip_prefix('=')
            .ok_or_else(|| unexpected(eq, "'='", before(eq)))?
            .trim_start_matches(SPACE);
        let Some(quote @ ('\'' | '"')) = quoted.chars().next() else {
            return Err(unexpected(quoted, "'\"' or '''", before(quoted)));
        };
        let start = &quoted[1..];
        let Some((value, next)) = start.split_once(quote) else {
            return Err(at("Unexpected end of file has occurred.", head));
        };
        match previous {
            Field::Version
                if !value
                    .strip_prefix("1.")
                    .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b == b'0')) =>
            {
                return Err(at(
                    format!("Version number '{value}' is invalid."),
                    before(start),
                ));
            }
            Field::Encoding => encoding = initial.declared(value, before(start))?,
            Field::Standalone if !matches!(value, "yes" | "no") => return Err(syntax(quoted)),
            _ => (),
        }
        tail = next;
    }
}

/// Decode one XML document, borrowing the original buffer for UTF-8.
pub(super) fn decode(bytes: &[u8]) -> crate::Result<std::borrow::Cow<'_, str>> {
    let (initial, data) = Encoding::detect(bytes);
    let n = initial.header_len(data);
    let head = if initial == Encoding::Utf8 {
        Cow::Borrowed(utf8(&data[..n], "")?)
    } else {
        let mut wide = String::with_capacity(data.len() / initial.width());
        initial.append(&data[..n], &mut wide, false)?;
        Cow::Owned(wide)
    };
    let body = if n == 0 {
        initial
    } else {
        declaration(&head, initial)?
    };
    let start = head.len();
    let text = if body == Encoding::Utf8 && initial == body {
        Cow::Borrowed(utf8(data, "")?)
    } else {
        let mut head = head.into_owned();
        head.reserve((data.len() - n) / body.width());
        body.append(&data[n..], &mut head, body != initial)?;
        Cow::Owned(head)
    };
    // A second BOM is content. A change of width or byte order can
    // expose a NUL either before the first '<' or in the first name.
    let content = text[start..].trim_start_matches(SPACE);
    let offset = text.len() - content.len();
    if content.starts_with('\u{feff}') {
        return Err(at("Data at the root level is invalid.", &text[..offset]));
    }
    if content.starts_with('\0') {
        return Err(bad_character(0, &text[..offset]));
    }
    if content.starts_with("<\0") {
        return Err(at(
            "Name cannot begin with the '.' character, hexadecimal value 0x00.",
            &text[..offset + 1],
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_only_the_document_declaration() {
        for doc in [
            "<?xml-stylesheet encoding='utf-16'?><a/>",
            "<?xmlabc encoding='bogus'?><a/>",
            "<!-- encoding='utf-16' --><a/>",
            "<?xml version = '1.00' standalone='yes'?><a/>",
        ] {
            assert_eq!(decode(doc.as_bytes()).as_deref(), Ok(doc));
        }
        assert!(matches!(
            decode(b"\xef\xbb\xbf<a/>"),
            Ok(Cow::Borrowed("<a/>"))
        ));
        assert_eq!(
            decode(b"\xef\xbb\xbf\xef\xbb\xbf<a/>").unwrap_err(),
            "Data at the root level is invalid. Line 1, position 1."
        );
    }

    #[test]
    fn reports_the_first_fault_in_declaration_order() {
        for (doc, expected) in [
            (
                "<?xml encoding='bad'?>",
                "Syntax for an XML declaration is invalid. Line 1, position 7.",
            ),
            (
                "<?xml version='1.1' encoding='bad'?>",
                "Version number '1.1' is invalid. Line 1, position 16.",
            ),
            (
                "<?xml version='1.0' encoding='utf8'?>",
                "System does not support 'utf8' encoding. Line 1, position 31.",
            ),
            (
                "<?xml version='1.0' standalone='maybe'?>",
                "Syntax for an XML declaration is invalid. Line 1, position 32.",
            ),
            (
                "<?xml version='1.0' standalone='no' encoding='utf-8'?>",
                "Syntax for an XML declaration is invalid. Line 1, position 37.",
            ),
            (
                "<?Xml version='1.0'?>",
                "'Xml' is an invalid name for processing instructions. Line 1, position 3.",
            ),
        ] {
            assert_eq!(decode(doc.as_bytes()).unwrap_err(), expected, "{doc}");
        }
    }

    #[test]
    fn switches_only_the_body_to_the_declared_encoding() {
        let decl = "<?xml version='1.0' encoding='UTF-16BE'?>";
        let body = "<r>测𐐨</r>";
        let mut input = decl.as_bytes().to_vec();
        input.extend(body.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(decode(&input).unwrap(), format!("{decl}{body}"));
        for (name, result) in [("latin1", "é"), ("ascii", "?")] {
            let head = format!("<?xml version='1.0' encoding='{name}'?>");
            let bytes = [head.as_bytes(), b"<r>\xe9</r>"].concat();
            assert_eq!(decode(&bytes).unwrap(), format!("{head}<r>{result}</r>"));
        }
    }

    #[test]
    fn checks_the_first_decoded_unit_after_switching_byte_order() {
        let doc = "<?xml version='1.0' encoding='UTF-8'?><x/>";
        let le: Vec<_> = doc.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be: Vec<_> = doc.encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert_eq!(
            decode(&le).unwrap_err(),
            "Name cannot begin with the '.' character, hexadecimal value 0x00. Line 1, position 40."
        );
        assert_eq!(
            decode(&be).unwrap_err(),
            "'.', hexadecimal value 0x00, is an invalid character. Line 1, position 39."
        );
    }

    #[test]
    fn uses_the_detected_order_for_utf16_and_explicit_order_for_utf32() {
        let xml = "<?xml version='1.0' encoding='utf-16'?><r>𐐨</r>";
        for bytes in [
            xml.encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>(),
            xml.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ] {
            assert_eq!(decode(&bytes).unwrap(), xml);
        }
        for (name, big) in [("UTF-32BE", true), ("UTF-32LE", false)] {
            let text = format!("<?xml version='1.0' encoding='{name}'?><r>𐐨</r>");
            let bytes: Vec<_> = text
                .chars()
                .map(u32::from)
                .flat_map(|v| {
                    if big {
                        v.to_be_bytes()
                    } else {
                        v.to_le_bytes()
                    }
                })
                .collect();
            assert_eq!(decode(&bytes).unwrap(), text);
        }
        assert_eq!(
            decode(xml.as_bytes()).unwrap_err(),
            "There is no Unicode byte order mark. Cannot switch to Unicode."
        );
    }

    #[test]
    fn distinguishes_incomplete_and_invalid_sequences() {
        assert_eq!(decode(b"<a/>\xe2\x82").unwrap(), "<a/>");
        assert_eq!(
            decode(b"<a/>\xe2\x82x").unwrap_err(),
            "Invalid character in the given encoding. Line 1, position 5."
        );
        let mut invalid = "a\r\n𐐨".as_bytes().to_vec();
        invalid.push(0xff);
        assert_eq!(
            decode(&invalid).unwrap_err(),
            "Invalid character in the given encoding. Line 2, position 3."
        );
        assert_eq!(
            decode(&[0xff, 0xfe, 0, 0, 0, 0xd8, 0, 0]).unwrap_err(),
            "Invalid character in the given encoding."
        );
        assert_eq!(
            decode(&[0xfe, 0xff, 0xd8, 0, 0, b'x']).unwrap_err(),
            "'x', hexadecimal value 0x78, is an invalid character. Line 1, position 2."
        );
    }
}
