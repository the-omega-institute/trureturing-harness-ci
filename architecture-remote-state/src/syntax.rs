use crate::policy::{self, Alternative, SymbolChange};
use regex::Regex;
use std::{borrow::Cow, collections::HashSet, sync::LazyLock};
use tree_sitter::{Node, Parser, Tree};
fn text<'a>(source: &'a str, node: Node<'_>) -> &'a str {
    &source[node.byte_range()]
}
static FORMAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Cf}").unwrap());
static NON_ASCII: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\x00-\x7f]").unwrap());

// The grammar's identifier categories differ from C#'s. Keep byte offsets
// and validate and look up directive names in the original source.
fn grammar_view(source: &str, directive: bool) -> Cow<'_, str> {
    let mut separator_end = None;
    let units = if directive { &NON_ASCII } else { &FORMAT };
    units.replace_all(source, |m: &regex::Captures<'_>| {
        let ch = m.get(0).expect("the full character match");
        if directive && !LETTER.is_match(ch.as_str()) && !PART.is_match(ch.as_str()) {
            return &source[ch.range()];
        }
        let feff = ch.as_str() == "\u{feff}";
        // The last hexadecimal digit of an escape also continues a name.
        // A run of literal separators must not start a new identifier.
        let after_part = feff
            && directive
            && source[..ch.start()]
                .chars()
                .next_back()
                .is_some_and(|c| identifier_unit(c, false));
        let separator = policy::format_separator(
            feff,
            directive,
            after_part,
            separator_end == Some(ch.start()),
        );
        separator_end = separator.then_some(ch.end());
        policy::format_mask(ch.len(), separator)
    })
}

// Unicode categories classify one decoded character. The C# grammar supplies
// the token boundaries and expression structure.
static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{Nl}]").unwrap());
static PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Nd}\p{Mn}\p{Mc}\p{Pc}\p{Cf}]").unwrap());

fn escaped_char(chars: &mut std::str::Chars<'_>) -> Option<char> {
    let width = match chars.next()? {
        'u' => 4,
        'U' => 8,
        _ => return None,
    };
    let mut value = 0;
    for _ in 0..width {
        value = (value << 4) | chars.next()?.to_digit(16)?;
    }
    char::from_u32(value)
}

// Report the offset of a malformed escape in the decoded prefix.
fn decode_identifier(raw: &str) -> Result<Cow<'_, str>, usize> {
    if !raw.contains('\\') {
        return Ok(raw.into());
    }
    let mut value = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        value.push(if ch == '\\' {
            escaped_char(&mut chars).ok_or(value.len())?
        } else {
            ch
        });
    }
    Ok(Cow::Owned(value))
}

fn remove_format(value: Cow<'_, str>) -> Cow<'_, str> {
    match value {
        Cow::Borrowed(raw) => FORMAT.replace_all(raw, ""),
        Cow::Owned(raw) if FORMAT.is_match(&raw) => {
            Cow::Owned(FORMAT.replace_all(&raw, "").into_owned())
        }
        owned => owned,
    }
}

fn identifier_value(raw: &str) -> Cow<'_, str> {
    let raw = raw.strip_prefix('@').unwrap_or(raw);
    decode_identifier(raw)
        .map(remove_format)
        .unwrap_or_else(|_| raw.into())
}

fn identifier_unit(ch: char, first: bool) -> bool {
    let mut bytes = [0; 4];
    let unit = ch.encode_utf8(&mut bytes);
    policy::identifier_unit(
        ch as u32,
        first,
        !ch.is_ascii() && LETTER.is_match(unit),
        !ch.is_ascii() && PART.is_match(unit),
    )
}

