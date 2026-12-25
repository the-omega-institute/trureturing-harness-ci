//! Project the same syntactic observations as RepositoryIoAccessPolicyTests.
//! Only direct methods of direct nested classes are wrappers. Invocations in
//! their descendants, including local functions, participate in Assert.Single.
use crate::{
    Check, FailureKind, assertion,
    diagnostics::{collection, single, strings},
    policy::{self, PathDecision},
};
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};
use tree_sitter::{Node, Parser};

fn unsupported(reason: &str) -> (FailureKind, String) {
    (FailureKind::UnsupportedSyntax, reason.to_owned())
}

fn descendants<'a>(root: Node<'a>, kind: &str) -> Vec<Node<'a>> {
    let mut nodes = Vec::new();
    let mut cursor = root.walk();
    if !cursor.goto_first_child() {
        return nodes;
    }
    loop {
        let node = cursor.node();
        if node.kind() == kind {
            nodes.push(node);
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() || cursor.node() == root {
                return nodes;
            }
        }
    }
}

fn members<'a>(node: Node<'a>, field: &str, kind: &str) -> Vec<Node<'a>> {
    let Some(body) = node.child_by_field_name(field) else {
        return Vec::new();
    };
    body.named_children(&mut body.walk())
        .filter(|child| child.kind() == kind)
        .collect()
}

fn text<'a>(source: &'a str, node: Node<'_>) -> &'a str {
    &source[node.byte_range()]
}

