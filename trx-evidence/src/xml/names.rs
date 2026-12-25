//! Check lexical names on raw XML events. Expanded names and entity resolution
//! belong to the document parser. All offsets refer to the decoded UTF-8 input.
use super::{at, diagnostics, location};
use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event, attributes::AttrError},
};
use roxmltree::{Document, Error, ParsingOptions};
use std::borrow::Cow;

const SPACE: [char; 4] = [' ', '\t', '\n', '\r'];
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS: &str = "http://www.w3.org/2000/xmlns/";

// The document parser can point at the start of a rejected QName or attribute.
// Keep that token separate from the more precise position shown to the user.
struct Failure {
    token: usize,
    offset: usize,
    message: String,
}

impl Failure {
    fn new(text: &str, token: usize, offset: usize, reason: impl std::fmt::Display) -> Self {
        Self {
            token,
            offset,
            message: at(reason, &text[..offset]),
        }
    }
}

type Checked = Result<(), Failure>;

// XML NameStartChar without the colon or supplementary code points. The
// original reader checks name characters one UTF-16 code unit at a time.
fn initial(c: char) -> bool {
    matches!(c, 'a'..='z' | 'A'..='Z' | '_')
        || matches!(c as u32,
        0xc0..=0xd6 | 0xd8..=0xf6 | 0xf8..=0x2ff | 0x370..=0x37d |
        0x37f..=0x1fff | 0x200c..=0x200d | 0x2070..=0x218f | 0x2c00..=0x2fef |
        0x3001..=0xd7ff | 0xf900..=0xfdcf | 0xfdf0..=0xfffd)
}

fn name(text: &str, start: usize, raw: &str, qualified: bool) -> Checked {
    let mut first = true;
    let mut colon = qualified;
    for (i, c) in raw.char_indices() {
        if !first && c == ':' && colon {
            first = true;
            colon = false;
        } else if initial(c)
            || (!first
                && matches!(c, '0'..='9' | '-' | '.' | '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}'..='\u{2040}'))
        {
            first = false;
        } else {
            return Err(bad_char(text, start, start + i, c, first));
        }
    }
    // For an empty local name the offending character is the delimiter.
    let end = start + raw.len();
    if first && let Some(c) = text[end..].chars().next() {
        return Err(bad_char(text, start, end, c, true));
    }
    Ok(())
}

fn bad_char(text: &str, token: usize, offset: usize, c: char, first: bool) -> Failure {
    let code = c as u32;
    let reason = if first {
        format!("Name cannot begin with the '{c}' character, hexadecimal value 0x{code:02X}.")
    } else {
        format!(
            "The '{c}' character, hexadecimal value 0x{code:02X}, cannot be included in a name."
        )
    };
    Failure::new(text, token, offset, reason)
}

// roxmltree substitutes U+FFFD for numeric references outside the scalar
// range. Check the original token before a later name can hide that error.
fn references(text: &str, input: &str) -> Checked {
    for (i, tail) in input.match_indices("&#") {
        let Some((digits, _)) = input[i + tail.len()..].split_once(';') else {
            break;
        };
        let Some(range) = text.substr_range(digits) else {
            break;
        };
        let start = range.start - 2;
        if let Err(message) = super::references(text, &text[start..=range.end], start) {
            let offset = range.start + usize::from(digits.starts_with('x'));
            return Err(Failure {
                token: offset,
                offset,
                message,
            });
        }
    }
    Ok(())
}

