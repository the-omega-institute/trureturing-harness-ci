//! XML semantics specific to RegisteredProgramCompileInputsExcludeBlueprintDefinitions.
use super::{Check, fail, forbidden, policy, projects};
use roxmltree::{Document, Node};

const XML: &str = "http://www.w3.org/XML/1998/namespace";
const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

pub(super) fn check(doc: &Document<'_>) -> Check {
    let mut nodes = Vec::new();
    let mut first = None;
    for n in doc.descendants().filter(Node::is_element) {
        let (name, namespace) = projects::expanded_element(n);
        let unqualified = policy::unqualified(namespace.map(str::as_bytes));
        if policy::forbidden_compile(
            unqualified,
            name.as_bytes(),
            n.attributes()
                .find(|a| a.namespace().is_none() && a.name() == "Include")
                .map(|a| a.value().as_bytes()),
            b"Blueprint",
        ) {
            first.get_or_insert(nodes.len());
        }
        if unqualified && name == "Compile" {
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

#[derive(Clone, Copy)]
struct Binding<'a> {
    prefix: &'a str,
    uri: &'a str,
    explicit: bool,
}

// XElement resolves names by URI. Declarations inside the printed subtree
// take precedence in reverse declaration order. Outside it, the nearest
// ancestor's first matching declaration wins. Attributes need a prefix.
fn prefix<'a>(node: Node<'a, '_>, scope: &[Binding<'a>], uri: &str, element: bool) -> &'a str {
    match uri {
        "" => return "",
        XML => return "xml",
        _ => {}
    }
    let usable = |name: &str| element || !name.is_empty();
    for b in scope.iter().rev() {
        if b.explicit
            && b.uri == uri
            && usable(b.prefix)
            && node.lookup_namespace_uri((!b.prefix.is_empty()).then_some(b.prefix)) == Some(uri)
        {
            return b.prefix;
        }
    }
    node.namespaces()
        .find(|ns| ns.uri() == uri && (element || ns.name().is_some()))
        .and_then(|ns| ns.name())
        .unwrap_or_default()
}

fn qualified(prefix: &str, local: &str) -> String {
    if prefix.is_empty() {
        local.to_owned()
    } else {
        format!("{prefix}:{local}")
    }
}

fn start<'a>(n: Node<'a, '_>, out: &mut String, scope: &mut Vec<Binding<'a>>) -> String {
    let raw = &n.document().input_text()[n.range()];
    let keys: Vec<_> = projects::fields(raw).map(|(key, _)| key).collect();
    let mut declarations = Vec::new();
    for &key in &keys {
        if key == "xmlns" || key.starts_with("xmlns:") {
            let p = key.strip_prefix("xmlns:");
            let uri = if p == Some("xml") {
                XML
            } else {
                n.lookup_namespace_uri(p).unwrap_or_default()
            };
            declarations.push(Binding {
                prefix: p.unwrap_or_default(),
                uri,
                explicit: true,
            });
        }
    }
    scope.extend_from_slice(&declarations);
    let mut required = Vec::new();
    let mut resolve = |uri: &'a str, local: &str, element: bool| {
        // Unprefixed attributes never inherit the element's default namespace.
        if !element && uri.is_empty() {
            return local.to_owned();
        }
        let p = prefix(n, scope, uri, element);
        let bound = scope
            .iter()
            .rev()
            .find(|b| b.prefix == p)
            .map_or("", |b| b.uri);
        if p != "xml" && bound != uri && !required.iter().any(|b: &Binding<'_>| b.prefix == p) {
            required.push(Binding {
                prefix: p,
                uri,
                explicit: false,
            });
        }
        qualified(p, local)
    };
    let (local, namespace) = projects::expanded_element(n);
    let name = resolve(namespace.unwrap_or_default(), local, true);
    out.push('<');
    out.push_str(&name);
    let mut declarations = declarations.into_iter();
    let mut attributes = n.attributes();
    for key in keys {
        if key == "xmlns" || key.starts_with("xmlns:") {
            if let Some(b) = declarations.next() {
                attribute(out, key, b.uri);
            }
        } else if let Some(a) = attributes.next() {
            // Undo the shared reader's one escape on qualified xmlns names.
            let local = match (key.split_once(':'), a.name().strip_prefix('_')) {
                (Some((prefix, _)), Some(rest))
                    if policy::ordinary_xmlns(
                        prefix.as_bytes(),
                        rest.trim_start_matches('_').as_bytes(),
                    ) =>
                {
                    rest
                }
                _ => a.name(),
            };
            let key = resolve(a.namespace().unwrap_or_default(), local, false);
            attribute(out, &key, a.value());
        }
    }
    // XmlWriter flushes implicit bindings in reverse order of first use.
    for b in required.into_iter().rev() {
        let key = if b.prefix.is_empty() {
            "xmlns".to_owned()
        } else {
            format!("xmlns:{}", b.prefix)
        };
        attribute(out, &key, b.uri);
        scope.push(b);
    }
    name
}

// roxmltree merges adjacent text and CDATA, retaining only the first
// token's source range. Recover boundaries from the source and consume
// the corresponding scalars from the parser's normalized, decoded value.
// DTDs are disabled. Every accepted entity denotes one scalar.
fn write_text(n: Node<'_, '_>, preserve: bool, out: &mut String) -> bool {
    let before = out.len();
    let mut raw = &n.document().input_text()[n.range().start..];
    let mut decoded = n.text().unwrap_or_default().chars();
    loop {
        let cdata = raw.starts_with("<![CDATA[");
        let segment;
        if let Some(rest) = raw.strip_prefix("<![CDATA[") {
            let Some((body, tail)) = rest.split_once("]]>") else {
                break;
            };
            segment = body;
            raw = tail;
        } else {
            let Some(end) = raw.find('<') else { break };
            if end == 0 {
                break;
            }
            (segment, raw) = raw.split_at(end);
        }
        let mut source = segment.chars().peekable();
        let start = decoded.as_str();
        while let Some(c) = source.next() {
            if !cdata && c == '&' {
                source.find(|ch| *ch == ';');
            } else if c == '\r' && source.peek() == Some(&'\n') {
                source.next();
            }
            decoded.next();
        }
        let text = &start[..start.len() - decoded.as_str().len()];
        if cdata {
            out.push_str("<![CDATA[");
            out.push_str(text);
            out.push_str("]]>");
        } else if preserve || !text.trim_matches(SPACE).is_empty() {
            out.push_str(&escaped(text));
        }
    }
    out.len() != before
}

fn compile_text(root: Node<'_, '_>) -> String {
    struct Frame {
        name: String,
        scope: usize,
        preserve: bool,
        mixed: bool,
        indent_end: bool,
    }
    let mut out = String::new();
    let mut scope = Vec::new();
    let mut open = Vec::<Frame>::new();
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
                parent.mixed |= write_text(n, preserve, &mut out);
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
        // XDocument accepts xmlns-prefixed elements, but XElement.ToString
        // cannot serialize them. xUnit replaces the whole item on failure.
        if projects::expanded_element(n).1 == Some(roxmltree::NS_XMLNS_URI) {
            return r#"TargetInvocationException was thrown formatting an object of type "System.Xml.Linq.XElement""#.to_owned();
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
