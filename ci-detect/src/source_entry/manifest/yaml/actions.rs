//! Stream metadata for the Actions reader only. A reference is an edge to
//! an existing slot, including when a node points back to an ancestor.
use super::{Document, Lines, Node, Reader, Result, TAB, properties, white};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Metadata {
    pub(super) lines: HashMap<usize, usize>,
    pub(super) block: HashMap<usize, i32>,
    pub(super) eof: bool,
    pub(super) error_line: Option<usize>,
    anchors: HashMap<String, usize>,
    tagged: HashSet<usize>,
    anchored: HashSet<usize>,
    aliases: HashMap<usize, usize>,
    forward: Vec<(usize, String)>,
    pub(super) handles: HashSet<String>,
    separators: Vec<char>,
    keys: HashMap<(usize, String), usize>,
}

impl Metadata {
    pub(super) fn line(&self, id: usize) -> usize {
        self.lines.get(&id).copied().unwrap_or(1)
    }
    // A duplicate is visible once the previous value is complete, before
    // attempting to read a later malformed sibling.
    pub(super) fn close_pair(&mut self, doc: &Document, id: usize) -> Result<()> {
        let Node::Map(items) = &doc.nodes[id] else {
            return Ok(());
        };
        let Some(&(key, value)) = items.last() else {
            return Ok(());
        };
        let target = self.aliases.get(&key).copied().unwrap_or(key);
        if let Node::Scalar(k) = &doc.nodes[target]
            && let Some(previous) = self.keys.insert((id, k.clone()), value)
            && previous != value
        {
            self.error_line = Some(self.line(target));
            return Err(format!("Duplicate key {k}"));
        }
        Ok(())
    }
    // RepresentationModel has a separate loading limit from the policy's
    // walk limit. Count the syntactic nesting here, before resolving edges.
    pub(super) fn finish(&mut self, doc: &Document, root: Option<usize>) -> Result<()> {
        let mut stack: Vec<_> = root.into_iter().map(|id| (id, 0)).collect();
        while let Some((id, depth)) = stack.pop() {
            if depth >= 100 {
                self.error_line = Some(1);
                return Err("The maximum depth has been exceeded.".into());
            }
            match &doc.nodes[id] {
                Node::Sequence(items) => stack.extend(items.iter().rev().map(|&i| (i, depth + 1))),
                Node::Map(items) => {
                    for &(k, v) in items.iter().rev() {
                        stack.extend([(v, depth + 1), (k, depth + 1)]);
                    }
                }
                Node::Scalar(_) => (),
            }
        }
        for (id, name) in self.forward.drain(..) {
            let target = self
                .anchors
                .get(&name)
                .ok_or_else(|| format!("The anchor '{name}' does not exists"))?;
            self.aliases.insert(id, *target);
        }
        self.anchors.clear();
        self.handles.clear();
        Ok(())
    }
}

fn property_end(s: &str) -> usize {
    s.find([' ', '\t', ',', '[', ']', '{', '}'])
        .unwrap_or(s.len())
}