// Roslyn uses Identifier.ValueText for declarations and operation names,
// but compares the receiver, callee and forwarded argument as source text.
fn identifier<'a>(source: &'a str, node: Node<'_>) -> Cow<'a, str> {
    let Some(name) = node.child_by_field_name("name") else {
        return "".into();
    };
    let name = if name.kind() == "generic_name" {
        name.named_child(0).unwrap_or(name)
    } else {
        name
    };
    identifier_value(text(source, name))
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

fn expression(arg: Node<'_>) -> Option<Node<'_>> {
    arg.children(&mut arg.walk())
        .filter(|n| !n.is_extra() && (n.is_named() || matches!(n.kind(), "this" | "base")))
        .last()
}

fn syntax_name(node: Node<'_>) -> Option<&'static str> {
    Some(match node.kind() {
        "identifier" => "IdentifierNameSyntax",
        "this" => "ThisExpressionSyntax",
        "base" => "BaseExpressionSyntax",
        "array_creation_expression" => "ArrayCreationExpressionSyntax",
        "implicit_array_creation_expression" => "ImplicitArrayCreationExpressionSyntax",
        "implicit_object_creation_expression" => "ImplicitObjectCreationExpressionSyntax",
        "switch_expression" => "SwitchExpressionSyntax",
        "await_expression" => "AwaitExpressionSyntax",
        "default_expression" if node.child_by_field_name("type").is_none() => {
            "LiteralExpressionSyntax"
        }
        "default_expression" => "DefaultExpressionSyntax",
        "throw_expression" => "ThrowExpressionSyntax",
        "typeof_expression" => "TypeOfExpressionSyntax",
        "is_pattern_expression" => "IsPatternExpressionSyntax",
        "member_access_expression" => "MemberAccessExpressionSyntax",
        "parenthesized_expression" => "ParenthesizedExpressionSyntax",
        "binary_expression" | "as_expression" => "BinaryExpressionSyntax",
        "element_access_expression" => "ElementAccessExpressionSyntax",
        "conditional_expression" => "ConditionalExpressionSyntax",
        "conditional_access_expression" => "ConditionalAccessExpressionSyntax",
        "cast_expression" => "CastExpressionSyntax",
        "object_creation_expression" => "ObjectCreationExpressionSyntax",
        "interpolated_string_expression" => "InterpolatedStringExpressionSyntax",
        "postfix_unary_expression" => "PostfixUnaryExpressionSyntax",
        "prefix_unary_expression" => "PrefixUnaryExpressionSyntax",
        name if name.ends_with("_literal") => "LiteralExpressionSyntax",
        _ => return None,
    })
}

fn wrapper(source: &str, method: Node<'_>) -> Check {
    let calls = descendants(method, "invocation_expression");
    let matched = calls
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            let member = node.child_by_field_name("function")?;
            if member.kind() != "member_access_expression" {
                return None;
            }
            let receiver = text(source, member.child_by_field_name("expression")?);
            policy::either(
                receiver.as_bytes(),
                b"System.IO.File",
                b"System.IO.Directory",
            )
            .then_some(index)
        })
        .collect::<Vec<_>>();
    let all = calls.iter().map(|n| text(source, *n)).collect::<Vec<_>>();
    let operation = calls[single(&all, &matched, str::to_owned)?];
    let member = operation
        .child_by_field_name("function")
        .ok_or_else(|| unsupported("missing operation"))?;
    let name = identifier(source, member);
    let exempt = policy::either(
        name.as_bytes(),
        b"CreateTempSubdirectory",
        b"GetCurrentDirectory",
    );
    let first = members(operation, "arguments", "argument")
        .first()
        .copied()
        .and_then(expression);
    let invocation = first.filter(|n| n.kind() == "invocation_expression");
    let callee = invocation
        .and_then(|n| n.child_by_field_name("function"))
        .map(|n| text(source, n))
        .unwrap_or_default();
    let parameter = method.child_by_field_name("parameters").and_then(|list| {
        // The grammar stores a final params array directly on the list.
        list.named_children(&mut list.walk())
            .find(|child| child.kind() == "parameter")
            .or_else(|| list.child_by_field_name("name").map(|_| list))
            .map(|declaration| identifier(source, declaration))
    });
    let args = invocation
        .map(|n| members(n, "arguments", "argument"))
        .unwrap_or_default();
    let path = args
        .first()
        .copied()
        .and_then(expression)
        .map(|n| text(source, n))
        .unwrap_or_default();
    let expected = parameter.as_deref().unwrap_or_default();
    let result = policy::check_path(
        exempt,
        first.is_some(),
        invocation.is_some(),
        policy::same_bytes(callee.as_bytes(), b"EnsureTemporaryPath"),
        parameter.is_some(),
        args.len(),
        policy::same_bytes(expected.as_bytes(), path.as_bytes()),
    );
    let message = match result {
        PathDecision::Accepted => return Ok(()),
        PathDecision::NoArgument | PathDecision::NoParameter => {
            const MISSING: &str = "System.ArgumentOutOfRangeException : Specified argument was out of the range of valid values. (Parameter 'index')";
            return Err((FailureKind::ArgumentOutOfRange, MISSING.to_owned()));
        }
        PathDecision::NotInvocation => {
            let actual = first
                .and_then(syntax_name)
                .ok_or_else(|| unsupported("unmapped C# argument type"))?;
            format!(
                "Assert.IsType() Failure: Value is not the exact type\nExpected: typeof(Microsoft.CodeAnalysis.CSharp.Syntax.InvocationExpressionSyntax)\nActual:   typeof(Microsoft.CodeAnalysis.CSharp.Syntax.{actual})"
            )
        }
        PathDecision::WrongGuard => strings("EnsureTemporaryPath", callee),
        PathDecision::WrongArity if args.is_empty() => {
            "Assert.Single() Failure: The collection was empty".to_string()
        }
        PathDecision::WrongArity => {
            let items = args.iter().map(|n| text(source, *n)).collect::<Vec<_>>();
            format!(
                "Assert.Single() Failure: The collection contained {} items\nCollection: {}",
                items.len(),
                collection(&items, str::to_owned)
            )
        }
        PathDecision::WrongPath => strings(expected, path),
    };
    Err(assertion(message))
}

// ParseText starts with no command-line symbols. Keep the parser projection
// separate from the semantics of symbol updates and conditional expressions.
fn condition_ast(
    source: &str,
    original: &str,
    node: Node<'_>,
    depth: usize,
) -> Option<policy::Condition> {
    use policy::Condition::*;
    let child = |node| condition_ast(source, original, node, depth.checked_sub(1)?).map(Box::new);
    match node.kind() {
        "boolean_literal" => Some(Literal(text(source, node) == "true")),
        "identifier" => Some(policy::symbol(
            identifier_value(original.get(node.byte_range())?)
                .as_bytes()
                .to_vec(),
            b"true",
            b"false",
        )),
        "unary_expression" => Some(Not(child(node.child_by_field_name("argument")?)?)),
        "parenthesized_expression" => Some(*child(node.named_child(0)?)?),
        "binary_expression" => {
            let left = child(node.child_by_field_name("left")?)?;
            let right = child(node.child_by_field_name("right")?)?;
            Some(match node.child_by_field_name("operator")?.kind() {
                "==" => Equal(left, right),
                "!=" => Different(left, right),
                "&&" => And(left, right),
                "||" => Or(left, right),
                _ => return None,
            })
        }
        _ => None,
    }
}

// The grammar exposes the first arm as syntax but stores all alternatives
// together as raw text. Apply the selected branch and reparse its actual text.
fn active_source(
    source: &str,
    original: &str,
    live_else: &mut Vec<usize>,
    root: Node<'_>,
) -> Result<Option<String>, (FailureKind, String)> {
    let mut events = descendants(root, "preproc_if");
    let Some(&condition) = events.first() else {
        return Ok(None);
    };
    let mut changes = descendants(root, "preproc_define");
    changes.extend(descendants(root, "preproc_undef"));
    changes.sort_by_key(Node::start_byte);
    for &condition in &events {
        let mut history = Vec::new();
        for change in changes
            .iter()
            .take_while(|n| n.start_byte() < condition.start_byte())
        {
            let arg = change
                .named_child(0)
                .ok_or_else(|| unsupported("missing preprocessor symbol"))?;
            let name = original
                .get(arg.byte_range())
                .ok_or_else(|| unsupported("invalid symbol span"))?
                .split("//")
                .next()
                .unwrap_or_default()
                .trim_matches(|c: char| policy::directive_space(c as u32));
            history.push((identifier_value(name), change.kind() == "preproc_define"));
        }
        let history = history
            .iter()
            .map(|(s, defined)| (s.as_bytes(), *defined))
            .collect::<Vec<_>>();
        let test = condition
            .child_by_field_name("condition")
            .ok_or_else(|| unsupported("missing C# preprocessor condition"))?;
        let before = &source[condition.start_byte()..test.start_byte()];
        let after = source[test.end_byte()..]
            .split(['\r', '\n'])
            .next()
            .unwrap_or_default();
        if test.has_error() || !policy::condition_envelope(before.as_bytes(), after.as_bytes()).0 {
            return Err(unsupported("incomplete C# preprocessor condition"));
        }
        let ast = condition_ast(source, original, test, 128)
            .ok_or_else(|| unsupported("unsupported C# preprocessor condition"))?;
        let open = source[..condition.start_byte()]
            .rfind('#')
            .ok_or_else(|| unsupported("missing #if"))?;
        let enabled = policy::evaluate(&ast, &history);
        if !enabled {
            return disabled(source, open, condition.end_byte(), live_else).map(Some);
        }
    }
    let open = source[..condition.start_byte()]
        .rfind('#')
        .ok_or_else(|| unsupported("missing #if"))?;
    events.extend(descendants(root, "preproc_endif"));
    events.extend(
        descendants(root, "preproc_invalid")
            .into_iter()
            .filter(|n| {
                identifier_value(original.get(n.byte_range()).unwrap_or_default().trim()) == "endif"
            }),
    );
    events.sort_by_key(Node::start_byte);
    let opens = events
        .iter()
        .map(|n| n.kind() == "preproc_if")
        .collect::<Vec<_>>();
    let end_index = policy::matching_end(&opens).ok_or_else(|| unsupported("unmatched #if"))?;
    let end = events[end_index];
    let last_nested = events[..end_index]
        .last()
        .ok_or_else(|| unsupported("unmatched #endif"))?
        .end_byte();
    let close = source[..end.start_byte()]
        .rfind('#')
        .filter(|close| *close >= last_nested)
        .ok_or_else(|| unsupported("missing #endif"))?;
    let alt = descendants(root, "preproc_else")
        .into_iter()
        .find(|n| n.start_byte() >= last_nested && n.start_byte() < close);
    let mut active = source.to_owned();
    // A second alternative in an already selected #else is a malformed
    // directive. Roslyn keeps parsing the following live declarations.
    if let Some(extra) = alt.filter(|_| live_else.contains(&open)) {
        let start = extra.start_byte();
        let stop = start
            + text(source, extra)
                .split('\n')
                .next()
                .unwrap_or_default()
                .len();
        if stop == start {
            return Err(unsupported("empty conditional alternative"));
        }
        mask(&mut active, start..stop);
        return Ok(Some(active));
    }
    let (begin, body, boundary, after) = policy::selected_span(
        open,
        condition.end_byte(),
        alt.map(|a| a.start_byte()),
        close,
        end.end_byte(),
        source.len(),
    )
    .ok_or_else(|| unsupported("invalid conditional span"))?;
    mask(&mut active, begin..body);
    mask(&mut active, boundary..after);
    Ok(Some(active))
}

// Keep all byte offsets stable. An expression can span a directive and
// Roslyn's ToString includes the intervening original text, even disabled text.
fn mask(source: &mut String, range: std::ops::Range<usize>) {
    let mut blank = source.as_bytes()[range.clone()].to_vec();
    policy::blank(&mut blank);
    source.replace_range(range, std::str::from_utf8(&blank).expect("ASCII padding"));
}

// Project one C# identifier as one grammar token. The parser's identifier
// tables differ from Roslyn's, especially for Cf continuations. Substitute
// identifier bytes only in the parse view. All values and display text come
// from the original spans, so distinct identifiers can never alias here.
fn parser_view(source: &str) -> String {
    static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?:[_\p{L}\p{Nl}]|\\(?:u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8}))",
            r"(?:[\p{L}\p{Nl}\p{Nd}\p{Pc}\p{Mn}\p{Mc}\p{Cf}]|\\(?:u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8}))*"
        )).unwrap()
    });
    let mut view = String::with_capacity(source.len());
    for line in source.split_inclusive('\n') {
        let units = line.chars().map(u32::from).collect::<Vec<_>>();
        let directive = policy::directive_line(&units);
        let words = if !line.is_ascii() || line.contains('\\') {
            IDENTIFIER
                .find_iter(line)
                .map(|m| (m.start(), m.end()))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        for (offset, ch) in line.char_indices() {
            let format = !ch.is_ascii() && FORMAT.is_match(&line[offset..offset + ch.len_utf8()]);
            if format || (directive && (!ch.is_ascii() || ch == '\\')) {
                let role = policy::token_role(&words, offset, directive);
                if policy::identifier_projection(role, format) {
                    view.extend(std::iter::repeat_n('_', ch.len_utf8()));
                    continue;
                }
            }
            if (directive && policy::directive_padding(ch as u32)) || ch == '\u{feff}' {
                view.extend(std::iter::repeat_n(' ', ch.len_utf8()));
            } else {
                view.push(ch);
            }
        }
    }
    view
}

