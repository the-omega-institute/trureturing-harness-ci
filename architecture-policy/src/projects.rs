use crate::{Check, FailureKind, diagnostic, fail, normalized, ordinal, policy, read};
use std::borrow::Cow;
use std::collections::HashSet;
use std::path::Path;

pub const FUNCTIONAL: &[&str] = &[
    "../../StrataLint.Cli/StrataLint.Cli.csproj",
    "../../TestSupport/StrataLint.AdmissionTestSupport/StrataLint.AdmissionTestSupport.csproj",
    "../../TestSupport/StrataLint.CliTestSupport/StrataLint.CliTestSupport.csproj",
    "../../TestSupport/StrataLint.ConfigurationTestSupport/StrataLint.ConfigurationTestSupport.csproj",
    "../../TestSupport/StrataLint.DeclaredTemplateTestSupport/StrataLint.DeclaredTemplateTestSupport.csproj",
    "../../TestSupport/StrataLint.LeanTestSupport/StrataLint.LeanTestSupport.csproj",
    "../../TestSupport/StrataLint.ProcessTestSupport/StrataLint.ProcessTestSupport.csproj",
    "../../TestSupport/StrataLint.RegistrationTestSupport/StrataLint.RegistrationTestSupport.csproj",
    "../../TestSupport/StrataLint.RuleTestSupport/StrataLint.RuleTestSupport.csproj",
    "../../TestSupport/StrataLint.TestSupport/StrataLint.TestSupport.csproj",
];

pub const ARCHITECTURE: &[&str] = &[
    "../../StrataLint.Cli/StrataLint.Cli.csproj",
    "../../StrataLint.Configuration/StrataLint.Configuration.csproj",
    "../../StrataLint.Engine/StrataLint.Engine.csproj",
    "../../StrataLint.FileMap/StrataLint.FileMap.csproj",
    "../../StrataLint.Scribe/StrataLint.Scribe.csproj",
    "../../StrataLint.TestEvidence/StrataLint.TestEvidence.csproj",
    "../../TestSupport/StrataLint.AdmissionTestSupport/StrataLint.AdmissionTestSupport.csproj",
    "../../TestSupport/StrataLint.ConfigurationTestSupport/StrataLint.ConfigurationTestSupport.csproj",
    "../../TestSupport/StrataLint.ProcessTestSupport/StrataLint.ProcessTestSupport.csproj",
    "../../TestSupport/StrataLint.RegistrationTestSupport/StrataLint.RegistrationTestSupport.csproj",
    "../../TestSupport/StrataLint.TestSupport/StrataLint.TestSupport.csproj",
];

pub const SCRIBE: &[&str] = &[
    "../../StrataLint.Scribe/StrataLint.Scribe.csproj",
    "../../TestSupport/StrataLint.RegistrationTestSupport/StrataLint.RegistrationTestSupport.csproj",
    "../../TestSupport/StrataLint.TestSupport/StrataLint.TestSupport.csproj",
];

fn xml_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\r' | '\t')
}

// Only consume a complete declaration pseudo-attribute. A failed match must
// leave the cursor in place for an optional attribute or the final check.
fn attribute<'a>(input: &mut &'a str, name: &str) -> Option<&'a str> {
    let rest = input
        .strip_prefix(xml_space)?
        .trim_start_matches(xml_space)
        .strip_prefix(name)?
        .trim_start_matches(xml_space)
        .strip_prefix('=')?
        .trim_start_matches(xml_space);
    let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let (value, tail) = rest[1..].split_once(quote)?;
    if !value.encode_utf16().all(policy::xml_attribute_unit) {
        return None;
    }
    *input = tail;
    Some(value)
}

// roxmltree checks the document structure but discards declaration values.
// Keep the byte order seen by the reader until those values have been checked.
fn declaration_valid(after: &str, detected: policy::Encoding, ascii: bool) -> bool {
    use policy::{Declaration, Encoding::*};
    let Some((mut fields, _)) = after.split_once("?>") else {
        return false;
    };
    let Some(version) = attribute(&mut fields, "version") else {
        return false;
    };
    let label = attribute(&mut fields, "encoding").map(str::to_ascii_lowercase);
    let standalone = attribute(&mut fields, "standalone");
    if !fields.trim_matches(xml_space).is_empty() {
        return false;
    }
    let encoding = match label.as_deref() {
        None | Some("ucs-4") => Declaration::Detected,
        Some("utf-8") => Declaration::Exact(Utf8),
        Some("utf-16" | "ucs-2" | "iso-10646-ucs-2") => Declaration::Utf16,
        Some("utf-16le") => Declaration::Exact(Utf16Le),
        Some("utf-16be") => Declaration::Exact(Utf16Be),
        Some("utf-32" | "utf-32le") => Declaration::Exact(Utf32Le),
        Some("utf-32be") => Declaration::Exact(Utf32Be),
        Some("us-ascii" | "ascii") => Declaration::Ascii,
        Some(_) => Declaration::Unsupported,
    };
    policy::xml_declaration(
        version.as_bytes(),
        standalone.map(str::as_bytes),
        encoding,
        detected,
        ascii,
    )
}