fn directive_identifier(raw: &str, symbol: bool) -> Result<Cow<'_, str>, &'static str> {
    let invalid = |offset| match (offset, symbol) {
        (0, true) => MISSING_SYMBOL,
        (0, false) => "CS1517: Invalid preprocessor expression",
        _ => TRAILING,
    };
    let decoded = decode_identifier(raw).map_err(invalid)?;
    for (offset, ch) in decoded.char_indices() {
        if !identifier_unit(ch, offset == 0) {
            return Err(invalid(offset));
        }
    }
    // A format character can continue a name but cannot start one.
    Ok(remove_format(decoded))
}

// A directive can occur on either side of an expression. The grammar
// emits an anonymous hash and a named preproc_* node, both non-extra.
fn value_child(node: &Node<'_>) -> bool {
    policy::value_child(
        node.is_named(),
        matches!(node.kind(), "this" | "base"),
        node.is_extra(),
        node.kind().starts_with("preproc_"),
    )
}

pub fn expression(arg: Node<'_>) -> Option<Node<'_>> {
    arg.children(&mut arg.walk()).filter(value_child).last()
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
        .filter(value_child)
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
        .find(value_child)
}

pub fn name<'s>(source: &'s str, node: Node<'_>) -> Cow<'s, str> {
    project_name(source, node, false)
}

pub fn invocation_name<'s>(source: &'s str, node: Node<'_>) -> Cow<'s, str> {
    project_name(source, node, true)
}

fn project_name<'s>(source: &'s str, node: Node<'_>, invocation: bool) -> Cow<'s, str> {
    let id = match node.kind() {
        kind if policy::direct_name(kind == "identifier", kind == "generic_name", invocation) => {
            node
        }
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

// The grammar locates the delimiters in the active view. Indentation and
// literal values depend on the original whitespace at those byte offsets.
pub fn raw_lines(
    source: &str,
    node: Node<'_>,
    mut emit: impl FnMut(&str),
) -> Result<(), (usize, &'static str)> {
    use policy::RawIndent;
    let mut cursor = node.walk();
    let mut quotes = node.children(&mut cursor).filter(|n| {
        matches!(
            n.kind(),
            "raw_string_start" | "raw_string_end" | "interpolation_quote"
        )
    });
    let (Some(start), Some(end)) = (quotes.next(), quotes.next()) else {
        return Ok(()); // An incomplete node has its own grammar diagnostic.
    };
    if start.byte_range().len() < 3 {
        return Ok(());
    }
    let raw = &source[start.end_byte()..end.start_byte()];
    let Some((opening, rest)) = raw.split_once('\n') else {
        emit(raw);
        return Ok(());
    };
    // A single-line interpolated string can span lines inside a hole.
    if node.kind() == "interpolated_string_expression"
        && !node
            .children(&mut node.walk())
            .any(|n| n.kind() == "string_content" && n.start_position().row != n.end_position().row)
    {
        return Ok(());
    }
    let opening_line = start.start_position().row + 1;
    let closing_line = end.start_position().row + 1;
    if !opening.chars().all(csharp_space) {
        return Err((opening_line, "CS8997: Unterminated raw string literal"));
    }
    let Some((body, indent)) = rest.rsplit_once('\n') else {
        return Err((
            closing_line,
            "CS9002: Multi-line raw string literals must contain at least one line of content",
        ));
    };
    if !indent.chars().all(csharp_space) {
        return Err((
            closing_line,
            "CS9000: Raw string literal delimiter must be on its own line",
        ));
    }

    let mut cursor = node.walk();
    let mut holes = node
        .children(&mut cursor)
        .filter(|n| n.kind() == "interpolation")
        .peekable();
    for (index, line) in body.split('\n').enumerate() {
        let row = opening_line + index;
        // Only lines beginning in literal text take the outer indentation.
        while holes
            .next_if(|hole| hole.end_position().row < row)
            .is_some()
        {}
        if holes
            .peek()
            .is_some_and(|hole| hole.start_position().row < row)
        {
            continue;
        }
        let text = line.trim_start_matches(csharp_space);
        let leading = &line.as_bytes()[..line.len() - text.len()];
        match policy::raw_indent(leading, indent.as_bytes(), text.is_empty()) {
            RawIndent::Strip => emit(&line[indent.len()..]),
            RawIndent::Blank => emit(""),
            RawIndent::Short => {
                return Err((
                    row + 1,
                    "CS8999: Line does not start with the same whitespace as the closing line of the raw string literal",
                ));
            }
            RawIndent::Different => {
                return Err((
                    row + 1,
                    "CS9003: Line contains different whitespace than the closing line of the raw string literal",
                ));
            }
        }
    }
    Ok(())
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
            let mut value = String::new();
            let mut first = true;
            let decoded = raw_lines(source, node, |line| {
                if !first {
                    value.push('\n');
                }
                first = false;
                value.push_str(line);
            });
            // On indentation errors the token is still a string literal.
            // Its recovery value includes everything after the opening quotes.
            if decoded.is_err() {
                return Some(s.trim_start_matches('"').to_owned());
            }
            Some(value)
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
) -> Result<bool, &'static str> {
    let eval = |child: Option<Node<'_>>| {
        condition(
            source,
            child.ok_or(UNEXPECTED)?,
            defined,
            depth.checked_sub(1).ok_or(UNEXPECTED)?,
        )
    };
    match node.kind() {
        "identifier" | "boolean_literal" => {
            let value = directive_identifier(text(source, node), false)?;
            Ok(policy::condition_value(
                value.as_bytes(),
                defined.contains(value.as_ref()),
            ))
        }
        "parenthesized_expression" if node.child(2).is_some_and(|n| n.kind() == ")") => {
            eval(node.named_child(0))
        }
        "unary_expression" => Ok(!eval(node.child_by_field_name("argument"))?),
        "binary_expression" => {
            // Both operands must be syntactically valid even for && and ||.
            let left = eval(node.child_by_field_name("left"))?;
            let right = eval(node.child_by_field_name("right"))?;
            let operator = node.child_by_field_name("operator").ok_or(UNEXPECTED)?;
            Ok(match operator.kind() {
                "==" => left == right,
                "!=" => left != right,
                "&&" => left && right,
                "||" => left || right,
                _ => return Err(UNEXPECTED),
            })
        }
        _ => Err(UNEXPECTED),
    }
}

const UNEXPECTED: &str = "CS1028: Unexpected preprocessor directive";
const INVALID_WORD: &str = "CS1024: Preprocessor directive expected";
const MISSING_SYMBOL: &str = "CS1001: Identifier expected";
const TRAILING: &str = "CS1025: Single-line comment or end-of-line expected";
pub const UNCLOSED: &str = "CS1038: #endregion directive expected";

pub fn region(depth: usize, floor: usize, opening: bool) -> Result<usize, &'static str> {
    policy::region_depth(depth, floor, opening).ok_or(UNEXPECTED)
}

