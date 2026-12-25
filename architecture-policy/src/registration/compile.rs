//! XML semantics specific to RegisteredProgramCompileInputsExcludeBlueprintDefinitions.
use super::{Check, FailureKind, fail, forbidden, policy};
use roxmltree::{Document, Node};
use std::path::Path;

const XML: &str = "http://www.w3.org/XML/1998/namespace";
const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

pub(super) fn check(path: &Path, doc: &Document<'_>) -> Check {
    // XDocument.Load completes for this project before Assert.DoesNotContain.
    // Do not validate the next project until this assertion has passed.
    for n in doc.descendants().filter(Node::is_element) {
        if let Some(a) = n.attribute_node((XML, "space"))
            && !policy::valid_xml_space(a.value().trim_matches(SPACE).as_bytes())
        {
            let pos = doc.text_pos_at(a.range().start);
            return Err((
                FailureKind::UnsupportedSyntax,
                format!(
                    "{}:{pos}: invalid xml:space value '{}'",
                    path.display(),
                    a.value()
                ),
            ));
        }
    }
    let mut nodes = Vec::new();
    let mut first = None;
    for n in doc.descendants().filter(Node::is_element) {
        let tag = n.tag_name();
        let unqualified = policy::unqualified(tag.namespace().map(str::as_bytes));
        if policy::forbidden_compile(
            unqualified,
            tag.name().as_bytes(),
            n.attributes()
                .find(|a| a.namespace().is_none() && a.name() == "Include")
                .map(|a| a.value().as_bytes()),
            b"Blueprint",
        ) {
            first.get_or_insert(nodes.len());
        }
        if unqualified && tag.name() == "Compile" {
            nodes.push(n)
        }
    }
    if let Some(index) = first {
        let items: Vec<_> = nodes.into_iter().map(compile_text).collect();
        return fail(forbidden(&items, index));
    }
    Ok(())
}

fn escaped(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn attribute(out: &mut String, name: &str, value: &str) {
    let text = escaped(value)
        .replace('"', "&quot;")
        .replace('\t', "&#x9;")
        .replace('\r', "&#xD;")
        .replace('\n', "&#xA;");
    out.push_str(&format!(" {name}=\"{text}\""));
}

// roxmltree omits xmlns declarations from attributes(). Read only the spelling
// and order of names from the parsed start tag. Values come from the tree.
fn start<'a>(n: Node<'a, '_>, out: &mut String, scope: &mut Vec<(&'a str, &'a str)>) -> &'a str {
    let raw = &n.document().input_text()[n.range()];
    let name = raw[1..]
        .split(|c| SPACE.contains(&c) || matches!(c, '/' | '>'))
        .next()
        .unwrap_or_default();
    out.push('<');
    out.push_str(name);
    let mut required = Vec::new();
    if let Some(uri) = n.tag_name().namespace() {
        required.push((name.split_once(':').map_or("", |p| p.0), uri));
    }
    let mut attributes = n.attributes();
    let mut tail = &raw[1 + name.len()..];
    loop {
        tail = tail.trim_start_matches(SPACE);
        if tail.starts_with(['/', '>', '<']) || tail.is_empty() {
            break;
        }
        let Some((key, rest)) = tail.split_once('=') else {
            break;
        };
        let key = key.trim_end_matches(SPACE);
        let rest = rest.trim_start_matches(SPACE);
        let Some(quote @ ('\'' | '"')) = rest.chars().next() else {
            break;
        };
        let Some((_, remaining)) = rest[1..].split_once(quote) else {
            break;
        };
        tail = remaining;
        if key == "xmlns" || key.starts_with("xmlns:") {
            let prefix = key.strip_prefix("xmlns:");
            let uri = if prefix == Some("xml") {
                XML
            } else {
                n.lookup_namespace_uri(prefix).unwrap_or_default()
            };
            scope.push((prefix.unwrap_or_default(), uri));
            attribute(out, key, uri);
        } else if let Some(a) = attributes.next() {
            if let Some((prefix, _)) = key.split_once(':')
                && prefix != "xml"
                && let Some(uri) = a.namespace()
            {
                required.push((prefix, uri));
            }
            attribute(out, key, a.value());
        }
    }
    // A detached XElement must also bind prefixes inherited from outside it.
    for (prefix, uri) in required {
        let current = scope
            .iter()
            .rev()
            .find(|(p, _)| *p == prefix)
            .map_or("", |v| v.1);
        if current != uri {
            let key = if prefix.is_empty() {
                "xmlns".to_owned()
            } else {
                format!("xmlns:{prefix}")
            };
            attribute(out, &key, uri);
            scope.push((prefix, uri));
        }
    }
    name
}

fn compile_text(root: Node<'_, '_>) -> String {
    struct Frame<'a> {
        name: &'a str,
        scope: usize,
        preserve: bool,
        mixed: bool,
        indent_end: bool,
    }
    let mut out = String::new();
    let mut scope = Vec::new();
    let mut open = Vec::<Frame<'_>>::new();
    let inherited = root
        .ancestors()
        .skip(1)
        .find_map(|n| n.attribute((XML, "space")))
        .is_some_and(|s| s.trim_matches(SPACE) == "preserve");
    // Use an explicit stack so diagnostics do not recurse with XML depth.
    let mut work = vec![Some(root)];
    while let Some(event) = work.pop() {
        let Some(n) = event else {
            let frame = open.pop().expect("each close has an opening element");
            scope.truncate(frame.scope);
            if frame.indent_end && !frame.mixed {
                out.push('\n');
                out.push_str(&"  ".repeat(open.len()));
            }
            out.push_str(&format!("</{}>", frame.name));
            continue;
        };
        let raw = &n.document().input_text()[n.range()];
        let depth = open.len();
        let mut preserve = inherited;
        let mut mixed = false;
        if let Some(parent) = open.last_mut() {
            preserve = parent.preserve;
            if n.is_text() {
                let text = n.text().unwrap_or_default();
                if raw.starts_with("<![CDATA[") {
                    out.push_str(raw);
                } else if preserve || !text.trim_matches(SPACE).is_empty() {
                    out.push_str(&escaped(text));
                } else {
                    continue;
                }
                parent.mixed = true;
                continue;
            }
            mixed = parent.mixed;
            if !mixed {
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
                parent.indent_end = true;
            }
        }
        if !n.is_element() {
            out.push_str(raw);
            continue;
        }
        let saved = scope.len();
        let name = start(n, &mut out, &mut scope);
        if raw.ends_with("/>") {
            out.push_str(" />");
            scope.truncate(saved);
            continue;
        }
        out.push('>');
        if let Some(space) = n.attribute((XML, "space")) {
            preserve = space.trim_matches(SPACE) == "preserve";
        }
        open.push(Frame {
            name,
            scope: saved,
            preserve,
            mixed,
            indent_end: false,
        });
        work.push(None);
        work.extend(n.children().rev().map(Some));
    }
    out
}