pub(super) fn valid_initial_unit(byte: u8) -> bool {
    policy::xml_initial_unit(byte, NAME_START, NAME_EXTRA)
}

fn ncname(name: &str) -> bool {
    !name.is_empty()
        && name
            .encode_utf16()
            .enumerate()
            .all(|(i, u)| policy::xml_name_unit(u, i == 0, NAME_START, NAME_EXTRA))
}

fn qualified(name: &str) -> bool {
    match name.split_once(':') {
        Some((prefix, local)) => ncname(prefix) && ncname(local),
        None => ncname(name),
    }
}

fn element_name(raw: &str) -> &str {
    raw[1..]
        .split(|c| xml_space(c) || matches!(c, '/' | '>'))
        .next()
        .unwrap_or_default()
}

// roxmltree omits namespace declarations from attributes(). Walk the already
// parsed start tag in source order, skipping quoted data as a single value.
// Each offset points at the opening quote, relative to this element.
pub(super) fn fields(raw: &str) -> impl Iterator<Item = (&str, usize)> {
    let mut tail = &raw[1 + element_name(raw).len()..];
    std::iter::from_fn(move || {
        tail = tail.trim_start_matches(xml_space);
        if tail.starts_with(['/', '>']) {
            return None;
        }
        let (key, rest) = tail.split_once('=')?;
        let rest = rest.trim_start_matches(xml_space);
        let quote = rest.chars().next()?;
        let (_, remaining) = rest[1..].split_once(quote)?;
        tail = remaining;
        Some((key.trim_end_matches(xml_space), raw.len() - rest.len()))
    })
}

// roxmltree 0.21.2 treats p:xmlns as a default namespace declaration
// and rejects elements with implicit xml or xmlns prefixes. Escape just
// names in markup, including possible collisions, before namespace lookup.
// Keep prefixes on attributes so the parser checks bindings and duplicate
// expanded names even when the declaration follows the attribute.
fn parser_input<'a>(
    path: &Path,
    text: &'a str,
    start: usize,
) -> Result<Cow<'a, str>, (FailureKind, String)> {
    use policy::ElementPrefix;
    use xmlparser::{ElementEnd, Token, Tokenizer};
    let mut out = String::new();
    let mut copied = 0;
    for token in Tokenizer::from_fragment(text, start..text.len()) {
        let token = token.map_err(|e| {
            (
                FailureKind::UnsupportedSyntax,
                format!("{}: {e}", path.display()),
            )
        })?;
        let (begin, end, replacement) = match token {
            Token::ElementStart { prefix, local, .. }
            | Token::ElementEnd {
                end: ElementEnd::Close(prefix, local),
                ..
            } => match policy::element_prefix(prefix.as_bytes()) {
                kind @ (ElementPrefix::Xml | ElementPrefix::Xmlns) => {
                    if !ncname(local.as_str()) {
                        return Err((
                            FailureKind::UnsupportedSyntax,
                            format!("{}: invalid XML element name", path.display()),
                        ));
                    }
                    let marker = if matches!(kind, ElementPrefix::Xml) {
                        "_xml_"
                    } else {
                        "_xmlns_"
                    };
                    (prefix.start(), local.start(), marker)
                }
                ElementPrefix::Ordinary if prefix.is_empty() && local.starts_with('_') => {
                    (local.start(), local.start(), "_")
                }
                _ => continue,
            },
            Token::Attribute { prefix, local, .. }
                if policy::ordinary_xmlns(
                    prefix.as_bytes(),
                    local.trim_start_matches('_').as_bytes(),
                ) =>
            {
                (local.start(), local.start(), "_")
            }
            _ => continue,
        };
        out.push_str(&text[copied..begin]);
        out.push_str(replacement);
        copied = end;
    }
    if copied == 0 {
        return Ok(Cow::Borrowed(text));
    }
    out.push_str(&text[copied..]);
    Ok(Cow::Owned(out))
}