fn parse_view(parser: &mut Parser, view: &str) -> Result<Tree, &'static str> {
    parser
        .parse(view, None)
        .ok_or("C# parsing did not complete")
}

// Parse conditions separately. The grammar normally consumes the alternatives
// as one raw node and can recover a partial expression without an error node.
fn argument<T>(
    parser: &mut Parser,
    arg: &str,
    symbol: bool,
    project: impl FnOnce(&str, Node<'_>) -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    // The raw suffix includes its own separator, if any. In particular
    // `#if(false)` has none, and `#define A` has one.
    let source = format!("#if{arg}\n");
    let view = grammar_view(&source, true);
    let tree = parse_view(parser, &view)?;
    let operand = view["#if".len()..].trim();
    let root = tree.root_node();
    let expr = root
        .named_child(0)
        .and_then(|n| n.child_by_field_name("condition"))
        .ok_or(if symbol { MISSING_SYMBOL } else { UNEXPECTED })?;
    if !policy::valid_argument(
        !root.has_error() && text(&view, expr) == operand && !arg.contains('@'),
        symbol,
        expr.kind() == "identifier",
    ) {
        return Err(if !symbol {
            UNEXPECTED
        } else if expr.kind() == "identifier" && operand.starts_with(text(&view, expr)) {
            TRAILING
        } else {
            MISSING_SYMBOL
        });
    }
    project(&source, expr)
}

#[derive(Default)]
struct Arm {
    parent: bool,
    taken: bool,
    had_else: bool,
    regions: usize,
}

#[derive(Default)]
struct Directives {
    stack: Vec<Arm>,
    defined: HashSet<String>,
}

fn evaluate_condition(
    parser: &mut Parser,
    arg: &str,
    defined: &HashSet<String>,
) -> Result<bool, &'static str> {
    argument(parser, arg, false, |source, expr| {
        condition(source, expr, defined, 128)
    })
}

