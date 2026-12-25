//! Internal ATTLIST defaults for already parsed XML. Only original element
//! start tags are editable. The parser retains ownership of entity handling.
//! Match ASCII QNames and the first declaration in the internal subset.
//! Never fetch a subset, expand a user entity in a default or add a namespace
//! declaration. This is not a validating DTD processor. Explicit attributes
//! retain the values from the first parse, even for tokenized types.
use crate::policy::{Action, decide};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

// Bound the additional XML bytes independently of the size of the input.
const MAX_ADDED: usize = 10_000_000;
const INVALID: &str = "Invalid or unsupported internal XML attribute declaration.";
const SPACE: [char; 4] = [' ', '\r', '\n', '\t'];

type Rules<'a> = BTreeMap<&'a str, Vec<(&'a str, Cow<'a, str>)>>;

fn space(s: &str) -> Result<&str, String> {
    let rest = s.trim_start_matches(SPACE);
    if s.len() == rest.len() {
        Err(INVALID.into())
    } else {
        Ok(rest)
    }
}

// Both the prolog and the internal subset allow these at declaration boundaries.
fn misc(mut s: &str) -> Result<&str, String> {
    loop {
        s = s.trim_start_matches(SPACE);
        let end = if s.starts_with("<!--") {
            "-->"
        } else if s.starts_with("<?") {
            "?>"
        } else {
            return Ok(s);
        };
        s = s.split_once(end).ok_or(INVALID)?.1;
    }
}

fn literal(s: &str) -> Result<(&str, &str), String> {
    let quote = s
        .chars()
        .next()
        .filter(|c| matches!(c, '\'' | '"'))
        .ok_or(INVALID)?;
    let end = 2 + s[1..].find(quote).ok_or(INVALID)?;
    Ok(s.split_at(end))
}

// Skip quoted system/public identifiers and entity bodies as opaque text.
fn boundary(mut s: &str, header: bool) -> Result<&str, String> {
    loop {
        let i = s
            .find(|c| matches!(c, '\'' | '"' | '>') || (header && c == '['))
            .ok_or(INVALID)?;
        s = &s[i..];
        match s.as_bytes()[0] {
            b'>' | b'[' => return Ok(s),
            _ => s = literal(s)?.1,
        }
    }
}

fn token(s: &str) -> Result<(&str, &str), String> {
    let end = s.find(SPACE).ok_or(INVALID)?;
    Ok((&s[..end], space(&s[end..])?))
}

// Only emit ASCII QNames. DTD matching is lexical, even for namespaced tags.
fn qname(s: &str) -> bool {
    let part = |p: &str| {
        p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    };
    match s.split_once(':') {
        Some((prefix, local)) => part(prefix) && part(local),
        None => part(s),
    }
}

fn attribute_type(s: &str) -> Result<(bool, &str), String> {
    let list = if let Some(t) = s.strip_prefix("NOTATION") {
        space(t)?
    } else {
        s
    };
    if let Some(t) = list.strip_prefix('(') {
        let (choices, rest) = t.split_once(')').ok_or(INVALID)?;
        for item in choices.split('|') {
            let name = item.trim_matches(SPACE);
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
            {
                return Err(INVALID.into());
            }
        }
        return Ok((false, space(rest)?));
    }
    let (kind, rest) = token(s)?;
    match kind {
        "CDATA" => Ok((true, rest)),
        "ID" | "IDREF" | "IDREFS" | "ENTITY" | "ENTITIES" | "NMTOKEN" | "NMTOKENS" => {
            Ok((false, rest))
        }
        _ => Err(INVALID.into()),
    }
}

