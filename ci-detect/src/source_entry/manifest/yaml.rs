//! Event order for the domain vocabulary. Keep scalar spellings (including
//! null and numbers), key order, and document boundaries until validation.
//! Containers refer to arena slots so malformed nesting needs no recursion.
use super::Result;
use std::collections::HashSet;
use std::iter::Peekable;
use std::str::SplitInclusive;

const ROOT: &str = "domain vocabulary must contain exactly one mapping document.";
const DOCUMENT_START: &str = "Did not find expected <document start>.";
const BLOCK: &str = "While parsing a block mapping, did not find expected key.";
const NODE: &str = "While parsing a node, did not find expected node content.";
const TAB: &str = "While scanning a mapping, found invalid tab as indentation.";
const QUOTE: &str = "While scanning a quoted scalar, found unexpected end of stream.";
const BAD_MAP: &str = "While scanning a plain scalar value, found invalid mapping.";
const MULTI_MAP: &str = "While scanning a multiline plain scalar, found invalid mapping.";

pub(super) enum Node {
    Scalar(String),
    Map(Vec<(usize, usize)>),
    Sequence(Vec<usize>),
}

#[derive(Default)]
pub(super) struct Document {
    pub nodes: Vec<Node>,
    pub root: usize,
}

impl Document {
    fn slot(&mut self) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node::Scalar(String::new()));
        id
    }
    fn pair(&mut self, map: usize, key: usize, value: usize) -> Result<()> {
        let Node::Map(items) = &mut self.nodes[map] else {
            return Err(BLOCK.into());
        };
        items.push((key, value));
        Ok(())
    }

    // A duplicate is reported after loading its value. Scan all syntax
    // (including forbidden node properties) before doing this second pass.
    fn duplicates(&self, root: usize) -> Result<()> {
        let mut seen = HashSet::new();
        let mut stack = vec![(root, None)];
        while let Some((id, check)) = stack.pop() {
            if let Some(parent) = check {
                if let Node::Scalar(key) = &self.nodes[id]
                    && !seen.insert((parent, key))
                {
                    return Err(format!("Duplicate key {key}"));
                }
                continue;
            }
            match &self.nodes[id] {
                Node::Scalar(_) => (),
                Node::Sequence(items) => stack.extend(items.iter().rev().map(|&i| (i, None))),
                Node::Map(items) => {
                    for &(k, v) in items.iter().rev() {
                        stack.extend([(k, Some(id)), (v, None), (k, None)]);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn parse(text: &str) -> Result<Self> {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut reader = Reader {
            lines: normalized
                .trim_end_matches('\0')
                .split_inclusive('\n')
                .peekable(),
            doc: Self::default(),
        };
        let roots = reader.documents()?;
        for &root in &roots {
            reader.doc.duplicates(root)?;
        }
        let [root] = roots[..] else {
            return Err(ROOT.into());
        };
        if !matches!(reader.doc.nodes[root], Node::Map(_)) {
            return Err(ROOT.into());
        }
        reader.doc.root = root;
        Ok(reader.doc)
    }
}

struct Reader<'a> {
    lines: Peekable<SplitInclusive<'a, char>>,
    doc: Document,
}

fn white(s: &str) -> &str {
    s.trim_start_matches([' ', '\t'])
}
fn empty(s: &str) -> bool {
    s.is_empty() || s.starts_with('#')
}
fn marker(s: &str, token: &str) -> bool {
    s.strip_prefix(token)
        .is_some_and(|t| t.is_empty() || t.starts_with([' ', '\t', '\n']))
}

fn properties(mut s: &str) -> Result<&str> {
    let mut tag = false;
    while let Some(first) = s.as_bytes().first() {
        match first {
            b'*' => return Err("YAML alias is forbidden in domains.yaml.".into()),
            b'&' => return Err("YAML anchor is forbidden in domains.yaml.".into()),
            b'!' => {
                let end = s
                    .find([' ', '\t', ',', '[', ']', '{', '}'])
                    .unwrap_or(s.len());
                if end > 1 {
                    if !s.starts_with("!!") && s[1..end].contains('!') {
                        return Err("While parsing a node, found undefined tag handle.".into());
                    }
                    tag = true;
                }
                s = white(&s[end..]);
            }
            _ => break,
        }
    }
    if tag {
        return Err("YAML custom tag is forbidden in domains.yaml.".into());
    }
    if s.starts_with(['@', '`', '%']) {
        return Err(
            "While scanning for the next token, found character that cannot start any token."
                .into(),
        );
    }
    Ok(s)
}

fn colon(s: &str) -> Option<usize> {
    let mut nesting = 0usize;
    let mut quote = None;
    let mut escape = false;
    for (i, ch) in s.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' && q == '"' {
                escape = true
            } else if ch == q {
                quote = None
            }
            continue;
        }
        match ch {
            '"' | '\'' if i == 0 || nesting != 0 => quote = Some(ch),
            '[' | '{' if i == 0 || nesting != 0 => nesting += 1,
            ']' | '}' => nesting = nesting.saturating_sub(1),
            '#' if i == 0 || s[..i].ends_with([' ', '\t']) => break,
            ':' if nesting == 0 && marker(&s[i..], ":") => return Some(i),
            _ => (),
        }
    }
    None
}

