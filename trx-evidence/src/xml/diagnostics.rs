//! Translate XML failures to the existing verify-trx diagnostics.
//! The auxiliary event reader only locates open tags for diagnostics. It never
//! participates in the acceptance of a document.
use super::{at, location};
use quick_xml::{Reader, events::Event};
use roxmltree::{Error, TextPos};

fn offset(text: &str, pos: TextPos) -> usize {
    let mut rows = text.split_inclusive('\n');
    let start = rows
        .by_ref()
        .take(pos.row.saturating_sub(1) as usize)
        .map(str::len)
        .sum::<usize>();
    let line = rows.next().unwrap_or_default();
    start
        + line
            .chars()
            .take(pos.col.saturating_sub(1) as usize)
            .map(char::len_utf8)
            .sum::<usize>()
}

pub(super) fn closing_lookahead(text: &str, pos: TextPos) -> usize {
    text[offset(text, pos)..]
        .strip_prefix("</")
        .unwrap_or("")
        .encode_utf16()
        .count()
}

fn open_elements(text: &str) -> Vec<(&str, usize)> {
    let mut reader = Reader::from_str(text);
    let mut stack = Vec::new();
    loop {
        let start = reader.buffer_position() as usize;
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                let name = tag.name().into_inner();
                if let Some(raw) = text.get(start + 1..start + 1 + name.len()) {
                    stack.push((raw, start + 1));
                }
            }
            Ok(Event::End(_)) => {
                stack.pop();
            }
            Err(_) | Ok(Event::Eof) => break,
            _ => (),
        }
    }
    stack
}

fn eof(text: &str) -> String {
    let mut stack = open_elements(text);
    if let Some((_, tail)) = text.rsplit_once('<')
        && !tail.contains('>')
    {
        let mut quote = None;
        for ch in tail.chars() {
            if Some(ch) == quote {
                quote = None;
            } else if quote.is_none() && matches!(ch, '\'' | '"') {
                quote = Some(ch);
            }
        }
        if quote.is_some() {
            return at("There is an unclosed literal string.", text);
        }
        if tail.ends_with(char::is_whitespace) && stack.is_empty() {
            return at(
                "Unexpected end of file has occurred. The following elements are not closed: ",
                text,
            );
        }
        let name = tail
            .rsplit_once(char::is_whitespace)
            .map_or(tail, |(_, name)| name);
        let name = name.strip_prefix('/').unwrap_or(name);
        if !name.is_empty()
            && !name.contains('=')
            && !name.contains(char::is_whitespace)
            && (!tail.starts_with('/') || stack.last().is_none_or(|&(n, _)| n != name))
        {
            return at(
                "Unexpected end of file while parsing Name has occurred.",
                text,
            );
        }
    }
    stack.reverse();
    if stack.is_empty() {
        return at("Unexpected end of file has occurred.", text);
    }
    let names: Vec<_> = stack.iter().map(|e| e.0).collect();
    at(
        format!(
            "Unexpected end of file has occurred. The following elements are not closed: {}.",
            names.join(", ")
        ),
        text,
    )
}

fn invalid(ch: char, before: &str, kind: &str) -> String {
    let shown = if ch == '\0' { '.' } else { ch };
    at(
        format!(
            "'{shown}', hexadecimal value 0x{:02X}, is an invalid {kind}.",
            ch as u32
        ),
        before,
    )
}

fn root(before: &str) -> String {
    at("Data at the root level is invalid.", before)
}

fn token(text: &str) -> &str {
    let name = text
        .split(|c: char| c.is_whitespace() || matches!(c, '=' | '/' | '>' | '<' | '"' | '\''))
        .next()
        .unwrap_or_default();
    if name.is_empty() {
        text.get(..text.chars().next().map_or(0, char::len_utf8))
            .unwrap_or("")
    } else {
        name
    }
}