// Retain the original delimiter and XML escapes. The normal XML parser
// decodes references once. Do not introduce user-defined entity expansions.
fn value(quoted: &str, cdata: bool) -> Result<Cow<'_, str>, String> {
    let content = &quoted[1..quoted.len() - 1];
    if content.contains('<')
        || content
            .chars()
            .any(|c| (c < ' ' && !SPACE.contains(&c)) || matches!(c, '\u{fffe}' | '\u{ffff}'))
    {
        return Err(INVALID.into());
    }
    for reference in content.split('&').skip(1) {
        let (name, _) = reference.split_once(';').ok_or(INVALID)?;
        if matches!(name, "lt" | "gt" | "amp" | "quot" | "apos") {
            continue;
        }
        let (digits, base) = match name.strip_prefix("#x") {
            Some(hex) => (hex, 16),
            None => (name.strip_prefix('#').ok_or(INVALID)?, 10),
        };
        if digits.starts_with('+') {
            return Err(INVALID.into());
        }
        let ch = u32::from_str_radix(digits, base)
            .ok()
            .and_then(char::from_u32)
            .ok_or(INVALID)?;
        if (ch < ' ' && !SPACE.contains(&ch))
            || matches!(ch, '\u{fffe}' | '\u{ffff}')
            || (!cdata && SPACE.contains(&ch))
        {
            return Err(INVALID.into());
        }
    }
    if cdata || !content.contains(SPACE) {
        return Ok(Cow::Borrowed(quoted));
    }
    let quote = &quoted[..1];
    let words = content
        .split(SPACE)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(Cow::Owned(format!("{quote}{words}{quote}")))
}

fn rules(prolog: &str) -> Result<Rules<'_>, String> {
    let mut rules = Rules::new();
    let mut seen = BTreeSet::new();
    let Some(header) =
        misc(prolog.strip_prefix('\u{feff}').unwrap_or(prolog))?.strip_prefix("<!DOCTYPE")
    else {
        return Ok(rules);
    };
    let Some(mut s) = boundary(header, true)?.strip_prefix('[') else {
        return Ok(rules);
    };
    loop {
        s = misc(s)?;
        if s.starts_with(']') {
            return Ok(rules);
        }
        if s.starts_with("<!ENTITY") || s.starts_with("<!ELEMENT") || s.starts_with("<!NOTATION") {
            s = &boundary(s, false)?[1..];
            continue;
        }
        s = space(s.strip_prefix("<!ATTLIST").ok_or(INVALID)?)?;
        let end = s.find(|c| SPACE.contains(&c) || c == '>').ok_or(INVALID)?;
        let (element, rest) = s.split_at(end);
        if !qname(element) {
            return Err(INVALID.into());
        }
        s = rest;
        loop {
            if let Some(rest) = s.trim_start_matches(SPACE).strip_prefix('>') {
                s = rest;
                break;
            }
            let (name, rest) = token(space(s)?)?;
            if !qname(name) {
                return Err(INVALID.into());
            }
            let (cdata, rest) = attribute_type(rest)?;
            // The first declaration binds, even when it has no default.
            let first = seen.insert((element, name));
            if let Some(rest) = rest
                .strip_prefix("#IMPLIED")
                .or_else(|| rest.strip_prefix("#REQUIRED"))
            {
                s = rest;
                continue;
            }
            let rest = if let Some(t) = rest.strip_prefix("#FIXED") {
                space(t)?
            } else {
                rest
            };
            let (quoted, tail) = literal(rest)?;
            s = tail;
            if first {
                if name == "xmlns" || name.starts_with("xmlns:") {
                    return Err(INVALID.into());
                }
                rules
                    .entry(element)
                    .or_default()
                    .push((name, value(quoted, cdata)?));
            }
        }
    }
}