impl<'a> Reader<'a> {
    fn documents(&mut self) -> Result<Vec<usize>> {
        let mut roots = vec![];
        let mut stack: Vec<(usize, usize)> = vec![];
        let mut pending = None;
        let mut explicit = None;
        let mut start = true;
        let mut directive = false;
        let mut version_seen = false;
        while let Some(line) = self.lines.next() {
            // At token boundaries the issued scanner consumes NUL and counts
            // its column. An embedded NUL in a plain key is still an error.
            let line = line
                .strip_suffix('\n')
                .unwrap_or(line)
                .trim_end_matches('\0');
            let mut s = line.trim_start_matches([' ', '\0']);
            if line[..line.len() - s.len()].contains('\0') {
                s = s.trim_start_matches([' ', '\0', '\t']);
            }
            let mut indent = line.len() - s.len();
            if empty(white(s)) {
                continue;
            }
            if s.starts_with('\t') {
                return Err(TAB.into());
            }
            if s.contains('\0') {
                return Err(BLOCK.into());
            }
            if indent == 0 && s.starts_with('%') {
                if let Some(version) = s
                    .strip_prefix("%YAML")
                    .and_then(|tail| tail.strip_prefix([' ', '\t']))
                {
                    if version_seen {
                        return Err(
                            "While scanning a version directive, did not find preceding <document end>."
                                .into(),
                        );
                    }
                    if !matches!(version.split_whitespace().next(), Some("1.1" | "1.2")) {
                        return Err("Found incompatible YAML document.".into());
                    }
                    version_seen = true;
                }
                directive = true;
                continue;
            }
            if indent == 0 && marker(s, "---") {
                directive = false;
                stack.clear();
                explicit = None;
                let root = self.doc.slot();
                roots.push(root);
                pending = Some(root);
                start = false;
                s = white(&s[3..]);
                if empty(s) {
                    continue;
                }
            } else if directive {
                return Err(DOCUMENT_START.into());
            } else if indent == 0 && marker(s, "...") {
                if !empty(white(&s[3..])) {
                    return Err(DOCUMENT_START.into());
                }
                version_seen = false;
                start = true;
                stack.clear();
                explicit = None;
                pending = None;
                continue;
            } else if start {
                let root = self.doc.slot();
                roots.push(root);
                pending = Some(root);
                start = false;
            }
            while stack.last().is_some_and(|&(n, _)| n > indent) {
                stack.pop();
                pending = None;
            }
            if stack.last().is_some_and(|&(n, _)| n == indent) {
                pending = None;
            }
            if let Some(slot) = pending.take() {
                s = properties(s)?;
                if empty(s) {
                    pending = Some(slot);
                    continue;
                }
                if marker(s, "-") {
                    self.doc.nodes[slot] = Node::Sequence(vec![]);
                } else if marker(s, "?") || colon(s).is_some() {
                    self.doc.nodes[slot] = Node::Map(vec![]);
                } else {
                    self.value(slot, s, stack.last().map(|x| x.0))?;
                    continue;
                }
                stack.push((indent, slot));
            }
            let Some(&(depth, mut parent)) = stack.last() else {
                return Err(BLOCK.into());
            };
            if depth != indent {
                return Err(BLOCK.into());
            }
            if marker(s, "-") {
                let child = self.doc.slot();
                let Node::Sequence(items) = &mut self.doc.nodes[parent] else {
                    return Err(BLOCK.into());
                };
                items.push(child);
                s = white(&s[1..]);
                if colon(s).is_none() {
                    if !self.value(child, s, Some(indent))? {
                        pending = Some(child);
                    }
                    continue;
                }
                indent = line.len() - s.len();
                parent = child;
                self.doc.nodes[parent] = Node::Map(vec![]);
                stack.push((indent, parent));
            }
            if marker(s, "?") {
                let key = self.doc.slot();
                self.value(key, white(&s[1..]), Some(indent))?;
                explicit = Some(key);
                continue;
            }
            let Some(i) = colon(s) else {
                if self
                    .lines
                    .peek()
                    .is_some_and(|l| colon(l.trim_start()).is_some())
                {
                    return Err(MULTI_MAP.into());
                }
                return Err(BLOCK.into());
            };
            let key = if let Some(key) = explicit.take() {
                if i != 0 {
                    return Err(BLOCK.into());
                }
                key
            } else {
                let key = self.doc.slot();
                self.value(key, s[..i].trim_end_matches([' ', '\t']), None)?;
                key
            };
            let value = self.doc.slot();
            self.doc.pair(parent, key, value)?;
            if !self.value(value, white(&s[i + 1..]), Some(indent))? {
                pending = Some(value)
            }
        }
        if directive {
            return Err(DOCUMENT_START.into());
        }
        Ok(roots)
    }