// Only the original spelling can identify a directive. Splitting a prefix
// before a continuation would convert part of the word into an operand.
fn directive_parts(line: &str) -> Option<(&str, &str)> {
    let (word, rest) = line.split_at(policy::keyword_prefix(line.as_bytes()));
    let continuation = rest
        .chars()
        .next()
        .is_some_and(|c| identifier_unit(c, false));
    policy::keyword_boundary(rest.as_bytes(), continuation).then_some((word, rest))
}

impl Directives {
    // Retain live, non-conditional directives for the final syntax walk.
    fn apply(
        &mut self,
        parser: &mut Parser,
        word: &str,
        rest: &str,
        active: &mut bool,
    ) -> Result<bool, &'static str> {
        let arg = rest[..policy::before_comment(rest.as_bytes())].trim_end();
        match word {
            "if" => {
                let test = evaluate_condition(parser, arg, &self.defined)?;
                let parent = *active;
                *active = policy::select_arm(parent, false, test);
                self.stack.push(Arm {
                    parent,
                    taken: *active,
                    ..Arm::default()
                });
            }
            "elif" | "else" | "endif" => {
                let arm = self.stack.last_mut().ok_or(UNEXPECTED)?;
                let alt = policy::alternative(word.as_bytes());
                let closing = word == "endif";
                let conditional = matches!(alt, Alternative::ElseIf);
                if !policy::boundary(
                    arm.regions,
                    arm.had_else,
                    closing,
                    conditional,
                    arg.chars().all(csharp_space),
                ) {
                    return Err(if arm.regions != 0 {
                        UNCLOSED
                    } else {
                        UNEXPECTED
                    });
                }
                if closing {
                    *active = arm.parent;
                    self.stack.pop();
                } else {
                    let test = !conditional || evaluate_condition(parser, arg, &self.defined)?;
                    *active = policy::select_arm(arm.parent, arm.taken, test);
                    arm.taken |= *active;
                    arm.had_else = matches!(alt, Alternative::Else);
                }
            }
            "region" | "endregion" => {
                if let Some(arm) = self.stack.last_mut() {
                    arm.regions = region(arm.regions, 0, word == "region")?;
                }
                return Ok(*active);
            }
            "define" | "undef" => {
                return argument(parser, arg, true, |source, expr| {
                    let name = directive_identifier(text(source, expr), true)?;
                    match policy::symbol_change(*active, word == "define") {
                        SymbolChange::Ignore => return Ok(false),
                        SymbolChange::Define => {
                            self.defined.insert(name.into_owned());
                        }
                        SymbolChange::Undefine => {
                            self.defined.remove(name.as_ref());
                        }
                    }
                    Ok(true)
                });
            }
            _ if policy::passive_directive(word.as_bytes()) => return Ok(*active),
            _ => return Err(INVALID_WORD),
        }
        Ok(false)
    }
}

// A real directive starts a new lexical context on the next line. Between
// directives only block comments, raw, verbatim or interpolated strings
// can own a later line's hash. Check possible openers before asking the
// C# lexer. Their presence alone never decides whether to ignore a line.
fn may_span_lines(prefix: &str) -> bool {
    ["/*", "@\"", "$\"", "\"\"\""]
        .iter()
        .any(|s| prefix.contains(s))
}