impl<'a> Reader<'a> {
    pub(super) fn unicode(&mut self, value: Option<u32>, rest: &mut &'a str) -> Result<char> {
        let invalid = "While scanning a quoted scalar, found invalid Unicode surrogates.";
        if let Some(a) = &mut self.actions {
            if value.is_some_and(|v| v > 0x10ffff) {
                return Err(
                    "While scanning a quoted scalar, found invalid Unicode character escape code."
                        .into(),
                );
            }
            if let Some(hi @ 0xd800..=0xdbff) = value
                && let Some(tail) = rest.strip_prefix("\\u")
                && let Some(hex) = tail.get(..4)
                && hex.bytes().all(|b| b.is_ascii_hexdigit())
            {
                let lo = u32::from_str_radix(hex, 16).map_err(|_| invalid)?;
                if !(0xdc00..=0xdfff).contains(&lo) {
                    a.error_line = Some(1);
                    return Err("A valid low surrogate character is between 0xdc00 and 0xdfff, inclusive. (Parameter 'lowSurrogate')".into());
                }
                *rest = &tail[4..];
                return char::from_u32(0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00))
                    .ok_or_else(|| invalid.to_owned());
            }
        }
        value
            .and_then(char::from_u32)
            .ok_or_else(|| invalid.to_owned())
    }

    pub(super) fn separator(&self, n: usize) -> char {
        self.actions
            .as_ref()
            .and_then(|a| a.separators.get(n - 1))
            .copied()
            .unwrap_or('\n')
    }

    pub(super) fn folded(&self, out: &mut String, breaks: usize, continued: bool) {
        let first = self.lines.number - breaks - 1;
        let separator = self.separator(first);
        if !continued {
            if separator != '\n' {
                out.push(separator);
            } else if breaks == 0 {
                out.push(' ');
            }
        }
        for n in first + 1..self.lines.number {
            out.push(self.separator(n));
        }
    }

    pub(super) fn properties(&mut self, id: usize, mut s: &'a str) -> Result<&'a str> {
        let Some(a) = &mut self.actions else {
            return properties(s);
        };
        if !super::empty(s) {
            a.lines.entry(id).or_insert(self.lines.number);
        }
        while s.starts_with(['&', '!']) {
            let end = if s.starts_with("!<") {
                let end = s
                    .find(['>', ' ', '\t'])
                    .filter(|&i| s[i..].starts_with('>'))
                    .ok_or("While scanning a tag, did not find the expected '>'.")?
                    + 1;
                if end == 3 {
                    a.error_line = Some(1);
                    return Err("Tag value must not be empty. (Parameter 'value')".into());
                }
                if !s[end..].is_empty() && !s[end..].starts_with([' ', '\t', ',']) {
                    return Err("While scanning a tag, did not find expected whitespace, comma or line break.".into());
                }
                end
            } else {
                property_end(s)
            };
            let (property, tail) = s.split_at(end);
            if let Some(name) = property.strip_prefix('&') {
                if name.is_empty() {
                    return Err("While scanning an anchor or alias, found value containing disallowed: []{},".into());
                }
                if !a.anchored.insert(id) {
                    return Err("While parsing a node, found more than one anchor.".into());
                }
                a.anchors.insert(name.to_owned(), id);
            } else if !a.tagged.insert(id) {
                return Err(super::BLOCK.into());
            } else if !property.starts_with("!!")
                && !property.starts_with("!<")
                && let Some(i) = property[1..].find('!')
                && !a.handles.contains(&property[..i + 2])
            {
                return Err("While parsing a node, found undefined tag handle.".into());
            }
            s = white(tail);
        }
        if s.starts_with('*') {
            if a.tagged.contains(&id) || a.anchored.contains(&id) {
                return Err("While parsing a node, did not find expected token.".into());
            }
            Ok(s)
        } else {
            properties(s)
        }
    }
    pub(super) fn alias(&mut self, id: usize, s: &'a str) -> Result<&'a str> {
        let a = self.actions.as_mut().ok_or(super::NODE)?;
        let (property, tail) = s.split_at(property_end(s));
        let name = &property[1..];
        if name.is_empty() {
            return Err(
                "While scanning an anchor or alias, found value containing disallowed: []{},"
                    .into(),
            );
        }
        if let Some(target) = a.anchors.get(name) {
            a.aliases.insert(id, *target);
        } else {
            a.forward.push((id, name.to_owned()));
        }
        Ok(tail)
    }
}

pub(in crate::source_entry) struct Stream {
    pub roots: Vec<usize>,
    pub nodes: Vec<Node>,
    meta: Metadata,
}
impl Stream {
    pub fn line(&self, id: usize) -> usize {
        self.meta.line(id)
    }
    pub fn style(&self, id: usize) -> i32 {
        self.meta.block.get(&id).copied().unwrap_or(1)
    }
    pub fn parse(text: &str) -> std::result::Result<Self, (usize, String)> {
        let text = text.replace("\r\n", "\n").replace(['\r', '\u{85}'], "\n");
        let separators = text
            .chars()
            .filter(|c| matches!(c, '\n' | '\u{2028}' | '\u{2029}'))
            .collect();
        let normalized = text.replace(['\u{2028}', '\u{2029}'], "\n");
        let mut reader = Reader {
            lines: Lines::new(normalized.trim_end_matches('\0')),
            doc: Document::default(),
            actions: Some(Metadata {
                separators,
                ..Metadata::default()
            }),
        };
        let result = reader.documents();
        let mut meta = reader.actions.unwrap_or_default();
        let mut roots = result.map_err(|error| {
            let line = if error == TAB || error.starts_with("The anchor '") {
                1
            } else {
                reader.lines.number + usize::from(meta.eof)
            };
            (meta.error_line.unwrap_or(line), error)
        })?;
        meta.finish(&reader.doc, roots.last().copied())
            .map_err(|e| (meta.error_line.unwrap_or(1), e))?;
        let mut nodes = reader.doc.nodes;
        let resolve = |i: &mut usize| {
            if let Some(t) = meta.aliases.get(i) {
                *i = *t
            }
        };
        for node in &mut nodes {
            match node {
                Node::Sequence(items) => items.iter_mut().for_each(resolve),
                Node::Map(items) => {
                    for (k, v) in items {
                        resolve(k);
                        resolve(v);
                    }
                }
                Node::Scalar(_) => (),
            }
        }
        roots.iter_mut().for_each(resolve);
        Ok(Self { roots, nodes, meta })
    }
}