    fn value(&mut self, slot: usize, s: &'a str, parent: Option<usize>) -> Result<bool> {
        let s = properties(s)?;
        if empty(s) {
            return Ok(false);
        }
        if s.contains('\0') {
            return Err(BLOCK.into());
        }
        let tail = match s.as_bytes()[0] {
            b'[' | b'{' => self.flow(slot, s)?,
            b'"' | b'\'' => {
                let (value, tail) = self.quoted(s)?;
                self.doc.nodes[slot] = Node::Scalar(value);
                tail
            }
            b'|' | b'>' => {
                self.doc.nodes[slot] = Node::Scalar(self.block(s, parent.unwrap_or(0))?);
                ""
            }
            b'-' if marker(s, "-") => {
                return Err("Block sequence entries are not allowed in this context.".into());
            }
            _ => {
                self.doc.nodes[slot] = Node::Scalar(self.plain(s, parent)?);
                ""
            }
        };
        if !empty(white(tail)) {
            return Err(BLOCK.into());
        }
        Ok(true)
    }

    fn plain(&mut self, s: &str, parent: Option<usize>) -> Result<String> {
        fn part(s: &str) -> &str {
            let end = s
                .char_indices()
                .find(|(i, c)| *c == '#' && s[..*i].ends_with([' ', '\t']))
                .map_or(s.len(), |p| p.0);
            &s[..end]
        }
        if colon(s).is_some() {
            return Err(BAD_MAP.into());
        }
        let mut result = part(s).trim_end_matches([' ', '\t']).to_owned();
        if part(s).len() != s.len() {
            return Ok(result);
        }
        let mut blanks = 0;
        while let Some(&line) = self.lines.peek() {
            let raw = line.trim_end_matches('\n');
            let text = raw.trim_start_matches(' ');
            if text.is_empty() {
                self.lines.next();
                blanks += 1;
                continue;
            }
            if parent.is_none_or(|depth| raw.len() - text.len() <= depth) || text.starts_with('#') {
                break;
            }
            if text.starts_with('\t') {
                return Err(TAB.into());
            }
            if colon(text).is_some() {
                return Err(MULTI_MAP.into());
            }
            self.lines.next();
            if blanks == 0 {
                result.push(' ')
            } else {
                result.push_str(&"\n".repeat(blanks));
            }
            blanks = 0;
            result.push_str(part(text).trim_end_matches([' ', '\t']));
            if part(text).len() != text.len() {
                break;
            }
        }
        Ok(result)
    }

    fn block(&mut self, s: &str, parent: usize) -> Result<String> {
        let mut width = None;
        let mut chomp = None;
        let options = &s[1..];
        let end = options.find([' ', '\t']).unwrap_or(options.len());
        for b in options[..end].bytes() {
            match b {
                b'1'..=b'9' if width.is_none() => width = Some(parent + usize::from(b - b'0')),
                b'+' | b'-' if chomp.is_none() => chomp = Some(b),
                _ => return Err(
                    "While scanning a block scalar, did not find expected comment or line break."
                        .into(),
                ),
            }
        }
        if !empty(white(&options[end..])) {
            return Err(
                "While scanning a block scalar, did not find expected comment or line break."
                    .into(),
            );
        }
        let mut value = String::new();
        let mut breaks = 0;
        let mut indented = false;
        while let Some(&line) = self.lines.peek() {
            let raw = line.trim_end_matches('\n');
            let indent = raw.len() - raw.trim_start_matches(' ').len();
            if indent == raw.len() && width.is_none_or(|n| indent <= n) {
                breaks += usize::from(line.ends_with('\n'));
                self.lines.next();
                continue;
            }
            if indent <= parent || width.is_some_and(|n| indent < n) {
                break;
            }
            let offset = *width.get_or_insert(indent);
            let next = raw[offset..].starts_with([' ', '\t']);
            if s.starts_with('>') && !indented && !next && !value.is_empty() && breaks > 0 {
                if breaks == 1 {
                    value.push(' ')
                }
                breaks -= 1;
            }
            value.push_str(&"\n".repeat(breaks));
            value.push_str(&raw[offset..]);
            breaks = usize::from(line.ends_with('\n'));
            indented = next;
            self.lines.next();
        }
        match chomp {
            Some(b'-') => (),
            Some(b'+') => value.push_str(&"\n".repeat(breaks)),
            _ if breaks > 0 && !value.is_empty() => value.push('\n'),
            _ => (),
        }
        Ok(value)
    }