fn in_text(tree: &Tree, hash: usize) -> bool {
    let mut owner = tree
        .root_node()
        .named_descendant_for_byte_range(hash, hash + 1);
    while let Some(node) = owner {
        if matches!(
            node.kind(),
            "comment"
                | "verbatim_string_literal"
                | "raw_string_literal"
                | "interpolated_string_expression"
        ) {
            return true;
        }
        owner = node.parent();
    }
    false
}

fn csharp_space(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{feff}' | '\x1a')
}

fn active_view(
    parser: &mut Parser,
    source: &str,
    view: &mut String,
) -> Result<(), (usize, &'static str)> {
    let mut directives = Directives::default();
    let mut active = true;
    let mut start = 0;
    let mut context = 0;
    let mut lexical = None;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        let end = start + line.len();
        let trimmed = line.trim_start_matches(csharp_space);
        let mut keep = active;
        if let Some(tail) = trimmed.strip_prefix('#') {
            let hash = end - trimmed.len();
            if active && lexical.is_none() && may_span_lines(&source[context..start]) {
                lexical = Some(parse_view(parser, view).map_err(|msg| (index + 1, msg))?);
            }
            let shielded = lexical.as_ref().is_some_and(|tree| in_text(tree, hash));
            if policy::directive_visible(active, shielded)
                && !policy::excluded_file_directive(tail.as_bytes(), active)
            {
                let (word, rest) = directive_parts(tail.trim_start_matches(csharp_space))
                    .ok_or((index + 1, INVALID_WORD))?;
                keep = directives
                    .apply(parser, word, rest, &mut active)
                    .map_err(|msg| (index + 1, msg))?;
                // The grammar can absorb the first character of a label or
                // message into the keyword. Keep the validated boundary as
                // same-width punctuation in the tree's view of that text.
                if keep
                    && matches!(
                        word,
                        "region" | "endregion" | "warning" | "pragma" | "error"
                    )
                    && let Some(c) = rest.chars().next()
                    && !c.is_ascii()
                    && !csharp_space(c)
                {
                    let offset = end - rest.len();
                    view.replace_range(offset..offset + c.len_utf8(), &"...."[..c.len_utf8()]);
                }
                context = end;
            }
        }
        if !keep {
            // The final tree indexes the original input. Keep all byte and line offsets.
            let body = line.trim_end_matches('\n').len();
            view.replace_range(start..start + body, &" ".repeat(body));
            lexical = None;
        }
        start = end;
    }
    if !directives.stack.is_empty() {
        return Err((
            source.lines().count().max(1),
            "CS1027: #endif directive expected",
        ));
    }
    Ok(())
}

pub fn parse(source: &str) -> Result<Tree, (usize, String)> {
    // Directive discovery, operand parsing and the final grammar share
    // the same whitespace view. Callers still read literals from the source.
    let mut projected;
    let source = if source.as_bytes().contains(&0x1a) {
        projected = source.as_bytes().to_vec();
        policy::project_sub(&mut projected);
        std::str::from_utf8(&projected).map_err(|err| (1, err.to_string()))?
    } else {
        source
    };
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .map_err(|e| (1, e.to_string()))?;
    let mut view = grammar_view(source, false).into_owned();
    if source.contains('#') {
        active_view(&mut parser, source, &mut view)
            .map_err(|(line, msg)| (line, msg.to_owned()))?;
    }
    parse_view(&mut parser, &view).map_err(|msg| (1, msg.to_owned()))
}

// The grammar gives a directive a separate anonymous '#' child.
pub fn first_token(root: Node<'_>) -> usize {
    root.named_children(&mut root.walk())
        .find(|n| n.kind() != "comment" && !n.kind().starts_with("preproc_"))
        .map_or(root.end_byte(), |n| n.start_byte())
}
