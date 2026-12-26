//! Event order for the domain vocabulary. Keep scalar spellings (including
//! null and numbers), key order, and document boundaries until validation.
//! Containers refer to arena slots so malformed nesting needs no recursion.
use super::{Result, VocabularySyntax};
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

pub(in crate::source_entry) mod actions;

pub(in crate::source_entry) enum Node {
    Scalar(String),
    Map(Vec<(usize, usize)>),
    Sequence(Vec<usize>),
}

#[derive(Default)]
pub(super) struct Document {
    syntax: VocabularySyntax,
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

    pub(super) fn parse(text: &str, syntax: VocabularySyntax) -> Result<Self> {
        let (normalized, separators) = match syntax {
            VocabularySyntax::Admission => (text.replace("\r\n", "\n").replace('\r', "\n"), vec![]),
            VocabularySyntax::RepositoryConfiguration => yaml_lines(text),
        };
        let mut reader = Reader {
            lines: Lines::new(&normalized, separators),
            actions: None,
            doc: Self {
                syntax,
                ..Self::default()
            },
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

// Split all recognized line breaks for indentation. Scalar folding still
// needs to distinguish line and paragraph separators from normalized LF.
fn yaml_lines(text: &str) -> (String, Vec<char>) {
    let text = text.replace("\r\n", "\n").replace(['\r', '\u{85}'], "\n");
    let separators = text
        .chars()
        .filter(|c| matches!(c, '\n' | '\u{2028}' | '\u{2029}'))
        .collect();
    let normalized = text.replace(['\u{2028}', '\u{2029}'], "\n");
    (normalized, separators)
}

struct Lines<'a> {
    separators: Vec<char>,
    input: Peekable<SplitInclusive<'a, char>>,
    number: usize,
    width: usize,
}
impl<'a> Lines<'a> {
    fn new(s: &'a str, separators: Vec<char>) -> Self {
        Self {
            separators,
            input: s.trim_end_matches('\0').split_inclusive('\n').peekable(),
            number: 0,
            width: 0,
        }
    }
    fn next(&mut self) -> Option<&'a str> {
        let line = self.input.next()?;
        self.number += 1;
        self.width = line.trim_end_matches(['\n', '\0']).len();
        Some(line)
    }
    fn peek(&mut self) -> Option<&&'a str> {
        self.input.peek()
    }
}

struct Reader<'a> {
    lines: Lines<'a>,
    actions: Option<actions::Metadata>,
    doc: Document,
}

fn white(s: &str) -> &str {
    s.trim_start_matches([' ', '\t'])
}

