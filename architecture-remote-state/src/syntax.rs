use regex::Regex;
use std::{borrow::Cow, collections::HashSet, sync::LazyLock};
use tree_sitter::{Node, Parser, Tree};
fn text<'a>(source: &'a str, node: Node<'_>) -> &'a str {
    &source[node.byte_range()]
}
static FORMAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Cf}").unwrap());

fn identifier_value(raw: &str) -> Cow<'_, str> {
    let raw = raw.strip_prefix('@').unwrap_or(raw);
    if !raw.contains('\\') {
        return FORMAT.replace_all(raw, "");
    }
    let mut value = String::new();
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            value.push(ch);
            continue;
        }
        let digits = match chars.next() {
            Some('u') => 4,
            Some('U') => 8,
            _ => return raw.into(),
        };
        let hex = chars.by_ref().take(digits).collect::<String>();
        let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) else {
            return raw.into();
        };
        value.push(c);
    }
    Cow::Owned(FORMAT.replace_all(&value, "").into_owned())
}

pub fn expression(arg: Node<'_>) -> Option<Node<'_>> {
    arg.children(&mut arg.walk())
        .filter(|n| !n.is_extra() && (n.is_named() || matches!(n.kind(), "this" | "base")))
        .last()
}

// Visit in syntax order, without recursing on source nesting.
pub fn walk<'t>(root: Node<'t>, mut visit: impl FnMut(Node<'t>)) {
    let mut cursor = root.walk();
    loop {
        visit(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

pub fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.children(&mut node.walk())
        .filter(|n| !n.is_extra() && (n.is_named() || matches!(n.kind(), "this" | "base")))
        .collect()
}

pub fn arguments(node: Node<'_>) -> Vec<Node<'_>> {
    let Some(args) = node.child_by_field_name("arguments") else {
        return vec![];
    };
    children(args)
        .into_iter()
        .filter(|n| n.kind() == "argument")
        .filter_map(expression)
        .collect()
}

pub fn initializer(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .skip_while(|n| n.kind() != "=")
        .skip(1)
        .find(|n| !n.is_extra())
}

pub fn name<'s>(source: &'s str, node: Node<'_>) -> Cow<'s, str> {
    let id = match node.kind() {
        "identifier" | "generic_name" => node,
        "member_access_expression"
        | "qualified_name"
        | "alias_qualified_name"
        | "variable_declarator" => match node.child_by_field_name("name") {
            Some(n) => n,
            None => return "".into(),
        },
        _ => return "".into(),
    };
    let id = if id.kind() == "generic_name" {
        id.named_child(0).unwrap_or(id)
    } else {
        id
    };
    identifier_value(text(source, id))
}

pub fn receiver(call: Node<'_>) -> Option<Node<'_>> {
    let access = call.child_by_field_name("function")?;
    if access.kind() != "member_access_expression" {
        return None;
    }
    access.child_by_field_name("expression")
}

pub fn literal(source: &str, node: Node<'_>) -> Option<String> {
    let s = text(source, node);
    if !s.ends_with('"') {
        return None;
    }
    match node.kind() {
        "string_literal" => unescape(s.strip_prefix('"')?.strip_suffix('"')?),
        "verbatim_string_literal" => Some(
            s.strip_prefix("@\"")?
                .strip_suffix('"')?
                .replace("\"\"", "\""),
        ),
        "raw_string_literal" => {
            let content = children(node)
                .into_iter()
                .find(|n| n.kind() == "raw_string_content")?;
            let raw = text(source, content);
            if let Some((_, body)) = raw.split_once('\n') {
                let (body, indent) = body.rsplit_once('\n').unwrap_or(("", body));
                Some(
                    body.split('\n')
                        .map(|line| line.strip_prefix(indent).unwrap_or(line))
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
            } else {
                Some(raw.to_owned())
            }
        }
        _ => None,
    }
}

fn unescape(value: &str) -> Option<String> {
    let mut chars = value.chars().peekable();
    let mut result = String::new();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        result.push(match chars.next()? {
            c @ ('\\' | '"' | '\'') => c,
            'a' => '\x07',
            'b' => '\x08',
            'e' => '\x1b',
            'f' => '\x0c',
            '0' => '\0',
            't' => '\t',
            'r' => '\r',
            'n' => '\n',
            'v' => '\x0b',
            esc @ ('x' | 'u' | 'U') => {
                let width = if esc == 'U' { 8 } else { 4 };
                let mut hex = String::new();
                while hex.len() < width && chars.peek().is_some_and(char::is_ascii_hexdigit) {
                    hex.push(chars.next()?);
                }
                if esc != 'x' && hex.len() != width {
                    return None;
                }
                char::from_u32(u32::from_str_radix(&hex, 16).ok()?)
                    .unwrap_or(char::REPLACEMENT_CHARACTER)
            }
            _ => return None,
        });
    }
    Some(result)
}

pub fn strings(source: &str, node: Node<'_>) -> Option<Vec<Option<String>>> {
    let elements = match node.kind() {
        "collection_expression" => children(node)
            .into_iter()
            .filter_map(expression)
            .filter(|n| n.kind() == "expression_element")
            .filter_map(expression)
            .collect(),
        "array_creation_expression" | "implicit_array_creation_expression" => children(
            children(node)
                .into_iter()
                .find(|n| n.kind() == "initializer_expression")?,
        ),
        _ => return None,
    };
    Some(elements.into_iter().map(|n| literal(source, n)).collect())
}

fn condition(
    source: &str,
    node: Node<'_>,
    defined: &HashSet<String>,
    depth: usize,
) -> Option<bool> {
    let eval = |n| condition(source, n, defined, depth.checked_sub(1)?);
    match node.kind() {
        "identifier" => Some(defined.contains(name(source, node).as_ref())),
        "boolean_literal" => Some(text(source, node) == "true"),
        "parenthesized_expression" => eval(node.named_child(0)?),
        "unary_expression" => Some(!eval(node.child_by_field_name("argument")?)?),
        "binary_expression" => {
            let left = eval(node.child_by_field_name("left")?)?;
            let right = eval(node.child_by_field_name("right")?)?;
            Some(match node.child_by_field_name("operator")?.kind() {
                "==" => left == right,
                "!=" => left != right,
                "&&" => left && right,
                "||" => left || right,
                _ => return None,
            })
        }
        _ => None,
    }
}

// The C# grammar parses the first branch and keeps alternative bodies as raw text.
// Blank one inactive span at a time, preserving every physical line and byte offset.
fn blank(s: &mut String, start: usize, end: usize) {
    let padding = s.as_bytes()[start..end]
        .iter()
        .map(|&b| if b == b'\n' { '\n' } else { ' ' })
        .collect::<String>();
    s.replace_range(start..end, &padding);
}

pub fn parse(source: &str) -> Result<Tree, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .map_err(|e| e.to_string())?;
    // The grammar does not admit embedded Unicode format characters in
    // identifiers. Preserve byte spans and read literal values from the original.
    let mut view = FORMAT
        .replace_all(source, |m: &regex::Captures<'_>| {
            let ch = &m[0];
            if ch == "\u{feff}" {
                " ".repeat(ch.len())
            } else {
                "_".repeat(ch.len())
            }
        })
        .into_owned();
    loop {
        let tree = parser
            .parse(&view, None)
            .ok_or("C# parsing did not complete")?;
        let mut events = Vec::new();
        walk(tree.root_node(), |n| {
            if n.kind().starts_with("preproc_") {
                events.push(n)
            }
        });
        let Some(index) = events.iter().position(|n| n.kind() == "preproc_if") else {
            if events.iter().any(|n| {
                matches!(
                    n.kind(),
                    "preproc_else" | "preproc_endif" | "preproc_invalid"
                )
            }) {
                return Err("Unexpected C# preprocessor directive".to_owned());
            }
            return Ok(tree);
        };
        let mut defined = HashSet::new();
        for n in &events[..index] {
            if matches!(n.kind(), "preproc_define" | "preproc_undef")
                && let Some(arg) = n.named_child(0)
            {
                let id = identifier_value(
                    text(source, arg)
                        .split_whitespace()
                        .next()
                        .unwrap_or_default(),
                );
                if n.kind() == "preproc_define" {
                    defined.insert(id.into_owned());
                } else {
                    defined.remove(id.as_ref());
                }
            }
        }
        let start = events[index];
        let test = start
            .child_by_field_name("condition")
            .ok_or("Missing #if condition")?;
        let enabled = condition(source, test, &defined, 128).ok_or("Invalid #if condition")?;
        let mut alternative = None;
        let mut depth = 0;
        let mut end = None;
        for n in &events[index + 1..] {
            match n.kind() {
                "preproc_if" => depth += 1,
                "preproc_else" if depth == 0 => alternative = Some(*n),
                "preproc_endif" if depth == 0 => {
                    end = Some(*n);
                    break;
                }
                "preproc_endif" => depth -= 1,
                _ => {}
            }
        }
        let end = end.ok_or("Missing #endif")?;
        let hash = |n: Node<'_>| view[..n.start_byte()].rfind('#').ok_or("Missing directive");
        let open = hash(start)?;
        let close = hash(end)?;
        let alt = alternative.map(|node| node.start_byte()).unwrap_or(close);
        if !(open < test.end_byte()
            && test.end_byte() <= alt
            && alt <= close
            && close < end.end_byte())
        {
            return Err("Invalid #if span".to_owned());
        }
        if enabled {
            blank(&mut view, alt, end.end_byte());
            blank(&mut view, open, test.end_byte());
        } else if view[alt..].starts_with("#elif") {
            blank(&mut view, open, alt);
            view.replace_range(alt..alt + 5, "  #if");
        } else {
            let after = view[alt..].find('\n').map_or(view.len(), |v| v + alt);
            blank(&mut view, close, end.end_byte());
            blank(&mut view, open, after.min(end.end_byte()));
        }
    }
}