pub(super) fn expanded_element<'a>(node: roxmltree::Node<'a, '_>) -> (&'a str, Option<&'a str>) {
    let tag = node.tag_name();
    let name = tag.name();
    if name.starts_with('_')
        && !element_name(&node.document().input_text()[node.range()]).contains(':')
    {
        if let Some(local) = name.strip_prefix("_xml_") {
            return (local, Some(roxmltree::NS_XML_URI));
        }
        if let Some(local) = name.strip_prefix("_xmlns_") {
            return (local, Some(roxmltree::NS_XMLNS_URI));
        }
        return (&name[1..], tag.namespace());
    }
    (name, tag.namespace())
}

fn validate_element(path: &Path, node: roxmltree::Node<'_, '_>) -> Check {
    let doc = node.document();
    let span = node.range();
    let raw = &doc.input_text()[span.clone()];
    let error = |offset, reason: &str| {
        let pos = doc.text_pos_at(span.start + offset);
        (
            FailureKind::UnsupportedSyntax,
            format!("{}:{pos}: {reason}", path.display()),
        )
    };
    if !qualified(element_name(raw)) {
        return Err(error(1, "invalid XML element name"));
    }
    let mut declarations = HashSet::new();
    for (key, quote) in fields(raw) {
        if !qualified(key) {
            return Err(error(quote, "invalid XML attribute name"));
        }
        if key == "xmlns" || key.starts_with("xmlns:") {
            let prefix = key.strip_prefix("xmlns:");
            if !policy::namespace_declaration(prefix.map(str::as_bytes), !declarations.insert(key))
            {
                return Err(error(
                    quote,
                    "duplicate or reserved XML namespace declaration",
                ));
            }
            // The parser validates the reserved xml prefix and omits its binding.
            if prefix != Some("xml")
                && !policy::valid_namespace_binding(
                    prefix.is_some(),
                    node.lookup_namespace_uri(prefix)
                        .unwrap_or_default()
                        .as_bytes(),
                )
            {
                return Err(error(quote, "Invalid namespace declaration."));
            }
        } else if key == "xml:space"
            && let Some(a) = node.attribute_node(("http://www.w3.org/XML/1998/namespace", "space"))
            && !policy::valid_xml_space(a.value().trim_matches(xml_space).as_bytes())
        {
            return Err(error(
                a.range().start - span.start,
                &format!("invalid xml:space value '{}'", a.value()),
            ));
        }
    }
    Ok(())
}