    fn quoted(&mut self, s: &'a str) -> Result<(String, &'a str)> {
        let quote = s.as_bytes()[0];
        let mut rest = &s[1..];
        let mut result = String::new();
        loop {
            let end = rest
                .find(|c: char| c == char::from(quote) || quote == b'"' && c == '\\')
                .unwrap_or(rest.len());
            let part = &rest[..end];
            rest = &rest[end..];
            let continued = rest == "\\";
            if rest.is_empty() || continued {
                result.push_str(if continued {
                    part
                } else {
                    part.trim_end_matches([' ', '\t'])
                });
                let mut breaks = 0;
                loop {
                    let line = self.lines.next().ok_or(QUOTE)?;
                    rest = white(line.trim_end_matches('\n'));
                    if !rest.is_empty() {
                        break;
                    }
                    breaks += 1;
                }
                if breaks == 0 && !continued {
                    result.push(' ')
                }
                result.push_str(&"\n".repeat(breaks));
                continue;
            }
            result.push_str(part);
            let marker = rest.as_bytes()[0];
            rest = &rest[1..];
            if marker == quote {
                if quote == b'\'' && rest.starts_with('\'') {
                    result.push('\'');
                    rest = &rest[1..];
                    continue;
                }
                return Ok((result, rest));
            }
            let code = rest.chars().next().ok_or(QUOTE)?;
            rest = &rest[code.len_utf8()..];
            result.push(match code{
                '0'=>'\0','a'=>'\x07','b'=>'\x08','t'|'\t'=>'\t','n'=>'\n','v'=>'\x0b','f'=>'\x0c',
                'r'=>'\r','e'=>'\x1b',' '|'\\'|'/'|'"'=>code,'N'=>'\u{85}','_'=>'\u{a0}','L'=>'\u{2028}','P'=>'\u{2029}',
                'x'|'u'|'U'=>{
                    let width=match code{'x'=>2,'u'=>4,_=>8};
                    let hex=rest.get(..width).filter(|v|v.bytes().all(|b|b.is_ascii_hexdigit()))
                        .ok_or("While scanning a quoted scalar, did not find expected hexadecimal number.")?;
                    rest=&rest[width..];
                    u32::from_str_radix(hex,16).ok().and_then(char::from_u32)
                        .ok_or("While scanning a quoted scalar, found invalid Unicode surrogates.")?
                }
                _=>return Err("While scanning a quoted scalar, found unknown escape character.".into())
            });
        }
    }

