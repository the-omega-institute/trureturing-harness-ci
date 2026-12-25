//! Project the same syntactic observations as RepositoryIoAccessPolicyTests.
//! Only direct methods of direct nested classes are wrappers. Invocations in
//! their descendants, including local functions, participate in Assert.Single.
use crate::{
    Check, FailureKind, assertion,
    diagnostics::{collection, single, strings},
    policy::{self, PathDecision},
};
use std::{borrow::Cow, collections::HashSet};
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
    let raw = text(source, name);
    let raw = raw.strip_prefix('@').unwrap_or(raw);
    if !raw.contains('\\') {
        return Cow::Borrowed(raw);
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
    Cow::Owned(value)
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
        "binary_expression" => "BinaryExpressionSyntax",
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
    let parameter = members(method, "parameters", "parameter")
        .first()
        .map(|n| identifier(source, *n));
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

// ParseText starts with no command-line symbols. Evaluate the condition tree,
// including #define and #undef directives preceding the selected branch.
fn condition_value(
    source: &str,
    node: Node<'_>,
    symbols: &HashSet<&str>,
    depth: usize,
) -> Option<bool> {
    let eval = |child| condition_value(source, child, symbols, depth.checked_sub(1)?);
    match node.kind() {
        "identifier" => Some(symbols.contains(text(source, node))),
        "boolean_literal" => Some(text(source, node) == "true"),
        "unary_expression" => Some(!eval(node.child_by_field_name("argument")?)?),
        "parenthesized_expression" => eval(node.named_child(0)?),
        "binary_expression" => {
            let left = eval(node.child_by_field_name("left")?)?;
            let right = eval(node.child_by_field_name("right")?)?;
            match node.child_by_field_name("operator")?.kind() {
                "==" => Some(left == right),
                "!=" => Some(left != right),
                "&&" => Some(left && right),
                "||" => Some(left || right),
                _ => None,
            }
        }
        _ => None,
    }
}

// The grammar exposes the first arm as syntax but stores all alternatives
// together as raw text. Resolve the outermost directive, then parse again
// so that only enabled declarations and invocations can participate.
fn active_source(source: &str, root: Node<'_>) -> Result<Option<String>, (FailureKind, String)> {
    let conditions = descendants(root, "preproc_if");
    let Some(condition) = conditions.first() else {
        return Ok(None);
    };
    let mut changes = descendants(root, "preproc_define");
    changes.extend(descendants(root, "preproc_undef"));
    changes.sort_by_key(Node::start_byte);
    let mut symbols = HashSet::new();
    for change in changes
        .into_iter()
        .take_while(|n| n.start_byte() < condition.start_byte())
    {
        let arg = change
            .named_child(0)
            .ok_or_else(|| unsupported("missing preprocessor symbol"))?;
        let name = text(source, arg)
            .split("//")
            .next()
            .unwrap_or_default()
            .trim();
        if change.kind() == "preproc_define" {
            symbols.insert(name);
        } else {
            symbols.remove(name);
        }
    }
    let enabled = condition
        .child_by_field_name("condition")
        .and_then(|test| condition_value(source, test, &symbols, 128))
        .ok_or_else(|| unsupported("unsupported C# preprocessor condition"))?;
    let open = source[..condition.start_byte()]
        .rfind('#')
        .ok_or_else(|| unsupported("missing #if"))?;
    let mut last_nested = condition.end_byte();
    let mut started = conditions.iter().peekable();
    let mut nesting = 0usize;
    for end in descendants(root, "preproc_endif") {
        while started
            .next_if(|n| n.start_byte() < end.start_byte())
            .is_some()
        {
            nesting += 1;
        }
        nesting = nesting
            .checked_sub(1)
            .ok_or_else(|| unsupported("unmatched #endif"))?;
        if nesting != 0 {
            last_nested = end.end_byte();
            continue;
        }
        let close = source[..end.start_byte()]
            .rfind('#')
            .filter(|close| *close >= last_nested)
            .ok_or_else(|| unsupported("missing #endif"))?;
        let alt = descendants(root, "preproc_else")
            .into_iter()
            .find(|n| n.start_byte() >= last_nested && n.start_byte() < close);
        let mut active = source[..open].to_owned();
        if enabled {
            active.push_str(&source[condition.end_byte()..alt.map_or(close, |a| a.start_byte())]);
        } else if let Some(other) = alt {
            let alternative = text(source, other).trim_start_matches('#').trim_start();
            if let Some(tail) = alternative.strip_prefix("elif") {
                active.push_str("#if");
                active.push_str(tail);
                active.push_str(&source[close..end.end_byte()]);
            } else {
                let (directive, body) = alternative
                    .split_once('\n')
                    .ok_or_else(|| unsupported("missing #else body"))?;
                if directive.split("//").next().map(str::trim) != Some("else") {
                    return Err(unsupported("unsupported conditional alternative"));
                }
                active.push_str(body);
            }
        }
        active.push_str(&source[end.end_byte()..]);
        return Ok(Some(active));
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
    let mut tree = parse(source)?;
    let mut active = Cow::Borrowed(source);
    while let Some(next) = active_source(&active, tree.root_node())? {
        active = Cow::Owned(next);
        tree = parse(&active)?;
    }
    if tree.root_node().has_error() {
        // Roslyn can supply a missing final brace without changing the
        // wrapper declarations. Require a clean parse of that recovery.
        active.to_mut().push_str("\n}");
        tree = parse(&active)?;
    }
    let root = tree.root_node();
    if root.has_error() {
        return Err(unsupported("C# syntax requires additional parser recovery"));
    }
    let source = active.as_ref();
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