pub(super) fn document(
    path: &Path,
    inspect: impl FnOnce(&roxmltree::Document<'_>) -> Check,
) -> Check {
    let (encoding, text) = crate::read_text(path, true)?;
    let declaration = text
        .strip_prefix("<?xml")
        .filter(|tail| tail.starts_with(xml_space));
    if !policy::xml_start(text.as_bytes())
        || text.starts_with("<?xml?")
        || declaration.is_some_and(|tail| !declaration_valid(tail, encoding, text.is_ascii()))
    {
        return Err((
            FailureKind::UnsupportedSyntax,
            format!(
                "{}: invalid or incompatible XML declaration",
                path.display()
            ),
        ));
    }
    // The declaration was checked above with the stream reader's grammar.
    let start = declaration
        .and_then(|_| text.find("?>"))
        .map_or(0, |pos| pos + 2);
    let text = parser_input(path, &text, start)?;
    let doc = roxmltree::Document::parse(&text).map_err(|e| {
        (
            FailureKind::UnsupportedSyntax,
            format!("{}: {e}", path.display()),
        )
    })?;
    // A valid leading declaration may appear as a PI when its separator is
    // a tab or line break. Inspect parsed targets, never comment or CDATA text.
    for node in doc.descendants() {
        if node.is_element() {
            validate_element(path, node)?;
            continue;
        }
        let Some(pi) = node.pi() else { continue };
        // The parser skips optional spaces. Inspect the raw bytes after the
        // target to distinguish a legal separator from unseparated PI data.
        let span = node.range();
        let suffix = text[span.clone()]
            .strip_prefix("<?")
            .and_then(|s| s.strip_prefix(pi.target))
            .unwrap_or_default();
        if !ncname(pi.target)
            || !policy::xml_instruction(
                pi.target.as_bytes(),
                suffix.as_bytes(),
                span.start,
                declaration.is_some(),
            )
        {
            let reason = if pi.target.eq_ignore_ascii_case("xml") {
                "reserved"
            } else {
                "invalid"
            };
            return Err((
                FailureKind::UnsupportedSyntax,
                format!(
                    "{}: {reason} XML processing instruction target '{}'",
                    path.display(),
                    pi.target
                ),
            ));
        }
    }
    inspect(&doc)
}

pub fn references(path: &Path, expected: &[&str]) -> Check {
    document(path, |doc| {
        let mut actual: Vec<_> = doc
            .descendants()
            .filter_map(|node| {
                policy::reference(
                    node.is_element(),
                    expanded_element(node).0.as_bytes(),
                    b"ProjectReference",
                    node.attributes()
                        .find(|a| a.namespace().is_none() && a.name() == "Include")
                        .map(|a| a.value()),
                )
            })
            .collect();
        actual.sort_by(|a, b| ordinal(a, b));
        diagnostic::ordered(expected, &actual)
    })
}

pub fn solution(path: &Path) -> Check {
    const TRUTH: &str = r#""Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj","#;
    let text = normalized(&read(path)?);
    let lines: Vec<_> = text.lines().collect();
    let matches: Vec<_> = lines
        .iter()
        .map(|s| policy::solution_line(s.starts_with("Project("), s.contains(TRUTH)))
        .collect();
    match policy::single(&matches) {
        policy::Cardinality::One(_) => Ok(()),
        policy::Cardinality::Empty => fail("Assert.Single() Failure: The collection was empty"),
        policy::Cardinality::Multiple => {
            let projects: Vec<_> = lines
                .into_iter()
                .zip(matches)
                .filter_map(|(line, hit)| hit.then_some(line))
                .collect();
            fail(format!(
                "Assert.Single() Failure: The collection contained {} items\nCollection: {}",
                projects.len(),
                diagnostic::strings(&projects)
            ))
        }
    }
}

// Disjoint XML 1.0 fourth edition NCName intervals from the pinned
// XmlCharType flags (see NOTICE). EXTRA contains continuation-only units.
#[rustfmt::skip]
const NAME_START: &[(u16, u16)] = &[
    (0x0041, 0x005a), (0x005f, 0x005f), (0x0061, 0x007a), (0x00c0, 0x00d6), (0x00d8, 0x00f6),
    (0x00f8, 0x0131), (0x0134, 0x013e), (0x0141, 0x0148), (0x014a, 0x017e), (0x0180, 0x01c3),
    (0x01cd, 0x01f0), (0x01f4, 0x01f5), (0x01fa, 0x0217), (0x0250, 0x02a8), (0x02bb, 0x02c1),
    (0x0386, 0x0386), (0x0388, 0x038a), (0x038c, 0x038c), (0x038e, 0x03a1), (0x03a3, 0x03ce),
    (0x03d0, 0x03d6), (0x03da, 0x03da), (0x03dc, 0x03dc), (0x03de, 0x03de), (0x03e0, 0x03e0),
    (0x03e2, 0x03f3), (0x0401, 0x040c), (0x040e, 0x044f), (0x0451, 0x045c), (0x045e, 0x0481),
    (0x0490, 0x04c4), (0x04c7, 0x04c8), (0x04cb, 0x04cc), (0x04d0, 0x04eb), (0x04ee, 0x04f5),
    (0x04f8, 0x04f9), (0x0531, 0x0556), (0x0559, 0x0559), (0x0561, 0x0586), (0x05d0, 0x05ea),
    (0x05f0, 0x05f2), (0x0621, 0x063a), (0x0641, 0x064a), (0x0671, 0x06b7), (0x06ba, 0x06be),
    (0x06c0, 0x06ce), (0x06d0, 0x06d3), (0x06d5, 0x06d5), (0x06e5, 0x06e6), (0x0905, 0x0939),
    (0x093d, 0x093d), (0x0958, 0x0961), (0x0985, 0x098c), (0x098f, 0x0990), (0x0993, 0x09a8),
    (0x09aa, 0x09b0), (0x09b2, 0x09b2), (0x09b6, 0x09b9), (0x09dc, 0x09dd), (0x09df, 0x09e1),
    (0x09f0, 0x09f1), (0x0a05, 0x0a0a), (0x0a0f, 0x0a10), (0x0a13, 0x0a28), (0x0a2a, 0x0a30),
    (0x0a32, 0x0a33), (0x0a35, 0x0a36), (0x0a38, 0x0a39), (0x0a59, 0x0a5c), (0x0a5e, 0x0a5e),
    (0x0a72, 0x0a74), (0x0a85, 0x0a8b), (0x0a8d, 0x0a8d), (0x0a8f, 0x0a91), (0x0a93, 0x0aa8),
    (0x0aaa, 0x0ab0), (0x0ab2, 0x0ab3), (0x0ab5, 0x0ab9), (0x0abd, 0x0abd), (0x0ae0, 0x0ae0),
    (0x0b05, 0x0b0c), (0x0b0f, 0x0b10), (0x0b13, 0x0b28), (0x0b2a, 0x0b30), (0x0b32, 0x0b33),
    (0x0b36, 0x0b39), (0x0b3d, 0x0b3d), (0x0b5c, 0x0b5d), (0x0b5f, 0x0b61), (0x0b85, 0x0b8a),
    (0x0b8e, 0x0b90), (0x0b92, 0x0b95), (0x0b99, 0x0b9a), (0x0b9c, 0x0b9c), (0x0b9e, 0x0b9f),
    (0x0ba3, 0x0ba4), (0x0ba8, 0x0baa), (0x0bae, 0x0bb5), (0x0bb7, 0x0bb9), (0x0c05, 0x0c0c),
    (0x0c0e, 0x0c10), (0x0c12, 0x0c28), (0x0c2a, 0x0c33), (0x0c35, 0x0c39), (0x0c60, 0x0c61),
    (0x0c85, 0x0c8c), (0x0c8e, 0x0c90), (0x0c92, 0x0ca8), (0x0caa, 0x0cb3), (0x0cb5, 0x0cb9),
    (0x0cde, 0x0cde), (0x0ce0, 0x0ce1), (0x0d05, 0x0d0c), (0x0d0e, 0x0d10), (0x0d12, 0x0d28),
    (0x0d2a, 0x0d39), (0x0d60, 0x0d61), (0x0e01, 0x0e2e), (0x0e30, 0x0e30), (0x0e32, 0x0e33),
    (0x0e40, 0x0e45), (0x0e81, 0x0e82), (0x0e84, 0x0e84), (0x0e87, 0x0e88), (0x0e8a, 0x0e8a),
    (0x0e8d, 0x0e8d), (0x0e94, 0x0e97), (0x0e99, 0x0e9f), (0x0ea1, 0x0ea3), (0x0ea5, 0x0ea5),
    (0x0ea7, 0x0ea7), (0x0eaa, 0x0eab), (0x0ead, 0x0eae), (0x0eb0, 0x0eb0), (0x0eb2, 0x0eb3),
    (0x0ebd, 0x0ebd), (0x0ec0, 0x0ec4), (0x0f40, 0x0f47), (0x0f49, 0x0f69), (0x10a0, 0x10c5),
    (0x10d0, 0x10f6), (0x1100, 0x1100), (0x1102, 0x1103), (0x1105, 0x1107), (0x1109, 0x1109),
    (0x110b, 0x110c), (0x110e, 0x1112), (0x113c, 0x113c), (0x113e, 0x113e), (0x1140, 0x1140),
    (0x114c, 0x114c), (0x114e, 0x114e), (0x1150, 0x1150), (0x1154, 0x1155), (0x1159, 0x1159),
    (0x115f, 0x1161), (0x1163, 0x1163), (0x1165, 0x1165), (0x1167, 0x1167), (0x1169, 0x1169),
    (0x116d, 0x116e), (0x1172, 0x1173), (0x1175, 0x1175), (0x119e, 0x119e), (0x11a8, 0x11a8),
    (0x11ab, 0x11ab), (0x11ae, 0x11af), (0x11b7, 0x11b8), (0x11ba, 0x11ba), (0x11bc, 0x11c2),
    (0x11eb, 0x11eb), (0x11f0, 0x11f0), (0x11f9, 0x11f9), (0x1e00, 0x1e9b), (0x1ea0, 0x1ef9),
    (0x1f00, 0x1f15), (0x1f18, 0x1f1d), (0x1f20, 0x1f45), (0x1f48, 0x1f4d), (0x1f50, 0x1f57),
    (0x1f59, 0x1f59), (0x1f5b, 0x1f5b), (0x1f5d, 0x1f5d), (0x1f5f, 0x1f7d), (0x1f80, 0x1fb4),
    (0x1fb6, 0x1fbc), (0x1fbe, 0x1fbe), (0x1fc2, 0x1fc4), (0x1fc6, 0x1fcc), (0x1fd0, 0x1fd3),
    (0x1fd6, 0x1fdb), (0x1fe0, 0x1fec), (0x1ff2, 0x1ff4), (0x1ff6, 0x1ffc), (0x2126, 0x2126),
    (0x212a, 0x212b), (0x212e, 0x212e), (0x2180, 0x2182), (0x3007, 0x3007), (0x3021, 0x3029),
    (0x3041, 0x3094), (0x30a1, 0x30fa), (0x3105, 0x312c), (0x4e00, 0x9fa5), (0xac00, 0xd7a3),
];
#[rustfmt::skip]
const NAME_EXTRA: &[(u16, u16)] = &[
    (0x002d, 0x002e), (0x0030, 0x0039), (0x00b7, 0x00b7), (0x02d0, 0x02d1), (0x0300, 0x0345),
    (0x0360, 0x0361), (0x0387, 0x0387), (0x0483, 0x0486), (0x0591, 0x05a1), (0x05a3, 0x05b9),
    (0x05bb, 0x05bd), (0x05bf, 0x05bf), (0x05c1, 0x05c2), (0x05c4, 0x05c4), (0x0640, 0x0640),
    (0x064b, 0x0652), (0x0660, 0x0669), (0x0670, 0x0670), (0x06d6, 0x06e4), (0x06e7, 0x06e8),
    (0x06ea, 0x06ed), (0x06f0, 0x06f9), (0x0901, 0x0903), (0x093c, 0x093c), (0x093e, 0x094d),
    (0x0951, 0x0954), (0x0962, 0x0963), (0x0966, 0x096f), (0x0981, 0x0983), (0x09bc, 0x09bc),
    (0x09be, 0x09c4), (0x09c7, 0x09c8), (0x09cb, 0x09cd), (0x09d7, 0x09d7), (0x09e2, 0x09e3),
    (0x09e6, 0x09ef), (0x0a02, 0x0a02), (0x0a3c, 0x0a3c), (0x0a3e, 0x0a42), (0x0a47, 0x0a48),
    (0x0a4b, 0x0a4d), (0x0a66, 0x0a71), (0x0a81, 0x0a83), (0x0abc, 0x0abc), (0x0abe, 0x0ac5),
    (0x0ac7, 0x0ac9), (0x0acb, 0x0acd), (0x0ae6, 0x0aef), (0x0b01, 0x0b03), (0x0b3c, 0x0b3c),
    (0x0b3e, 0x0b43), (0x0b47, 0x0b48), (0x0b4b, 0x0b4d), (0x0b56, 0x0b57), (0x0b66, 0x0b6f),
    (0x0b82, 0x0b83), (0x0bbe, 0x0bc2), (0x0bc6, 0x0bc8), (0x0bca, 0x0bcd), (0x0bd7, 0x0bd7),
    (0x0be7, 0x0bef), (0x0c01, 0x0c03), (0x0c3e, 0x0c44), (0x0c46, 0x0c48), (0x0c4a, 0x0c4d),
    (0x0c55, 0x0c56), (0x0c66, 0x0c6f), (0x0c82, 0x0c83), (0x0cbe, 0x0cc4), (0x0cc6, 0x0cc8),
    (0x0cca, 0x0ccd), (0x0cd5, 0x0cd6), (0x0ce6, 0x0cef), (0x0d02, 0x0d03), (0x0d3e, 0x0d43),
    (0x0d46, 0x0d48), (0x0d4a, 0x0d4d), (0x0d57, 0x0d57), (0x0d66, 0x0d6f), (0x0e31, 0x0e31),
    (0x0e34, 0x0e3a), (0x0e46, 0x0e4e), (0x0e50, 0x0e59), (0x0eb1, 0x0eb1), (0x0eb4, 0x0eb9),
    (0x0ebb, 0x0ebc), (0x0ec6, 0x0ec6), (0x0ec8, 0x0ecd), (0x0ed0, 0x0ed9), (0x0f18, 0x0f19),
    (0x0f20, 0x0f29), (0x0f35, 0x0f35), (0x0f37, 0x0f37), (0x0f39, 0x0f39), (0x0f3e, 0x0f3f),
    (0x0f71, 0x0f84), (0x0f86, 0x0f8b), (0x0f90, 0x0f95), (0x0f97, 0x0f97), (0x0f99, 0x0fad),
    (0x0fb1, 0x0fb7), (0x0fb9, 0x0fb9), (0x20d0, 0x20dc), (0x20e1, 0x20e1), (0x3005, 0x3005),
    (0x302a, 0x302f), (0x3031, 0x3035), (0x3099, 0x309a), (0x309d, 0x309e), (0x30fc, 0x30fe),
];