// A tab may separate content only after spaces have satisfied the enclosing
// block's indentation. Check before skipping a blank line or a flow delimiter.
fn plain_continuation(raw: &str, parent: Option<usize>) -> Result<&str> {
    let rest = raw.trim_start_matches(' ');
    if rest.starts_with('\t') && parent.is_some_and(|depth| raw.len() - rest.len() <= depth) {
        return Err(
            "While scanning a plain scalar, found a tab character that violate indentation.".into(),
        );
    }
    Ok(white(rest))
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
        enum Explicit {
            Key(usize),
            Value { map: usize, slot: usize },
        }
        let project = self.doc.syntax == VocabularySyntax::RepositoryConfiguration;
        let mut roots = vec![];
        let mut stack: Vec<(usize, usize)> = vec![];
        let mut pending = None;
        let mut explicit = None;
        let mut start = true;
        let mut directive = false;
        let mut version_seen = false;
        'document: while let Some(line) = self.lines.next() {
            let terminated = line.ends_with('\n');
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
            if project && s.starts_with('\t') {
                // Between tokens, the first tab stops the indentation scan.
                // Close deeper blocks before skipping even a blank or comment.
                while stack.last().is_some_and(|&(depth, _)| depth > indent) {
                    stack.pop();
                    pending = None;
                }
                if stack.last().is_some_and(|&(depth, _)| depth == indent) {
                    return Err(TAB.into());
                }
                s = white(s);
                indent = line.len() - s.len();
            }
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
                if let Some(a) = &mut self.actions
                    && let Some(handle) = s
                        .strip_prefix("%TAG ")
                        .and_then(|t| t.split_whitespace().next())
                {
                    a.handles.insert(handle.into());
                }
                directive = true;
                continue;
            }
            if indent == 0 && marker(s, "---") {
                if !start && let Some(a) = &mut self.actions {
                    for &(_, id) in stack.iter().rev() {
                        a.close_pair(&self.doc, id)?;
                    }
                    a.finish(&self.doc, roots.last().copied())?;
                }
                directive = false;
                stack.clear();
                explicit = None;
                let root = self.doc.slot();
                roots.push(root);
                pending = Some(root);
                start = false;
                s = white(&s[3..]);
                if self.actions.is_some() || project {
                    if marker(s, "-") {
                        return Err(
                            "Block sequence entries are not allowed in this context.".into()
                        );
                    }
                    if colon(s).is_some() {
                        return Err(if s.starts_with(['\'', '"']) {
                            DOCUMENT_START
                        } else {
                            BAD_MAP
                        }
                        .into());
                    }
                }
                if empty(s) {
                    continue;
                }
            } else if directive {
                return Err(DOCUMENT_START.into());
            } else if indent == 0 && marker(s, "...") {
                if !empty(white(&s[3..])) {
                    return Err(DOCUMENT_START.into());
                }
                if let Some(a) = &mut self.actions {
                    for &(_, id) in stack.iter().rev() {
                        a.close_pair(&self.doc, id)?;
                    }
                    a.finish(&self.doc, roots.last().copied())?;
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
                if let Some((_, id)) = stack.pop()
                    && let Some(a) = &mut self.actions
                {
                    a.close_pair(&self.doc, id)?;
                }
                pending = None;
            }
            if self.actions.is_some()
                && !marker(s, "-")
                && stack.last().is_some_and(|&(n, id)| {
                    n == indent && matches!(self.doc.nodes[id], Node::Sequence(_))
                })
                && stack.len() > 1
                && stack[stack.len() - 2].0 == indent
            {
                stack.pop();
            }
            if stack.last().is_some_and(|&(n, id)| {
                n == indent
                    && !(self.actions.is_some()
                        && marker(s, "-")
                        && matches!(self.doc.nodes[id], Node::Map(_)))
            }) {
                pending = None;
            }
            if let Some(slot) = pending.take() {
                s = self.properties(slot, s)?;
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
            while marker(s, "-") {
                let child = self.doc.slot();
                let Node::Sequence(items) = &mut self.doc.nodes[parent] else {
                    return Err(BLOCK.into());
                };
                items.push(child);
                s = white(&s[1..]);
                if self.actions.is_some() && marker(s, "-") {
                    indent = line.len() - s.len();
                    parent = child;
                    self.properties(child, s)?;
                    self.doc.nodes[child] = Node::Sequence(vec![]);
                    stack.push((indent, child));
                    continue;
                }
                if colon(s).is_none() {
                    if !self.value(child, s, Some(indent))? {
                        pending = Some(child);
                    }
                    continue 'document;
                }
                if self.actions.is_some() {
                    s = self.properties(child, s)?;
                }
                indent = line.len() - s.len();
                parent = child;
                self.doc.nodes[parent] = Node::Map(vec![]);
                stack.push((indent, parent));
                break;
            }
            if let Some(a) = &mut self.actions {
                a.close_pair(&self.doc, parent)?;
            }
            if marker(s, "?") {
                let key = self.doc.slot();
                let inline = self.value(key, white(&s[1..]), Some(indent))?;
                if project {
                    // An explicit key is an entry even if no value indicator follows.
                    // An indented scalar can still fill the key on the next line.
                    let slot = self.doc.slot();
                    self.doc.pair(parent, key, slot)?;
                    explicit = Some(Explicit::Value { map: parent, slot });
                    if !inline {
                        pending = Some(key);
                    }
                } else {
                    explicit = Some(Explicit::Key(key));
                }
                continue;
            }
            let Some(i) = colon(s) else {
                if self.actions.is_some() {
                    let start = self.lines.number;
                    if s.starts_with(['\'', '"']) {
                        self.quoted(s, Some(indent))?;
                    }
                    if (s.starts_with('[') && !s.contains(']'))
                        || (s.starts_with('{') && !s.contains('}'))
                    {
                        self.spacing("", Some(indent), false)?;
                        if let Some(a) = &mut self.actions {
                            a.error_line = Some(start);
                        }
                        return Err(BLOCK.into());
                    }
                    if !terminated && !s.starts_with([']', '}', ',']) {
                        return Err(
                            "While scanning a simple key, could not find expected ':'.".into()
                        );
                    }
                    return Err(BLOCK.into());
                }
                if self
                    .lines
                    .peek()
                    .is_some_and(|l| colon(l.trim_start()).is_some())
                {
                    return Err(MULTI_MAP.into());
                }
                return Err(BLOCK.into());
            };
            let value = match explicit.take() {
                Some(Explicit::Value { map, slot }) if parent == map && i == 0 => slot,
                previous => {
                    let key = if let Some(Explicit::Key(key)) = previous {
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
                    value
                }
            };
            if !self.value(value, white(&s[i + 1..]), Some(indent))? {
                pending = Some(value)
            }
        }
        if directive {
            return Err(DOCUMENT_START.into());
        }
        if let Some(a) = &mut self.actions {
            for &(_, id) in stack.iter().rev() {
                a.close_pair(&self.doc, id)?;
            }
        }
        Ok(roots)
    }

    fn value(&mut self, slot: usize, s: &'a str, parent: Option<usize>) -> Result<bool> {
        let project = self.doc.syntax == VocabularySyntax::RepositoryConfiguration;
        let s = self.properties(slot, s)?;
        if empty(s) {
            return Ok(false);
        }
        if s.contains('\0') {
            return Err(BLOCK.into());
        }
        let tail = match s.as_bytes()[0] {
            b'*' if self.actions.is_some() => self.alias(slot, s)?,
            b']' | b'}' | b',' if self.actions.is_some() || project => return Err(NODE.into()),
            b'?' if (self.actions.is_some() || project) && marker(s, "?") => {
                return Err("Mapping keys are not allowed in this context.".into());
            }
            b'[' | b'{' => self.flow(slot, s, parent)?,
            b'"' | b'\'' => {
                let (value, tail) = self.quoted(s, parent)?;
                self.doc.nodes[slot] = Node::Scalar(value);
                tail
            }
            b'|' | b'>' => {
                if let Some(a) = &mut self.actions {
                    a.block.insert(slot, if s.starts_with('|') { 4 } else { 5 });
                }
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
        // A simple key ends at the colon. Blank lines after it belong to the value.
        if parent.is_none()
            && (self.actions.is_some()
                || self.doc.syntax == VocabularySyntax::RepositoryConfiguration)
        {
            return Ok(result);
        }
        let mut blanks = 0;
        while let Some(&line) = self.lines.peek() {
            let raw = line.trim_end_matches('\n');
            let text = if self.doc.syntax == VocabularySyntax::RepositoryConfiguration {
                plain_continuation(raw, parent)?
            } else {
                raw.trim_start_matches(' ')
            };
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
                if self.actions.is_some() {
                    self.lines.next();
                    return Err(BAD_MAP.into());
                }
                return Err(MULTI_MAP.into());
            }
            self.lines.next();
            self.folded(&mut result, blanks, false);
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
                b'0' if width.is_none() && self.actions.is_some() => {
                    return Err(
                        "While scanning a block scalar, found an indentation indicator equal to 0."
                            .into(),
                    );
                }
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
        let mut breaks = String::new();
        let mut indented = false;
        while let Some(&line) = self.lines.peek() {
            let raw = line.trim_end_matches('\n');
            let indent = raw.len() - raw.trim_start_matches(' ').len();
            if indent == raw.len() && width.is_none_or(|n| indent <= n) {
                if line.ends_with('\n') {
                    breaks.push(self.separator(self.lines.number + 1));
                }
                self.lines.next();
                continue;
            }
            if indent <= parent || width.is_some_and(|n| indent < n) {
                break;
            }
            let offset = *width.get_or_insert(indent);
            let next = raw[offset..].starts_with([' ', '\t']);
            if s.starts_with('>')
                && !indented
                && !next
                && !value.is_empty()
                && breaks.starts_with('\n')
            {
                if breaks.len() == 1 {
                    value.push(' ')
                }
                breaks.remove(0);
            }
            value.push_str(&breaks);
            value.push_str(&raw[offset..]);
            breaks.clear();
            if line.ends_with('\n') {
                breaks.push(self.separator(self.lines.number + 1));
            }
            indented = next;
            self.lines.next();
        }
        match chomp {
            Some(b'-') => (),
            Some(b'+') => value.push_str(&breaks),
            _ if !value.is_empty() => {
                if let Some(ch) = breaks.chars().next() {
                    value.push(ch);
                }
            }
            _ => (),
        }
        Ok(value)
    }

    fn quoted(&mut self, s: &'a str, parent: Option<usize>) -> Result<(String, &'a str)> {
        let start = self.lines.number;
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
                    let Some(line) = self.lines.next() else {
                        if let Some(a) = &mut self.actions {
                            a.error_line = Some(start);
                        }
                        return Err(QUOTE.into());
                    };
                    let raw = line.trim_end_matches('\n');
                    rest = white(raw);
                    if !rest.is_empty() {
                        if quote == b'"'
                            && (self.actions.is_some()
                                || self.doc.syntax == VocabularySyntax::RepositoryConfiguration)
                            && parent.is_some_and(|indent| raw.len() - rest.len() <= indent)
                        {
                            if let Some(a) = &mut self.actions {
                                a.error_line = Some(start);
                            }
                            return Err("While scanning a multi-line double-quoted scalar, found wrong indentation.".into());
                        }
                        break;
                    }
                    breaks += 1;
                }
                self.folded(&mut result, breaks, continued);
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
                if self.doc.syntax == VocabularySyntax::RepositoryConfiguration
                    && quote == b'"'
                    && rest.starts_with('#')
                {
                    return Err("While scanning a flow sequence end, found invalid comment after double-quoted scalar.".into());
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
                    let value=u32::from_str_radix(hex,16).ok();
                    self.unicode(value,&mut rest)?
                }
                _=>return Err("While scanning a quoted scalar, found unknown escape character.".into())
            });
        }
    }

    fn spacing(&mut self, mut s: &'a str, parent: Option<usize>, plain: bool) -> Result<&'a str> {
        let continuation = plain && self.doc.syntax == VocabularySyntax::RepositoryConfiguration;
        s = white(s);
        while empty(s) {
            // A comment ends a plain token. The enclosing flow state will
            // consume it and require a separator before any further value.
            if continuation && s.starts_with('#') {
                break;
            }
            let Some(line) = self.lines.next() else {
                return Ok("");
            };
            let raw = line.trim_end_matches('\n');
            s = if continuation {
                plain_continuation(raw, parent)?
            } else {
                white(raw)
            };
            if let (Some(a), Some(depth)) = (&mut self.actions, parent)
                && !empty(s)
                && !s.starts_with([']', '}', ','])
            {
                let indent = raw.len() - s.len();
                // A flow collection may close at its block's indentation.
                // A continued plain token must still be further indented.
                let invalid = if s.starts_with(['[', '{']) {
                    indent < depth
                } else if !plain && (s.starts_with(['\'', '"']) || marker(s, "-")) {
                    false
                } else {
                    indent <= depth
                };
                if invalid {
                    a.error_line = Some(1);
                    return Err(
                        "Operation is not valid due to the current state of the object.".into(),
                    );
                }
            }
        }
        Ok(s)
    }

    fn flow(&mut self, slot: usize, mut s: &'a str, indent: Option<usize>) -> Result<&'a str> {
        enum Step {
            Value(usize),
            Item(usize),
            Colon(usize, bool),
            Comma(usize),
            Implicit(usize, usize),
        }
        use Step::*;
        let project = self.doc.syntax == VocabularySyntax::RepositoryConfiguration;
        let mut actions = vec![Value(slot)];
        while let Some(step) = actions.pop() {
            s = self.spacing(s, indent, false)?;
            if let Some(a) = &mut self.actions {
                a.eof = s.is_empty();
            }
            match step {
                Value(id) => {
                    s = self.properties(id, s)?;
                    let Some(first) = s.as_bytes().first() else {
                        return Err(NODE.into());
                    };
                    if project
                        && s.strip_prefix('-')
                            .is_some_and(|after| after.starts_with([',', '[', ']', '{', '}']))
                    {
                        return Err("Invalid key indicator format.".into());
                    }
                    if ((self.actions.is_some() || project) && marker(s, "-"))
                        || (project && marker(s, "?"))
                    {
                        return Err(NODE.into());
                    }
                    match first {
                        b'*' if self.actions.is_some() => s = self.alias(id, s)?,
                        b'|' | b'>' if self.actions.is_some() || project => {
                            return Err("While scanning for the next token, found character that cannot start any token.".into());
                        }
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
                            let (value, tail) = self.quoted(s, indent)?;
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
                                // Check column only when consuming scalar content.
                                // A delimiter can close a collection at the outer indentation.
                                if project
                                    && end != 0
                                    && indent.is_some_and(|depth| {
                                        self.lines.width.saturating_sub(s.len()) <= depth
                                    })
                                {
                                    return Err("Operation is not valid due to the current state of the object.".into());
                                }
                                value.push_str(s[..end].trim_end_matches([' ', '\t']));
                                s = &s[end..];
                                if !empty(s) {
                                    break;
                                }
                                let previous = self.lines.number;
                                s = self.spacing(s, indent, true)?;
                                if self.actions.is_some() && (marker(s, "-") || colon(s).is_some())
                                {
                                    break;
                                }
                                if empty(s) || s.starts_with([',', '}', ']', ':']) {
                                    break;
                                }
                                if self.actions.is_some() || project {
                                    self.folded(
                                        &mut value,
                                        self.lines.number - previous - 1,
                                        false,
                                    );
                                } else {
                                    value.push(' ');
                                }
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
                        actions.push(Colon(value, false));
                        if marker(s, "?") {
                            s = self.spacing(&s[1..], indent, false)?;
                        }
                    } else if let Node::Sequence(items) = &mut self.doc.nodes[parent] {
                        items.push(key);
                        if self.actions.is_some() {
                            actions.push(Implicit(parent, key));
                        }
                    }
                    if !(map && self.actions.is_some() && marker(s, ":")) {
                        actions.push(Value(key));
                    }
                }
                Implicit(parent, key) if s.starts_with(':') => {
                    let id = self.doc.slot();
                    let value = self.doc.slot();
                    self.doc.nodes[id] = Node::Map(vec![(key, value)]);
                    if let Some(a) = &mut self.actions {
                        a.lines.insert(id, a.line(key));
                    }
                    if let Node::Sequence(items) = &mut self.doc.nodes[parent] {
                        *items.last_mut().ok_or(NODE)? = id;
                    }
                    actions.push(Colon(value, true));
                }
                Implicit(..) => (),
                Colon(value, implicit) => {
                    if let Some(tail) = s.strip_prefix(':') {
                        s = self.spacing(tail, indent, false)?;
                        if !s.starts_with([',', '}']) && !(implicit && s.starts_with(']')) {
                            actions.push(Value(value))
                        }
                    }
                }
                Comma(parent) => {
                    if let Some(a) = &mut self.actions {
                        a.close_pair(&self.doc, parent)?;
                    }
                    let map = matches!(self.doc.nodes[parent], Node::Map(_));
                    if s.starts_with(',') {
                        s = &s[1..];
                        actions.push(Item(parent));
                    } else if s.starts_with(if map { '}' } else { ']' }) {
                        s = &s[1..];
                    } else if map {
                        if let Some(a) = &self.actions
                            && let Node::Map(items) = &self.doc.nodes[parent]
                            && let Some(&(_, value)) = items.last()
                        {
                            let collection = !matches!(self.doc.nodes[value], Node::Scalar(_));
                            // The representation reader accepts a following scalar
                            // key after a collection even without a comma.
                            if (collection || !a.lines.contains_key(&value))
                                && !s.is_empty()
                                && !s.starts_with([']', ':', '{', '['])
                            {
                                actions.push(Item(parent));
                                continue;
                            }
                            if collection || !a.lines.contains_key(&value) {
                                return Err("While parsing a flow mapping,  did not find expected ',' or '}'.".into());
                            }
                        }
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
    fn configuration_and_actions_fold_scalars_using_the_original_break() {
        use super::{Document, Node, VocabularySyntax, actions::Stream};
        let has = |nodes: &[Node], text: &str| {
            nodes
                .iter()
                .any(|node| matches!(node, Node::Scalar(s) if s == text))
        };
        for (line, folded) in [
            ("\u{85}", " "),
            ("\u{2028}", "\u{2028}"),
            ("\u{2029}", "\u{2029}"),
        ] {
            for source in [
                format!("key: first{line}  second"),
                format!("key: \"first{line}  second\""),
                format!("{{key: first{line}  second}}"),
            ] {
                let expected = format!("first{folded}second");
                let config =
                    Document::parse(&source, VocabularySyntax::RepositoryConfiguration).unwrap();
                assert!(has(&config.nodes, &expected));
                let actions = Stream::parse(&source).unwrap();
                assert!(has(&actions.nodes, &expected));
                let admission = Document::parse(&source, VocabularySyntax::Admission).unwrap();
                assert!(has(&admission.nodes, &format!("first{line}  second")));
            }
        }
    }

    #[test]
    fn configuration_continuations_follow_the_containing_block() {
        use super::{Document, VocabularySyntax};
        for br in ["\n", "\r\n", "\u{85}", "\u{2028}", "\u{2029}"] {
            for (depth, prefix, suffix) in
                [(4, "    definition: ", ""), (2, "  A: {definition: ", "}")]
            {
                for indent in [0, depth, depth + 1] {
                    for quote in ["", "'", "\""] {
                        let spaces = " ".repeat(indent);
                        let head = if depth == 4 {
                            "domains:\n  A:\n"
                        } else {
                            "domains:\n"
                        };
                        let source =
                            format!("{head}{prefix}{quote}first{br}{spaces}second{quote}{suffix}");
                        let doc =
                            Document::parse(&source, VocabularySyntax::RepositoryConfiguration);
                        assert_eq!(doc.is_ok(), quote == "'" || indent > depth, "{source:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn configuration_tabs_between_tokens_unroll_block_indentation() {
        use super::{Document, VocabularySyntax::RepositoryConfiguration};
        for br in ["\n", "\r\n", "\u{85}", "\u{2028}", "\u{2029}"] {
            for token in [
                "one # end",
                "'one'",
                "\"one\" # end",
                "[one]",
                "{key: one} # end",
                "one\n      two # end",
                "|-\n      one",
                ">-\n      one",
                "",
            ] {
                for tail in ["", "# note", " \t# note"] {
                    for spaces in 0..=6 {
                        let padding = " ".repeat(spaces);
                        let prefix = format!("root:\n  a:\n    b: {token}\n{padding}\t{tail}\n");
                        // An outdent closes inner blocks even on a comment-only line.
                        for level in [0, 2, 4] {
                            let peer = " ".repeat(level);
                            let text = format!("{prefix}{peer}next: value\n").replace('\n', br);
                            let expected = ![0, 2, 4].contains(&spaces) && spaces > level;
                            assert_eq!(
                                Document::parse(&text, RepositoryConfiguration).is_ok(),
                                expected,
                                "{text:?}"
                            );
                        }
                    }
                }
            }
        }
        for (text, accepted) in [
            ("\troot: value", true),
            ("root:\n\tkey: value", false),
            ("root:\n \tkey: value", true),
            ("root: {key: 'end'\n\t}", true),
            ("root: {key: one\n\t}", false),
        ] {
            assert_eq!(
                Document::parse(text, RepositoryConfiguration).is_ok(),
                accepted,
                "{text:?}"
            );
        }
    }

    #[test]
    fn configuration_plain_tabs_require_the_minimum_spaces_first() {
        use super::{Document, Node, VocabularySyntax::RepositoryConfiguration};
        for br in ["\n", "\r\n", "\u{85}", "\u{2028}", "\u{2029}"] {
            for (prefix, suffix, depth) in [
                ("domains:\n  A:\n    definition: ", "", 4),
                ("domains:\n  A: {definition: ", "}", 2),
            ] {
                for spaces in [0, depth, depth + 1, depth + 2] {
                    let padding = " ".repeat(spaces);
                    let input = format!("{prefix}one{br}{padding}\t  two{suffix}");
                    let doc = Document::parse(&input, RepositoryConfiguration);
                    if spaces <= depth {
                        assert!(doc.is_err(), "{input:?}");
                    } else {
                        let join = if matches!(br, "\u{2028}" | "\u{2029}") {
                            br
                        } else {
                            " "
                        };
                        let expected = format!("one{join}two");
                        assert!(
                            doc.unwrap()
                                .nodes
                                .iter()
                                .any(|node| matches!(node, Node::Scalar(s) if *s == expected)),
                            "{input:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn configuration_flow_tokens_preserve_breaks_and_end_at_comments() {
        use super::{Document, Node, VocabularySyntax};
        for (input, expected) in [
            ("one\n\ntwo", None),
            ("one\n\n  two", Some("one\ntwo")),
            ("one\u{2028}\n  two", Some("one\u{2028}\ntwo")),
            ("one\n  # comment\n  two", None),
            ("one\n  # comment\n  ", Some("one")),
            ("one # comment\n  two", None),
            ("one # comment\n  ", Some("one")),
            ("one\n  - two", Some("one - two")),
            ("one\n  ? two", Some("one ? two")),
            ("one#two", Some("one#two")),
            ("one\ttwo", Some("one\ttwo")),
            ("one\n\t  two", None),
            ("one\n\t\n  two", None),
            ("one\n\t, ", None),
            ("one\n\t", None),
            ("one\n \t, ", Some("one")),
            ("one\n \t", Some("one")),
            ("one # end\n\t, ", Some("one")),
            ("\"one\"\n\t, ", Some("one")),
        ] {
            let text = format!("root: {{key: {input}}}");
            let doc = Document::parse(&text, VocabularySyntax::RepositoryConfiguration);
            if let Some(value) = expected {
                assert!(
                    doc.unwrap()
                        .nodes
                        .iter()
                        .any(|n| matches!(n, Node::Scalar(s) if s == value)),
                    "{text:?}"
                );
            } else {
                assert!(doc.is_err(), "{text:?}");
            }
        }
    }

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