pub(super) fn diagnostic(text: &str, error: Error) -> String {
    let start = offset(text, error.pos());
    let (before, tail) = text.split_at(start);
    let after = |n| text.get(..start + n).unwrap_or(before);
    match error {
        Error::NoRootNode
            if text
                .rsplit_once('<')
                .is_some_and(|(_, tail)| !tail.contains('>')) =>
        {
            eof(text)
        }
        Error::NoRootNode => "Root element is missing.".into(),
        Error::UnclosedRootNode | Error::UnexpectedEndOfStream => eof(text),
        Error::UnknownNamespace(prefix, _) => {
            at(format!("'{prefix}' is an undeclared prefix."), before)
        }
        Error::InvalidXmlPrefixUri(_) => at(
            "Prefix \"xml\" is reserved for use by XML and can be mapped only to namespace name \"http://www.w3.org/XML/1998/namespace\".",
            before,
        ),
        Error::DuplicatedAttribute(_, _) => at(
            format!("'{}' is a duplicate attribute name.", token(tail)),
            before,
        ),
        Error::UnexpectedCloseTag(expected, actual, _) => {
            let pos = open_elements(before).last().map_or(0, |e| e.1);
            let (line, col) = location(&before[..pos]);
            at(
                format!(
                    "The '{expected}' start tag on line {line} position {col} does not match the end tag of '{actual}'."
                ),
                after(2),
            )
        }
        Error::UnknownEntityReference(name, _) => at(
            format!("Reference to undeclared entity '{name}'."),
            after(1),
        ),
        Error::MalformedEntityReference(_) => {
            if let Some(code) = tail
                .strip_prefix("&#")
                .and_then(|s| s.split_once(';'))
                .map(|p| p.0)
            {
                let (digits, radix) = code.strip_prefix('x').map_or((code, 10), |s| (s, 16));
                if let Some(ch) = u32::from_str_radix(digits, radix)
                    .ok()
                    .and_then(char::from_u32)
                {
                    return invalid(ch, after(if radix == 10 { 2 } else { 3 }), "character");
                }
            }
            let entity = tail.strip_prefix('&').unwrap_or_default();
            let name = entity
                .split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.')))
                .next()
                .unwrap_or_default();
            if !name.is_empty()
                && let Some(ch) = entity[name.len()..].chars().next()
            {
                return at(
                    format!("'{ch}' is an unexpected token. The expected token is ';'."),
                    after(name.len() + 1),
                );
            }
            at("An error occurred while parsing EntityName.", after(1))
        }
        Error::NonXmlChar(ch, _) => invalid(ch, before, "character"),
        Error::InvalidChar(_, b'<', _) => invalid('<', before, "attribute character"),
        Error::InvalidChar(expected, _, _) => at(
            format!(
                "'{}' is an unexpected token. The expected token is '{}'.",
                token(tail),
                char::from(expected)
            ),
            before,
        ),
        Error::InvalidCharacterData(_) => at(
            "']]>' is not allowed in character data.",
            before.rsplit_once("]]>").map_or(before, |(part, _)| part),
        ),
        Error::InvalidString("?>", _) => at(
            "Unexpected end of file while parsing PI has occurred.",
            text,
        ),
        Error::InvalidChar2("a whitespace", _, _) => at(
            format!(
                "'{}' is an unexpected token. Expecting whitespace.",
                token(tail)
            ),
            before,
        ),
        Error::InvalidChar2("a quote", _, _) => at(
            format!(
                "'{}' is an unexpected token. The expected token is '\"' or '''.",
                token(tail)
            ),
            before,
        ),
        Error::InvalidString("-->", _) => at(
            "Unexpected end of file while parsing Comment has occurred.",
            text,
        ),
        Error::InvalidString("]]>", _) => at(
            "Unexpected end of file while parsing CDATA has occurred.",
            text.rsplit_once("<![CDATA[")
                .map_or(text, |(prefix, _)| &text[..prefix.len() + 9]),
        ),
        Error::InvalidComment(_) => {
            let index = tail.get(4..).and_then(|s| s.find("--")).unwrap_or(0) + 4;
            at(
                "An XML comment cannot contain '--', and '-' cannot be the last character.",
                after(index),
            )
        }
        Error::UnexpectedDeclaration(_) => at(
            "Unexpected XML declaration. The XML declaration must be the first node in the document, and no whitespace characters are allowed to appear before it.",
            after(2),
        ),
        Error::InvalidName(_) if tail.starts_with('/') && before.ends_with('<') => {
            at("Unexpected end tag.", after(1))
        }
        Error::InvalidName(_) if before.ends_with("</") && tail.starts_with('>') => at(
            "Unexpected end of file while parsing Name has occurred.",
            before,
        ),
        Error::InvalidName(_) if tail.starts_with("![CDATA[") => {
            root(before.strip_suffix('<').unwrap_or(before))
        }
        Error::InvalidName(_) if tail.is_empty() => {
            root(before.strip_suffix('<').unwrap_or(before))
        }
        Error::InvalidName(_) => {
            if let Some((i, _)) = token(tail).match_indices(':').nth(1) {
                return at(
                    "The ':' character, hexadecimal value 0x3A, cannot be included in a name.",
                    after(i),
                );
            }
            let c = tail.chars().next().unwrap_or_default();
            at(
                format!(
                    "Name cannot begin with the '{c}' character, hexadecimal value 0x{:02X}.",
                    c as u32
                ),
                before,
            )
        }
        Error::UnknownToken(_) if tail.starts_with("</") => at("Unexpected end tag.", after(2)),
        Error::UnknownToken(_) if tail == "<" => root(before),
        Error::UnknownToken(_) if tail.starts_with('<') => {
            at("There are multiple root elements.", after(1))
        }
        Error::UnknownToken(_) if tail.starts_with(|c: char| c.is_control()) => {
            invalid(tail.chars().next().unwrap_or_default(), before, "character")
        }
        Error::UnknownToken(_) => root(before),
        _ => error.to_string(),
    }
}