    fn spacing(&mut self, mut s: &'a str) -> &'a str {
        s = white(s);
        while empty(s) {
            let Some(line) = self.lines.next() else {
                return "";
            };
            s = white(line.trim_end_matches('\n'));
        }
        s
    }

    fn flow(&mut self, slot: usize, mut s: &'a str) -> Result<&'a str> {
        enum Step {
            Value(usize),
            Item(usize),
            Colon(usize),
            Comma(usize),
        }
        use Step::*;
        let mut actions = vec![Value(slot)];
        while let Some(step) = actions.pop() {
            s = self.spacing(s);
            match step {
                Value(id) => {
                    s = properties(s)?;
                    let Some(first) = s.as_bytes().first() else {
                        return Err(NODE.into());
                    };
                    match first {
                        b'[' | b'{' => {
                            self.doc.nodes[id] = if *first == b'[' {
                                Node::Sequence(vec![])
                            } else {
                                Node::Map(vec![])
                            };
                            actions.push(Item(id));
                            s = &s[1..];
                        }
                        b'\'' | b'"' => {
                            let (value, tail) = self.quoted(s)?;
                            self.doc.nodes[id] = Node::Scalar(value);
                            s = tail;
                        }
                        _ => {
                            let mut value = String::new();
                            loop {
                                let end = s
                                    .char_indices()
                                    .find(|&(i, c)| match c {
                                        ',' | '}' | ']' | '[' | '{' => true,
                                        '#' => s[..i].ends_with([' ', '\t']),
                                        ':' => {
                                            s[i + 1..].is_empty()
                                                || s[i + 1..].starts_with([
                                                    ' ', '\t', ',', '}', ']', '[', '{',
                                                ])
                                        }
                                        _ => false,
                                    })
                                    .map_or(s.len(), |p| p.0);
                                value.push_str(s[..end].trim_end_matches([' ', '\t']));
                                s = &s[end..];
                                if !empty(s) {
                                    break;
                                }
                                s = self.spacing(s);
                                if s.is_empty() || s.starts_with([',', '}', ']', ':']) {
                                    break;
                                }
                                value.push(' ');
                            }
                            if value.is_empty() {
                                return Err(NODE.into());
                            }
                            self.doc.nodes[id] = Node::Scalar(value);
                        }
                    }
                }
                Item(parent) => {
                    let map = matches!(self.doc.nodes[parent], Node::Map(_));
                    if s.starts_with(if map { '}' } else { ']' }) {
                        s = &s[1..];
                        continue;
                    }
                    let key = self.doc.slot();
                    actions.push(Comma(parent));
                    if map {
                        let value = self.doc.slot();
                        self.doc.pair(parent, key, value)?;
                        actions.push(Colon(value));
                        if marker(s, "?") {
                            s = self.spacing(&s[1..]);
                        }
                    } else if let Node::Sequence(items) = &mut self.doc.nodes[parent] {
                        items.push(key)
                    }
                    actions.push(Value(key));
                }
                Colon(value) => {
                    if let Some(tail) = s.strip_prefix(':') {
                        s = self.spacing(tail);
                        if !s.starts_with([',', '}']) {
                            actions.push(Value(value))
                        }
                    }
                }
                Comma(parent) => {
                    let map = matches!(self.doc.nodes[parent], Node::Map(_));
                    if s.starts_with(',') {
                        s = &s[1..];
                        actions.push(Item(parent));
                    } else if s.starts_with(if map { '}' } else { ']' }) {
                        s = &s[1..];
                    } else if map {
                        return Err(
                            "While parsing a flow mapping, did not find expected ',' or '}'."
                                .into(),
                        );
                    } else {
                        return Err(
                            "While parsing a flow sequence, did not find expected ',' or ']'."
                                .into(),
                        );
                    }
                }
            }
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::super::domains::parse;

    const DEFINITION: &str = "domains:\n  Algebra:\n    stratum: S3\n    definition: ";

    #[test]
    fn reserved_indicators_cannot_start_plain_nodes_in_block_or_flow() {
        let error =
            "While scanning for the next token, found character that cannot start any token.";
        for value in ["@foo", "`foo", "%foo"] {
            assert_eq!(parse(&format!("{DEFINITION}{value}\n")).unwrap_err(), error);
            let flow = format!("domains: {{Algebra: {{stratum: S3, definition: {value}}}}}\n");
            assert_eq!(parse(&flow).unwrap_err(), error);
        }
    }

    #[test]
    fn reserved_indicators_in_scalar_content_are_preserved() {
        for value in [
            "\"@foo\"",
            "'`foo'",
            "'%foo'",
            "x@foo `bar %baz",
            ">-\n      @one\n      %two",
        ] {
            assert_eq!(
                parse(&format!("{DEFINITION}{value}\n")).unwrap()["Algebra"],
                3
            );
        }
        let flow = "domains: {Algebra: {stratum: S3, definition: '@foo'}}\n";
        assert_eq!(parse(flow).unwrap()["Algebra"], 3);
    }

    #[test]
    fn version_directive_and_end_marker_obey_document_boundaries() {
        let body = format!("{DEFINITION}words\n");
        assert_eq!(
            parse(&format!("%YAML 1.2\n%YAML 1.2\n---\n{body}")).unwrap_err(),
            "While scanning a version directive, did not find preceding <document end>."
        );
        assert_eq!(
            parse(&format!("{body}... extra\n")).unwrap_err(),
            "Did not find expected <document start>."
        );
        let valid = format!("%YAML 1.2\n%TAG !e! tag:example.org,2024:\n---\n{body}... \t# end\n");
        assert_eq!(parse(&valid).unwrap()["Algebra"], 3);
        let next = format!("{valid}%YAML 1.2\n---\n{body}");
        assert_eq!(parse(&next).unwrap_err(), super::ROOT);
    }
}