fn attributes(text: &str, start: usize, node: &BytesStart<'_>) -> Checked {
    for attr in node.attributes() {
        let attr = match attr {
            Ok(attr) => attr,
            Err(AttrError::Duplicated(index, _)) => {
                let pos = start + index;
                let key = text[pos..]
                    .split(|c| c == '=' || SPACE.contains(&c))
                    .next()
                    .unwrap_or_default();
                return Err(Failure::new(
                    text,
                    pos,
                    pos,
                    format!("'{key}' is a duplicate attribute name."),
                ));
            }
            Err(_) => break, // Leave malformed attribute syntax to the parser.
        };
        let key = attr.key.into_inner();
        let Some(range) = text.substr_range(key) else {
            break;
        };
        let pos = range.start;
        name(text, pos, key, true)?;
        references(text, &attr.value)?;
        if !matches!(key, "xml:space" | "xmlns") && !key.starts_with("xmlns:") {
            continue;
        }
        // Leave user-defined entities to the parser with the DTD in scope.
        let Ok(value) = attr.normalized_value(XmlVersion::Implicit1_0) else {
            continue;
        };
        let Some(raw) = text.substr_range(&attr.value) else {
            continue;
        };
        if key == "xml:space" {
            if !matches!(value.trim_matches(SPACE), "default" | "preserve") {
                return Err(Failure::new(
                    text,
                    raw.end,
                    pos,
                    format!("'{value}' is an invalid xml:space value."),
                ));
            }
            continue;
        }
        let prefix = key.strip_prefix("xmlns:").unwrap_or("");
        match prefix {
            "xmlns" => {
                return Err(Failure::new(
                    text,
                    pos,
                    pos,
                    "Prefix \"xmlns\" is reserved for use by XML.",
                ));
            }
            "xml" if value != XML => {
                return Err(Failure::new(
                    text,
                    pos,
                    pos,
                    format!(
                        "Prefix \"xml\" is reserved for use by XML and can be mapped only to namespace name \"{XML}\"."
                    ),
                ));
            }
            "xml" => (),
            _ if !prefix.is_empty() && value.is_empty() => {
                return Err(Failure::new(
                    text,
                    pos,
                    raw.start - 1,
                    "Invalid namespace declaration.",
                ));
            }
            _ if matches!(value.as_ref(), XML | XMLNS) => {
                return Err(Failure::new(
                    text,
                    pos,
                    raw.start,
                    format!(
                        "Prefix '{prefix}' cannot be mapped to namespace name reserved for \"xml\" or \"xmlns\"."
                    ),
                ));
            }
            _ => (),
        }
    }
    Ok(())
}

// Evidence uses element local names. Replace only the two implicit prefixes
// that roxmltree rejects on elements. Pad after the name to keep every later
// byte offset, line and UTF-16 column unchanged.
fn element(out: &mut Cow<'_, str>, start: usize, raw: &str) {
    if let Some((prefix @ ("xml" | "xmlns"), local)) = raw.split_once(':') {
        let pad = &"      "[..prefix.len() + 1];
        out.to_mut()
            .replace_range(start..start + raw.len(), &format!("{local}{pad}"));
    }
}

fn scan(text: &str, out: &mut Cow<'_, str>) -> Checked {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let base = text.len() - body.len();
    let mut reader = Reader::from_str(body);
    reader.config_mut().check_end_names = false;
    let mut open = Vec::new();
    loop {
        let start = base + reader.buffer_position() as usize;
        let Ok(event) = reader.read_event() else {
            break;
        };
        let paired = matches!(event, Event::Start(_));
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                let raw = tag.name().into_inner();
                let Some(range) = text.substr_range(raw) else {
                    break;
                };
                name(text, range.start, raw, true)?;
                element(out, range.start, raw);
                attributes(text, range.start, &tag)?;
                if paired {
                    open.push(range);
                }
            }
            Event::End(tag) => {
                let raw = tag.name().into_inner();
                let Some(expected) = open.pop() else { break };
                if raw.is_empty() || raw.contains(SPACE) {
                    break;
                }
                // Stripping the prefix must never turn a mismatch into a match.
                if text[expected] != *raw {
                    name(text, start + 2, raw, true)?;
                    let (line, column) = location(&text[..expected.start]);
                    let prev = &text[expected];
                    return Err(Failure::new(
                        text,
                        start,
                        start + 2,
                        format!(
                            "The '{prev}' start tag on line {line} position {column} does not match the end tag of '{raw}'."
                        ),
                    ));
                }
                element(out, start + 2, raw);
            }
            Event::PI(pi) => {
                let target = pi.target();
                name(text, start + 2, target, false)?;
                if target.eq_ignore_ascii_case("xml") {
                    return Err(Failure::new(
                        text,
                        start,
                        start + 2,
                        format!("'{target}' is an invalid name for processing instructions."),
                    ));
                }
            }
            Event::Decl(_) if start != base => {
                return Err(Failure::new(
                    text,
                    start,
                    start + 2,
                    "Unexpected XML declaration. The XML declaration must be the first node in the document, and no whitespace characters are allowed to appear before it.",
                ));
            }
            Event::GeneralRef(_) => {
                references(text, &text[start..base + reader.buffer_position() as usize])?
            }
            Event::Eof if !open.is_empty() && matches!(out, Cow::Owned(_)) => {
                return Err(Failure {
                    token: text.len(),
                    offset: text.len(),
                    message: diagnostics::diagnostic(text, Error::UnclosedRootNode),
                });
            }
            Event::Eof => break,
            _ => (),
        }
    }
    Ok(())
}