/// Return the original input unless at least one missing attribute is added.
/// The document must be the first parse of this exact text, with positions.
pub(crate) fn apply<'a>(
    text: &'a str,
    doc: &roxmltree::Document<'a>,
) -> Result<Cow<'a, str>, String> {
    let root = doc.root_element().range().start;
    let prolog = text.get(..root).ok_or(INVALID)?;
    if !prolog.contains("<!ATTLIST") {
        return Ok(Cow::Borrowed(text));
    }
    if !std::ptr::eq(text, doc.input_text()) && text != doc.input_text() {
        return Err(INVALID.into());
    }
    let rules = rules(prolog)?;
    if rules.is_empty() {
        return Ok(Cow::Borrowed(text));
    }

    let mut out = String::new();
    let mut cursor = 0;
    let mut budget = MAX_ADDED;
    for node in doc.descendants().filter(|n| n.is_element()) {
        let start = node.range().start;
        let tag = text
            .get(start..)
            .and_then(|s| s.strip_prefix('<'))
            .ok_or(INVALID)?;
        let end = tag
            .find(|c| SPACE.contains(&c) || matches!(c, '/' | '>'))
            .ok_or(INVALID)?;
        let Some(defaults) = rules.get(&tag[..end]) else {
            continue;
        };
        let insert = start + 1 + end;
        // range_qname() truncates long names in roxmltree 0.21.
        let mut present = BTreeSet::new();
        for attr in node.attributes() {
            let raw = text.get(attr.range()).ok_or(INVALID)?;
            let (key, _) = raw.split_once('=').ok_or(INVALID)?;
            present.insert(key.trim_end_matches(SPACE));
        }
        let mut inserted = BTreeSet::new();
        for (name, quoted) in defaults {
            let explicit = present.contains(name);
            let bytes = name.len() + quoted.len() + 2;
            match decide(explicit, root, start, cursor, insert, bytes, budget) {
                Action::Keep => continue,
                Action::Reject => return Err(INVALID.into()),
                Action::Insert(rest) => budget = rest,
            }
            if let Some((prefix, local)) = name.split_once(':') {
                let uri = if prefix == "xml" {
                    "http://www.w3.org/XML/1998/namespace"
                } else {
                    node.lookup_namespace_uri(Some(prefix)).ok_or(INVALID)?
                };
                if node.has_attribute((uri, local)) || !inserted.insert((uri, local)) {
                    return Err(INVALID.into());
                }
            }
            out.push_str(&text[cursor..insert]);
            cursor = insert;
            out.push(' ');
            out.push_str(name);
            out.push('=');
            out.push_str(quoted);
        }
    }
    if cursor == 0 {
        return Ok(Cow::Borrowed(text));
    }
    out.push_str(&text[cursor..]);
    Ok(Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> roxmltree::Document<'_> {
        roxmltree::Document::parse_with_options(
            text,
            roxmltree::ParsingOptions {
                allow_dtd: true,
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn patch(text: &str) -> Result<Cow<'_, str>, String> {
        apply(text, &parse(text))
    }

    #[test]
    fn only_missing_counters_are_patched_once() {
        let xml = r#"<!DOCTYPE TestRun [<!ATTLIST Counters executed CDATA "1">]>
            <TestRun><Counters/><Counters executed=""/><Counters executed='3'></Counters></TestRun>"#;
        let out = patch(xml).unwrap();
        assert!(matches!(out, Cow::Owned(_)));
        assert_eq!(
            out,
            xml.replace("<Counters/>", r#"<Counters executed="1"/>"#)
        );
        let doc = parse(&out);
        let values: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name("Counters"))
            .map(|n| n.attribute("executed"))
            .collect();
        assert_eq!(values, [Some("1"), Some(""), Some("3")]);
        assert!(matches!(patch(&out), Ok(Cow::Borrowed(_))));
    }

    #[test]
    fn first_binding_wins_and_values_are_decoded_once() {
        let xml = r#"<?xml version='1.0'?><!DOCTYPE C [
          <!ELEMENT C EMPTY>
          <!ATTLIST C a CDATA #IMPLIED b CDATA #REQUIRED c (ok|no) #FIXED 'ok'>
          <!ATTLIST C a CDATA 'no' c CDATA 'no' d NMTOKENS '  A   B  '
                 e CDATA '&#49; &amp;lt; &quot; &apos; &lt;' f CDATA '  x  '>
        ]><C/>"#;
        let out = patch(xml).unwrap();
        let doc = parse(&out);
        let root = doc.root_element();
        assert_eq!(root.attribute("a"), None);
        assert_eq!(root.attribute("b"), None);
        assert_eq!(root.attribute("c"), Some("ok"));
        assert_eq!(root.attribute("d"), Some("A B"));
        assert_eq!(root.attribute("e"), Some("1 &lt; \" ' <"));
        assert_eq!(root.attribute("f"), Some("  x  "));
    }

    #[test]
    fn decoys_do_not_create_declarations() {
        for xml in [
            r#"<?pi <!DOCTYPE C [<!ATTLIST C a CDATA 'x'>]>?><C/>"#,
            r#"<!-- <!ATTLIST C a CDATA 'x'> --><C/>"#,
            r#"<!DOCTYPE C [<!-- <!ATTLIST C a CDATA 'x'> -->]><C/>"#,
            r#"<!DOCTYPE C [<!ENTITY x "<!ATTLIST C a CDATA 'x'>">]><C/>"#,
            r#"<C a="&lt;!ATTLIST C b CDATA 'x'>"><![CDATA[<!ATTLIST C c CDATA 'x'>]]></C>"#,
            r#"<!DOCTYPE C [<!ATTLIST D a CDATA 'x'>]><C/>"#,
            r#"<!DOCTYPE C [<!ATTLIST C a CDATA #FIXED 'x'>]><C a='y'/>"#,
        ] {
            assert!(matches!(patch(xml), Ok(Cow::Borrowed(_))), "{xml}");
        }
    }

    #[test]
    fn names_are_matched_lexically() {
        let xml = r#"<!DOCTYPE C [<!ATTLIST p:C a CDATA '1' p:b CDATA '2'>]>
            <C xmlns:p='urn:x' xmlns:q='urn:x'><p:C p:a='0'/><q:C/></C>"#;
        let out = patch(xml).unwrap();
        let doc = parse(&out);
        let root = doc.root_element();
        let first = root.first_element_child().unwrap();
        assert_eq!(first.attribute("a"), Some("1"));
        assert_eq!(first.attribute(("urn:x", "a")), Some("0"));
        assert_eq!(first.attribute(("urn:x", "b")), Some("2"));
        assert!(!root.last_element_child().unwrap().has_attribute("a"));
    }

    #[test]
    fn reject_unsupported_or_ambiguous_insertions() {
        for xml in [
            r#"<!DOCTYPE C [<!ATTLIST C a CDATA '&outside;'>]><C/>"#,
            r#"<!DOCTYPE C [<!ATTLIST C a CDATA '&#0;'>]><C/>"#,
            r#"<!DOCTYPE C [<!ATTLIST C xmlns CDATA 'urn:x'>]><C/>"#,
            r#"<!DOCTYPE C [<!ATTLIST C p:a CDATA 'x'>]><C/>"#,
            r#"<!DOCTYPE C [<!ATTLIST C p:a CDATA 'x'>]><C xmlns:p='urn:x' xmlns:q='urn:x' q:a='y'/>"#,
            r#"<!DOCTYPE C [<!ATTLIST C p:a CDATA 'x' q:a CDATA 'y'>]><C xmlns:p='urn:x' xmlns:q='urn:x'/>"#,
            r#"<!DOCTYPE R [<!ENTITY item '<C/>'><!ATTLIST C a CDATA 'x'>]><R>&item;</R>"#,
        ] {
            assert!(patch(xml).is_err(), "{xml}");
        }
    }

    #[test]
    fn external_identifiers_are_opaque() {
        let xml = r#"<!DOCTYPE C SYSTEM "urn:ignored[subset" [
            <!ENTITY external SYSTEM 'urn:ignored'>
            <!ATTLIST C a CDATA 'ok'>
        ]><C/>"#;
        let out = patch(xml).unwrap();
        assert_eq!(parse(&out).root_element().attribute("a"), Some("ok"));
        assert!(patch(&xml.replace("'ok'", "'&external;'")).is_err());
    }

    #[test]
    fn added_bytes_are_bounded_across_elements() {
        let xml = format!(
            "<!DOCTYPE R [<!ATTLIST C a CDATA '{}'>]><R>{}</R>",
            "x".repeat(10_000),
            "<C/>".repeat(1000)
        );
        assert!(patch(&xml).is_err());
    }

    #[test]
    fn explicit_names_are_not_truncated_and_whitespace_is_preserved() {
        let name = "a".repeat(65_536);
        let xml = format!("<!DOCTYPE C [<!ATTLIST C {name} CDATA 'x'>]><C {name} \t = 'y'/>");
        assert!(matches!(patch(&xml), Ok(Cow::Borrowed(_))));
    }

    #[test]
    fn default_namespace_and_non_ascii_text_keep_byte_positions() {
        let xml = r#"<!DOCTYPE R [
          <!ATTLIST C xml:space (default|preserve) 'preserve' a CDATA 'é&#x1F600;'>
        ]><R xmlns='urn:test'>π<C a = 'β'/><C/></R>"#;
        let out = patch(xml).unwrap();
        let doc = parse(&out);
        let root = doc.root_element();
        assert_eq!(
            root.first_element_child().unwrap().attribute("a"),
            Some("β")
        );
        let last = root.last_element_child().unwrap();
        assert_eq!(last.attribute("a"), Some("é😀"));
        assert_eq!(
            last.attribute(("http://www.w3.org/XML/1998/namespace", "space")),
            Some("preserve")
        );
    }
}