// Disabled text does not have C# lexical structure. Even an open comment
// or string before #else is inert. Enabled text still uses the parsed syntax.
fn disabled(
    source: &str,
    open: usize,
    body: usize,
    live_else: &mut Vec<usize>,
) -> Result<String, (FailureKind, String)> {
    use policy::Step;
    let mut depth = 0;
    let mut active = source.to_owned();
    let mut start = body;
    for line in source[body..].split_inclusive('\n') {
        let stop = start + line.len();
        let (at, word, _, event) = policy::directive_event(line.as_bytes());
        match policy::disabled_step(
            depth,
            event,
            open,
            start + at,
            start + word,
            stop,
            source.len(),
        ) {
            Step::Continue(next) => depth = next,
            Step::ElseIf(at, word) => {
                mask(&mut active, open..at);
                active.replace_range(word..word + 4, "if  ");
                return Ok(active);
            }
            Step::Alternative(after) => {
                mask(&mut active, open..after);
                // Reparse the live arm before locating its terminator. A raw
                // string in this arm may contain a line that spells #endif.
                active.replace_range(open..open + 8, "#if true");
                live_else.push(open);
                return Ok(active);
            }
            Step::Close(after) => {
                mask(&mut active, open..after);
                return Ok(active);
            }
            Step::Invalid => return Err(unsupported("invalid disabled span")),
        }
        start = stop;
    }
    Err(unsupported("unmatched #if"))
}

