//! Markdown structure and tracked declarations consumed by the formal-answer checks.
use crate::{inputs, policy};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use regex::Regex;
use std::{collections::HashMap, path::Path};

const AUTHORITY: &str = "5. Settle outcomes and freeze the answer register";
const INVENTORY: &str = "1. Inventory raw clauses";
const GENERAL: &str = "3. Fix the exact statement echo";
const SEARCH: &str = "2. Search and model";
const COMPLETION: &str = "4. Implement the inferential completion";
const PERSISTENCE: &str = "6. Persist project source and account for the worktree";
const CONVERSATION: &str = "Conversation contract";
const METHOD: &str = "Method anchors";
const OWN: &str = "Self anchors";

// Keep inline code distinct from prose, fenced samples and table structure.
// A section starts only at a root heading and includes lower-level headings.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Heading(u8),
    List(bool),
    Item,
    Paragraph,
    Table,
    Omitted,
    Other,
}
struct Block {
    start: usize,
    kind: Kind,
    parent: Option<usize>,
    end: usize,
    text: String,
    codes: Vec<String>,
}
pub struct Document(Vec<Block>);

impl Document {
    pub fn parse(source: &str) -> Self {
        let mut blocks = Vec::<Block>::new();
        let mut parents = Vec::<usize>::new();
        let mut ignored = 0;
        for (event, span) in Parser::new_ext(source, Options::ENABLE_TABLES).into_offset_iter() {
            let raw = &source[span];
            match event {
                Event::Start(tag) => {
                    let kind = match tag {
                        Tag::Heading { level, .. } => Kind::Heading(level as u8),
                        Tag::List(start) => Kind::List(start.is_some()),
                        Tag::Item => Kind::Item,
                        // Markdig exposes each pipe cell as its own paragraph.
                        Tag::Paragraph | Tag::TableCell => Kind::Paragraph,
                        Tag::Table(_) => Kind::Table,
                        Tag::HtmlBlock
                        | Tag::CodeBlock(_)
                        | Tag::Link {
                            link_type: LinkType::Autolink | LinkType::Email,
                            ..
                        } => {
                            ignored += 1;
                            Kind::Omitted
                        }
                        _ => Kind::Other,
                    };
                    blocks.push(Block {
                        start: blocks.len(),
                        kind,
                        parent: parents.last().copied(),
                        end: 0,
                        text: String::new(),
                        codes: vec![],
                    });
                    parents.push(blocks.len() - 1);
                }
                Event::End(_) => {
                    if let Some(i) = parents.pop() {
                        if blocks[i].kind == Kind::Omitted {
                            ignored -= 1;
                        }
                        blocks[i].end = blocks.len();
                    }
                }
                // An entity is a separate leaf in the pinned PlainText visitor.
                // The offset iterator emits one decoded Text event for each
                // recognized reference. Literal and escaped ampersands stay literal.
                Event::Text(ref text) if !policy::plain_text(raw.as_bytes(), text.as_bytes()) => {}
                Event::Text(ref t) | Event::Code(ref t) if ignored == 0 => {
                    if let Some(&i) = parents.iter().rev().find(|&&i| {
                        matches!(
                            blocks[i].kind,
                            Kind::Heading(_) | Kind::Paragraph | Kind::Item
                        )
                    }) {
                        blocks[i].text.push_str(t);
                        if matches!(event, Event::Code(_)) {
                            blocks[i].codes.push(t.to_string());
                        }
                    }
                }
                _ => (),
            }
        }
        Self(blocks)
    }
    fn headings(&self) -> impl Iterator<Item = (usize, &Block)> {
        self.0
            .iter()
            .enumerate()
            .filter(|(_, b)| b.parent.is_none() && matches!(b.kind, Kind::Heading(_)))
    }
    fn after(&self, i: usize) -> &[Block] {
        let Kind::Heading(level) = self.0[i].kind else {
            return &[];
        };
        let start = self.0[i].end;
        let end = self
            .headings()
            .find(|(n, b)| *n > i && matches!(b.kind,Kind::Heading(h) if h<=level))
            .map_or(self.0.len(), |(n, _)| n);
        &self.0[start..end]
    }
    fn sections(&self, title: &str) -> Vec<&[Block]> {
        self.headings()
            .filter(|(_, b)| b.text == title)
            .map(|(i, _)| self.after(i))
            .collect()
    }
    fn section(&self, title: &str) -> &[Block] {
        match self.sections(title).as_slice() {
            [s] => s,
            _ => &[],
        }
    }
    fn items(&self, section: &[Block], ordered: bool) -> Vec<&[Block]> {
        let mut items = vec![];
        for list in section.iter().filter(|b| b.kind == Kind::List(ordered)) {
            for item in &self.0[list.start + 1..list.end] {
                if item.kind == Kind::Item && item.parent == Some(list.start) {
                    items.push(&self.0[item.start..item.end]);
                }
            }
        }
        items
    }
    fn ordered(&self, title: &str, required: &[&[&str]]) -> bool {
        let sections = self.sections(title);
        let Some(section) = sections.first() else {
            return false;
        };
        let lists = section
            .iter()
            .filter(|b| b.kind == Kind::List(true))
            .count();
        let items = self.items(section, true);
        policy::ordered(sections.len(), lists, items.len(), required.len())
            && items
                .iter()
                .zip(required)
                .all(|(item, keys)| has(item, keys))
    }
    pub fn authority(&self) -> bool {
        let section = self.section(AUTHORITY);
        let mut lists = section
            .iter()
            .enumerate()
            .filter(|(_, b)| b.kind == Kind::List(true));
        let Some((pos, _)) = lists.next() else {
            return false;
        };
        if lists.next().is_some() {
            return false;
        }
        let first = Regex::new(r"(?i)\bfirst(?:\s+|-)match(?:ing)?\b").unwrap();
        let introduction = section[..pos]
            .iter()
            .any(|b| matches!(b.kind, Kind::Paragraph | Kind::Item) && first.is_match(&b.text));
        let items = self.items(section, true);
        let catch = Regex::new(r"(?i)\botherwise\b").unwrap();
        let last = items
            .last()
            .is_some_and(|row| row.iter().any(|b| catch.is_match(&b.text)));
        let tables = self
            .headings()
            .filter(|(_, b)| {
                let word = b.text.split(' ').next().unwrap_or_default();
                word.eq_ignore_ascii_case("Acceptance") || word.eq_ignore_ascii_case("Decision")
            })
            .flat_map(|(i, _)| self.after(i))
            .filter(|b| b.kind == Kind::Table)
            .count();
        policy::authority(introduction, last, tables)
    }
    pub fn core(&self) -> bool {
        has(
            self.section(INVENTORY),
            &[
                "not-formalizable",
                "formalizable-core",
                "conditional-empirical",
                "P",
                "G",
                "S",
            ],
        )
    }
    pub fn general(&self) -> bool {
        self.ordered(GENERAL, &[&["P"], &["G"], &["S", "G", "P"]])
    }
    pub fn search(&self) -> bool {
        self.ordered(
            SEARCH,
            &[
                &[
                    "C",
                    "Meta/FILEMAP.toml",
                    "D5/",
                    "Blueprint/",
                    "Library/",
                    "Problems/",
                    "Evidence/",
                    "Chronicle/",
                ],
                &["F", "D5/", "Blueprint/", ".lake/packages/mathlib/Mathlib/"],
                &["M", "P", "G", "S"],
            ],
        )
    }
    pub fn growth(&self) -> bool {
        self.ordered(
            COMPLETION,
            &[
                &["premise-map"],
                &[
                    "G",
                    "project-source",
                    "tracked-lean",
                    "generalization-audit",
                ],
                &["S", "G", "P", "tracked-S"],
            ],
        ) && self.ordered(
            PERSISTENCE,
            &[
                &[
                    "reuse-complete",
                    "project-source",
                    "S",
                    "tracked-S",
                    "make lean",
                ],
                &[
                    "persist-generalization",
                    "G",
                    "generalization-audit",
                    "tracked-lean",
                    "S",
                    "tracked-S",
                    "Describe",
                    "make lean",
                ],
                &[
                    "retain-specialization-open",
                    "S",
                    "tracked-S",
                    "generalization-audit",
                    "open",
                ],
                &["discard-thin", "failed-or-uncompiled", "open"],
                &["open-compile", "open"],
            ],
        ) && !codes(&self.0).any(|v| {
            matches!(
                v,
                "active-frozen"
                    | "Golden/Frozen/accepted/"
                    | "codex-formalize"
                    | "deposit-new"
                    | "open-deposit"
            )
        })
    }
    pub fn placement(&self) -> bool {
        let section = self.section(COMPLETION);
        let prose = section
            .iter()
            .filter(|b| matches!(b.kind, Kind::Paragraph | Kind::Item) && !b.text.is_empty())
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        has(
            section,
            &[
                "placement-audit",
                "canonical-domain",
                "mathematical-subject",
                "dependency-neighborhood",
                "D5/S3/ConceptDynamics/Answering/",
            ],
        ) && Regex::new(
            r"(?i)\b(?:is|are)\s+(?:not|never)\s+(?:a\s+)?(?:default\s+)?(?:destination|sink)\b",
        )
        .unwrap()
        .is_match(&prose)
    }
    pub fn conversation(&self) -> bool {
        self.ordered(
            CONVERSATION,
            &[
                &["plain"],
                &["show-work", "record"],
                &["in-repository", "D5/", "make lean", "tracked-S"],
            ],
        )
    }
    fn anchors(&self, title: &str) -> Vec<(&str, &str)> {
        self.items(self.section(title), false)
            .into_iter()
            .filter_map(|row| {
                let mut values = codes(row);
                Some((values.next()?, values.next().unwrap_or_default()))
            })
            .collect()
    }
    pub fn check_tracked(&self, root: &Path) -> Result<(), String> {
        // Enumerate and read the whole selected D5 inventory before validating the two lists.
        let mut sources = HashMap::new();
        for entry in crate::tracked(root).map_err(|e| e.to_string())? {
            if entry.relative_path.starts_with("D5/") {
                let text = inputs::read_text(&entry.full_path).map_err(|e| e.to_string())?;
                sources.insert(entry.relative_path, text);
            }
        }
        let methods = self.anchors(METHOD);
        let own = self.anchors(OWN);
        let a = unresolved(&methods, &sources);
        let b = unresolved(&own, &sources);
        if policy::anchors(methods.len(), own.len(), a.len(), b.len()) {
            return Ok(());
        }
        if methods.is_empty() || own.is_empty() {
            return Err("Assert.NotEmpty() Failure: Collection was empty".into());
        }
        Err(format!(
            "Assert.Empty() Failure: Collection was not empty\nCollection: {:?}",
            if a.is_empty() { b } else { a }
        ))
    }
    pub fn check_fixture(&self, sources: &[(&str, &str)], expected: &[&str]) -> Result<(), String> {
        let data = sources
            .iter()
            .map(|&(path, text)| (path.to_owned(), text.to_owned()))
            .collect();
        let anchors = self.anchors(OWN);
        let actual = unresolved(&anchors, &data);
        if actual == expected {
            Ok(())
        } else {
            Err(format!("Expected {expected:?}, actual {actual:?}"))
        }
    }
}
fn codes(blocks: &[Block]) -> impl Iterator<Item = &str> {
    blocks
        .iter()
        .flat_map(|b| b.codes.iter().map(String::as_str))
}
fn has(blocks: &[Block], required: &[&str]) -> bool {
    required
        .iter()
        .all(|key| codes(blocks).any(|value| value == *key))
}
fn declaration(source: &str, name: &str) -> bool {
    // Match ^theorem\s+<escaped literal>(?![A-Za-z0-9_']) in multiline mode.
    source
        .split_inclusive('\n')
        .scan(0, |offset, line| {
            let here = *offset;
            *offset += line.len();
            Some(&source[here..])
        })
        .any(|s| {
            s.strip_prefix("theorem").is_some_and(|rest| {
                for (i, c) in rest.char_indices() {
                    if !c.is_whitespace() {
                        return false;
                    }
                    if let Some(tail) = rest[i + c.len_utf8()..].strip_prefix(name)
                        && policy::boundary(tail.as_bytes().first().copied())
                    {
                        return true;
                    }
                }
                false
            })
        })
}
fn unresolved<'a>(anchors: &[(&'a str, &str)], sources: &HashMap<String, String>) -> Vec<&'a str> {
    anchors
        .iter()
        .filter_map(|&(name, path)| {
            (!sources.get(path).is_some_and(|s| declaration(s, name))).then_some(name)
        })
        .collect()
}