// Only a failing scan needs a second look at structure. A mismatched tag,
// malformed entity, or invalid text earlier in the input takes precedence.
fn first(text: &str, prepared: &str, failure: Failure) -> (usize, String) {
    let options = ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    if let Err(error) = Document::parse_with_options(prepared, options)
        && !matches!(
            error,
            Error::NoRootNode | Error::UnclosedRootNode | Error::UnexpectedEndOfStream
        )
    {
        let pos = error.pos();
        let mut lines = text.split_inclusive('\n');
        let line = lines
            .by_ref()
            .take((pos.row - 1) as usize)
            .map(str::len)
            .sum::<usize>();
        let column = lines
            .next()
            .unwrap_or_default()
            .chars()
            .take((pos.col - 1) as usize)
            .map(char::len_utf8)
            .sum::<usize>();
        let offset = line + column;
        if offset < failure.token {
            return (offset, diagnostics::diagnostic(text, error));
        }
    }
    (failure.offset, failure.message)
}

/// Errors carry the zero-based byte offset in the input and a complete diagnostic.
pub(super) fn prepare_located(text: &str) -> Result<Cow<'_, str>, (usize, String)> {
    let mut out = Cow::Borrowed(text);
    scan(text, &mut out).map_err(|e| first(text, &out, e))?;
    Ok(out)
}