pub fn wrappers(source: &str) -> Check {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .map_err(|e| unsupported(&e.to_string()))?;
    let mut parse = |text: &str| {
        parser
            .parse(text, None)
            .ok_or_else(|| unsupported("C# parsing did not complete"))
    };
    let lines = String::from_utf8(policy::line_view(source.as_bytes()))
        .map_err(|_| unsupported("invalid C# line view"))?;
    let mut active = parser_view(&lines);
    let mut tree = parse(&active)?;
    let mut live_else = Vec::new();
    while let Some(next) = active_source(&active, &lines, &mut live_else, tree.root_node())? {
        active = next;
        tree = parse(&active)?;
    }
    if tree.root_node().has_error() {
        // Roslyn can supply a missing final brace without changing the
        // wrapper declarations. Require a clean parse of that recovery.
        active.push_str("\n}");
        tree = parse(&active)?;
    }
    let root = tree.root_node();
    if root.has_error() {
        return Err(unsupported("C# syntax requires additional parser recovery"));
    }
    let recovered;
    let source = if active.len() > source.len() {
        recovered = format!("{source}\n}}");
        recovered.as_str()
    } else {
        source
    };
    let classes = descendants(root, "class_declaration")
        .into_iter()
        .filter(|n| identifier(source, *n) == "TemporaryFileSystem")
        .collect::<Vec<_>>();
    if !policy::single(classes.len()) {
        let reason = if classes.is_empty() {
            "no matching element"
        } else {
            "more than one matching element"
        };
        return Err((
            FailureKind::InvalidOperation,
            format!("System.InvalidOperationException : Sequence contains {reason}"),
        ));
    }
    let mut methods = members(classes[0], "body", "class_declaration")
        .into_iter()
        .flat_map(|n| members(n, "body", "method_declaration"))
        .peekable();
    if methods.peek().is_none() {
        return Err(assertion("Assert.NotEmpty() Failure: Collection was empty"));
    }
    for method in methods {
        wrapper(source, method)?;
    }
    Ok(())
}
