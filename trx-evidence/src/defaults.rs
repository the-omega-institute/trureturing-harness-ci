//! DTD support for TRX. Prepare the internal subset before roxmltree sees
//! entity replacement text. Then apply declarations to original start tags.
//! No external resolution, filesystem access, or validating DTD semantics.
mod dtd;

use crate::policy::{Action, decide};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

const MAX_ADDED: usize = 10_000_000;
const INVALID: &str = "Invalid or unsupported internal XML attribute declaration.";
const SPACE: [char; 4] = [' ', '\r', '\n', '\t'];

/// A literal space is collapsed after XML whitespace normalization. Whitespace
/// from a character reference in an explicit attribute remains a character.
fn normalize(value: &str) -> String {
    let mut out = String::new();
    for word in value.split(' ').filter(|s| !s.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn escape(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\r' => out.push_str("&#13;"),
            '\n' => out.push_str("&#10;"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Decode only the first stage of internal declarations. Named references
/// and body markup are interpreted by the ordinary XML parser.
pub(crate) fn prepare(text: &str) -> Result<Cow<'_, str>, String> {
    if !text.contains("<!DOCTYPE") {
        return Ok(Cow::Borrowed(text));
    }
    let subset = dtd::parse(text, true)?;
    let mut namespace = subset.default_namespace;
    let mut prepared = Cow::Borrowed(text);
    if !subset.edits.is_empty() {
        let mut out = String::new();
        let mut cursor = 0;
        let mut budget = MAX_ADDED;
        for (range, replacement) in subset.edits {
            budget = budget
                .checked_sub(replacement.len().saturating_sub(range.len()))
                .ok_or(INVALID)?;
            out.push_str(text.get(cursor..range.start).ok_or(INVALID)?);
            out.push_str(&replacement);
            cursor = range.end;
        }
        out.push_str(&text[cursor..]);
        namespace = dtd::parse(&out, false)?.default_namespace;
        prepared = Cow::Owned(out);
    }
    // Default namespace declarations are not exposed in node.attributes().
    // Apply all defaults together so namespace declarations and ordinary
    // attributes share a single policy budget. The next pass is idempotent.
    if namespace {
        let mapped = crate::xml::prepare(&prepared)?;
        let doc = crate::xml::parse(&mapped)?;
        if let Cow::Owned(patched) = augment(&prepared, &doc, true)? {
            return Ok(Cow::Owned(patched));
        }
    }
    Ok(prepared)
}

// Test lexical presence on this tag only, not an inherited binding. The
// input was parsed already, so every attribute has a quoted value.
fn has_default_namespace(mut tag: &str) -> Result<bool, String> {
    loop {
        tag = tag.trim_start_matches(SPACE);
        if tag.starts_with(['>', '/']) {
            return Ok(false);
        }
        let (key, rest) = tag.split_once('=').ok_or(INVALID)?;
        if key.trim_end_matches(SPACE) == "xmlns" {
            return Ok(true);
        }
        let value = rest.trim_start_matches(SPACE);
        let quote = value
            .chars()
            .next()
            .filter(|c| matches!(c, '\'' | '"'))
            .ok_or(INVALID)?;
        tag = value[1..].split_once(quote).ok_or(INVALID)?.1;
    }
}

pub(crate) fn apply<'a>(
    text: &'a str,
    doc: &roxmltree::Document<'_>,
) -> Result<Cow<'a, str>, String> {
    augment(text, doc, false)
}

fn augment<'a>(
    text: &'a str,
    doc: &roxmltree::Document<'_>,
    allow_namespace: bool,
) -> Result<Cow<'a, str>, String> {
    let root = doc.root_element().range().start;
    let prolog = text.get(..root).ok_or(INVALID)?;
    if !prolog.contains("<!ATTLIST") {
        return Ok(Cow::Borrowed(text));
    }
    // DTD declarations match the original QName. The parser projects two
    // reserved prefixes to local names without moving any attribute offsets.
    // Reject an unrelated document even if its byte length happens to match.
    if !std::ptr::eq(text, doc.input_text()) && crate::xml::prepare(text)? != doc.input_text() {
        return Err(INVALID.into());
    }
    let rules = dtd::parse(prolog, false)?.rules;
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
        let mut present = BTreeMap::new();
        for attr in node.attributes() {
            let raw = text.get(attr.range()).ok_or(INVALID)?;
            let (key, _) = raw.split_once('=').ok_or(INVALID)?;
            present.insert(key.trim_end_matches(SPACE), attr);
        }
        let mut inserted = BTreeSet::new();
        let mut changes = Vec::new();
        for rule in defaults {
            let name = rule.name;
            let namespace = name == "xmlns";
            let attr = present.get(name);
            if let Some(attr) = attr
                && rule.tokenized
            {
                let value = normalize(attr.value());
                if value != attr.value() {
                    if start < root {
                        return Err(INVALID.into());
                    }
                    let range = attr.range();
                    let raw = text.get(range.clone()).ok_or(INVALID)?;
                    let from = range.start + raw.find(['\'', '"']).ok_or(INVALID)?;
                    let quoted = escape(&value);
                    budget = budget
                        .checked_sub(quoted.len().saturating_sub(range.end - from))
                        .ok_or(INVALID)?;
                    changes.push((from, range.end, quoted));
                }
            }
            let Some(quoted) = &rule.default else {
                continue;
            };
            let explicit = attr.is_some() || namespace && has_default_namespace(&tag[end..])?;
            let bytes = name.len() + quoted.len() + 2;
            match decide(explicit, root, start, cursor, insert, bytes, budget) {
                Action::Keep => continue,
                Action::Reject => return Err(INVALID.into()),
                Action::Insert(rest) => budget = rest,
            }
            if namespace && !allow_namespace {
                return Err(INVALID.into());
            }
            if let Some((prefix, local)) = name.split_once(':') {
                let uri = if prefix == "xml" {
                    "http://www.w3.org/XML/1998/namespace"
                } else {
                    node.lookup_namespace_uri(Some(prefix)).ok_or_else(|| {
                        dtd::at(
                            text,
                            rule.offset,
                            format!("'{prefix}' is an undeclared prefix."),
                        )
                    })?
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
        changes.sort_unstable_by_key(|a| a.0);
        for (from, to, quoted) in changes {
            out.push_str(text.get(cursor..from).ok_or(INVALID)?);
            out.push_str(&quoted);
            cursor = to;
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

#[cfg(test)]
mod subset_tests {
    use super::*;

    fn prepared(xml: &str) -> Result<String, String> {
        let input = prepare(xml)?;
        let doc = crate::xml::parse(&input)?;
        let patched = apply(&input, &doc)?;
        crate::xml::parse(&patched)?;
        Ok(patched.into_owned())
    }

    #[test]
    fn declared_tokens_normalize_explicit_values_in_tag_order() {
        let xml = r#"<!DOCTYPE C [
            <!ATTLIST C id ID #REQUIRED a (Passed|Failed) "Failed" t CDATA #IMPLIED b NMTOKENS #IMPLIED>
            <!ATTLIST C extra CDATA "1">
        ]><C b="   x   y " t=" t  " a='  Passed ' id= ' i '/>"#;
        let out = prepared(xml).unwrap();
        let doc = crate::xml::parse(&out).unwrap();
        let n = doc.root_element();
        for (key, value) in [
            ("id", "i"),
            ("t", " t  "),
            ("a", "Passed"),
            ("b", "x y"),
            ("extra", "1"),
        ] {
            assert_eq!(n.attribute(key), Some(value));
        }
        assert_eq!(prepared(&out).unwrap(), out);
    }

    #[test]
    fn numeric_markup_and_predefined_escape_are_distinct() {
        for (replacement, children) in [
            ("<C/>", 1),
            ("&#60;C/>", 1),
            ("&lt;C/>", 0),
            ("&#x26;lt;C/>", 0),
        ] {
            let xml = format!(r#"<!DOCTYPE R [<!ENTITY child "{replacement}">]><R>&child;</R>"#);
            let out = prepared(&xml).unwrap();
            let doc = crate::xml::parse(&out).unwrap();
            assert_eq!(
                doc.descendants().filter(|n| n.has_tag_name("C")).count(),
                children
            );
        }
    }

    #[test]
    fn alias_in_body_and_default_decodes_exactly_twice() {
        let xml = r#"<!DOCTYPE C [<!ENTITY x "P&#97;ssed"><!ENTITY y "&#38;x;">
            <!ATTLIST C a CDATA "&y;" b CDATA "&#38;x;">]><C c="&y;"/>"#;
        let out = prepared(xml).unwrap();
        let doc = crate::xml::parse(&out).unwrap();
        let n = doc.root_element();
        assert_eq!(n.attribute("a"), Some("Passed"));
        assert_eq!(n.attribute("b"), Some("&x;"));
        assert_eq!(n.attribute("c"), Some("Passed"));
    }

    #[test]
    fn parameter_replacement_must_be_a_complete_declaration() {
        let xml = r#"<!DOCTYPE R [<!ENTITY % p "<!ATTLIST 数据 a CDATA &#39;2&#39;>">%p;]><R><数据/></R>"#;
        let out = prepared(xml).unwrap();
        let doc = crate::xml::parse(&out).unwrap();
        assert_eq!(
            doc.root_element()
                .first_element_child()
                .unwrap()
                .attribute("a"),
            Some("2")
        );
        assert!(prepare(&xml.replace("&#39;>", "&#39;")).is_err());
        assert!(prepare(r#"<!DOCTYPE R [<!ENTITY % p SYSTEM 'urn:ignored'>%p;]><R/>"#).is_err());
    }

    #[test]
    fn namespace_defaults_respect_a_local_explicit_binding() {
        let xml = r#"<!DOCTYPE R [<!ATTLIST C xmlns CDATA 'urn:c' a CDATA '1'>]>
        <R xmlns='urn:parent'><C/><C xmlns='urn:explicit'/></R>"#;
        let out = prepared(xml).unwrap();
        let doc = crate::xml::parse(&out).unwrap();
        let nodes: Vec<_> = doc.descendants().filter(|n| n.has_tag_name("C")).collect();
        assert_eq!(nodes[0].tag_name().namespace(), Some("urn:c"));
        assert_eq!(nodes[1].tag_name().namespace(), Some("urn:explicit"));
        assert!(nodes.iter().all(|n| n.attribute("a") == Some("1")));
    }

    #[test]
    fn malformed_unused_declarations_fail_at_the_original_utf16_position() {
        assert_eq!(
            prepare("<!DOCTYPE R [\r\n<!--😀--><!ENTITY e '&#xD800;'>]><R/>").unwrap_err(),
            "'�', hexadecimal value 0xD800, is an invalid character. Line 2, position 25."
        );
        for (decl, msg) in [
            ("<!ELEMENT R (C,)>", "Name cannot begin with the ')'"),
            ("<!ELEMENT R (C,D|E)>", "Invalid content model."),
            (
                "<!ATTLIST R a NOTATION (1|2) '1'>",
                "Name cannot begin with the '1'",
            ),
            (
                "<!ATTLIST R a CDATA #IMPLIED a CDATA '&#0;'>",
                "'.', hexadecimal value 0x00",
            ),
            ("<!NOTATION n OTHER>", "Expecting a system identifier"),
            ("<!ENTITY e '&foo'>", "''' is an unexpected token."),
            ("<?XML version='1.0'?>", "'XML' is an invalid name"),
        ] {
            let err = prepare(&format!("<!DOCTYPE R [{decl}]><R/>")).unwrap_err();
            assert!(err.starts_with(msg), "{err}");
        }
    }

    #[test]
    fn cyclic_undeclared_and_external_defaults_never_resolve() {
        for decl in [
            r#"<!ENTITY a "&a;">"#,
            r#"<!ENTITY a SYSTEM "urn:unavailable">"#,
            "",
        ] {
            assert!(
                prepared(&format!(
                    "<!DOCTYPE R [{decl}<!ATTLIST R a CDATA '&a;'>]><R/>"
                ))
                .is_err()
            );
        }
        let xml = r#"<!DOCTYPE R [<!ELEMENT R ((A|B)+,C?)><!ELEMENT A (#PCDATA|C)*>
             <!NOTATION t PUBLIC "test"><!ENTITY unreferenced "&unknown;">]><R/>"#;
        assert_eq!(prepared(xml).unwrap(), xml);
    }
}