pub(super) fn prepare(text: &str) -> Result<Cow<'_, str>, String> {
    prepare_located(text).map_err(|(_, message)| message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(text: &str) -> Result<(), String> {
        let prepared = prepare(text)?;
        super::super::parse(&prepared).map(|_| ())
    }

    #[test]
    fn qnames_check_both_parts_and_the_delimiter() {
        for (raw, offset, ch, first) in [
            ("<:x/>", 1, ':', true),
            ("<a:/>", 3, '/', true),
            ("<a: x='1'/>", 3, ' ', true),
            ("<a:-x/>", 3, '-', true),
            ("<a:b:c/>", 4, ':', false),
            ("<r p::x='1'/>", 5, ':', true),
            ("<r p:0='1'/>", 5, '0', true),
            ("<r :x='1'/>", 3, ':', true),
            ("<r 😃='1'/>", 3, '😃', true),
            ("<😀/>", 1, '😀', true),
            ("<r></z:0>", 7, '0', true),
        ] {
            let (index, message) = prepare_located(raw).unwrap_err();
            assert_eq!(index, offset, "{raw}");
            assert!(message.contains(&format!("'{ch}'")), "{message}");
            assert_eq!(message.starts_with("Name cannot begin"), first, "{message}");
        }
        let xml = "<测试 xmlns:p='urn:p'><p:记录 值='1' p:v2='a'/></测试>";
        assert!(matches!(prepare(xml), Ok(Cow::Borrowed(_))));
        check(xml).unwrap();
    }

    #[test]
    fn instruction_targets_and_declaration_order() {
        for raw in [
            " <?xml?>",
            "<!-- x --><?xml version='1.0'?><a/>",
            "<r><?xml\tdata?></r>",
            "<r/><?xml?>",
        ] {
            let (pos, message) = prepare_located(raw).unwrap_err();
            assert_eq!(pos, raw.find("xml").unwrap());
            assert!(
                message.starts_with("Unexpected XML declaration."),
                "{message}"
            );
        }
        for (target, ch) in [("x:y", ':'), ("foo!bar", '!'), ("föö/>", '/')] {
            let raw = format!("<r><?{target} data?></r>");
            let (pos, message) = prepare_located(&raw).unwrap_err();
            assert_eq!(pos, raw.find(ch).unwrap());
            assert!(
                message.contains("cannot be included in a name."),
                "{message}"
            );
        }
        assert_eq!(
            prepare("<r><?xML?></r>").unwrap_err(),
            "'xML' is an invalid name for processing instructions. Line 1, position 6."
        );
        check("<?xml version='1.0'?><?xml-stylesheet type='a:b'?><r><?föö a:b?></r><?after?>")
            .unwrap();
    }

    #[test]
    fn default_and_prefixed_declarations_are_local_to_one_start_tag() {
        for (key, uri) in [
            ("xmlns", "u"),
            ("xmlns:p", "u"),
            ("xmlns:xml", XML),
            ("xml:space", "preserve"),
        ] {
            let raw = format!("<r {key}='{uri}' {key} = '{uri}'/>");
            let (pos, message) = prepare_located(&raw).unwrap_err();
            assert_eq!(pos, raw.rfind(key).unwrap());
            assert!(message.starts_with(&format!("'{key}' is a duplicate attribute name.")));
        }
        for uri in [XML, XMLNS] {
            for (key, prefix) in [("xmlns", ""), ("xmlns:p", "p")] {
                let raw = format!("<r {key} = '{uri}'/>");
                let (pos, message) = prepare_located(&raw).unwrap_err();
                assert_eq!(pos, raw.find(uri).unwrap());
                assert!(message.starts_with(&format!("Prefix '{prefix}' cannot be mapped")));
            }
        }
        check("<r xmlns='a' xmlns:p='u'><c xmlns='' xmlns:p='v' p:n='a'/></r>").unwrap();
        assert!(
            check("<r xmlns:p='a' xmlns:q='a' p:id='1' q:id='2'/>")
                .unwrap_err()
                .starts_with("'q:id' is a duplicate attribute name.")
        );
        assert!(
            check("<r xmlns:xmlns='u'/>")
                .unwrap_err()
                .starts_with("Prefix \"xmlns\" is reserved")
        );
        assert!(
            check("<r xmlns:xml='wrong'/>")
                .unwrap_err()
                .starts_with("Prefix \"xml\" is reserved")
        );
    }

    #[test]
    fn space_uses_xml_whitespace_and_decoded_attribute_values() {
        check("<r xml:space='&#x9;pres&#101;rve &#10;'/>").unwrap();
        assert_eq!(
            check("<r xml:space='&#xA0;default'/>").unwrap_err(),
            "'\u{a0}default' is an invalid xml:space value. Line 1, position 4."
        );
        assert_eq!(
            check("<r xml:space='a\r\nb&amp;c'/>").unwrap_err(),
            "'a b&c' is an invalid xml:space value. Line 1, position 4."
        );
    }

    #[test]
    fn patch_only_original_element_names() {
        let text = concat!(
            "<!DOCTYPE r [<!ENTITY e '<xml:f/>'>]><r xml:lang='xml:test'>",
            "<!-- <xml:c/> --><?ok <xmlns:c/>?><![CDATA[<xml:c/>]]>",
            "<xml:计数 xml:space='preserve'><xmlns:项/><c/></xml:计数></r>"
        );
        let prepared = prepare(text).unwrap();
        assert_eq!(prepared.len(), text.len());
        assert_eq!(
            prepared,
            text.replace("<xml:计数", "<计数    ")
                .replace("<xmlns:项", "<项      ")
                .replace("</xml:计数", "</计数    ")
        );
        let doc = super::super::parse(&prepared).unwrap();
        let tag = doc.descendants().find(|n| n.has_tag_name("计数")).unwrap();
        assert_eq!(tag.attribute((XML, "space")), Some("preserve"));
        assert_eq!(tag.first_element_child().unwrap().tag_name().name(), "项");
        for raw in ["<xml:r></r>", "<r></xmlns:r>", "<xml:r></xmlns:r>"] {
            assert!(
                check(raw)
                    .unwrap_err()
                    .contains("does not match the end tag"),
                "{raw}"
            );
        }
        assert!(check("<xml:r>").unwrap_err().contains("not closed: xml:r."));
    }

    #[test]
    fn diagnostics_use_original_utf8_offsets_and_utf16_columns() {
        let xml = "<r>\r\n😀<xml:计数/><a xmlns:p = ''/></r>";
        let (pos, message) = prepare_located(xml).unwrap_err();
        assert_eq!(pos, xml.find("''").unwrap());
        assert_eq!(
            message,
            "Invalid namespace declaration. Line 2, position 25."
        );
    }

    #[test]
    fn earliest_error_wins_in_both_directions() {
        assert_eq!(
            check("<r xml:space='bad'><x></r>").unwrap_err(),
            "'bad' is an invalid xml:space value. Line 1, position 4."
        );
        assert_eq!(
            check("<r xmlns:p=''><x></r>").unwrap_err(),
            "Invalid namespace declaration. Line 1, position 12."
        );
        for before in [
            "<x></r>",
            "&missing;",
            "<p:x/>",
            "<a b='<'/>",
            "<a x='1' x='2'/>",
            "<!--a--b-->",
            "&#xD800;",
            "<a x='&#xD800;'/>",
        ] {
            let earlier = format!("<r>{before}</r>");
            let expected = super::super::parse(&earlier).unwrap_err();
            for after in [
                "<x xml:space='bad'/>",
                "<?x:y?>",
                "<a xmlns:p=''/>",
                "<p:0/>",
            ] {
                let raw = format!("<r>{before}{after}</r>");
                assert_eq!(check(&raw).unwrap_err(), expected, "{raw}");
            }
        }
    }
}
