//! The issued command selector owns prefix and global option decisions.
//! Each selected verb retains its own closed set of argument arities.
use super::Result;
use crate::policy::judge_inputs::{self, CommandQuery, CommandReader, CommandWord, Dispatch};

mod tables;
use tables::*;
const INVALID: &str = "invalid native judge command result";

struct Words<'a>(&'a [String]);
impl CommandReader for Words<'_> {
    fn word(&self, index: i32) -> Option<CommandWord> {
        Some(judge_inputs::command_word(
            &self
                .0
                .get(index as usize)?
                .encode_utf16()
                .collect::<Vec<_>>(),
        ))
    }

    fn lookup(&self, query: CommandQuery, index: i32, len: usize) -> i32 {
        let Some(word) = self.0.get(index as usize) else {
            return -1;
        };
        match query {
            CommandQuery::Keyword => KEYWORDS.contains(&word.as_str()),
            CommandQuery::Flag => FLAGS.contains(&word.as_str()),
            CommandQuery::Value => VALUE.contains(&word.as_str()),
            CommandQuery::Name | CommandQuery::Glued => VALUE
                .iter()
                .any(|name| name.len() == len && word.starts_with(name)),
            CommandQuery::Verb => VERBS.contains(&word.as_str()),
            CommandQuery::Word => return -1,
        }
        .into()
    }
}
pub(super) fn judge(words: &[String]) -> Result<Option<(&str, Vec<u16>)>> {
    let (action, i) =
        judge_inputs::judge_command(&Words(words), words.len().try_into().map_err(|_| INVALID)?);
    if action == Dispatch::Ignore {
        return Ok(None);
    }
    let verb = words.get(i as usize).ok_or(INVALID)?.as_str();
    let decision: Option<(&str, String)> = match action {
        Dispatch::UnknownOption => Some((
            "(global options)",
            format!("option '{verb}' is not in the closed global option table (fail-closed)"),
        )),
        Dispatch::DynamicVerb => Some((verb, "verb of unknown provenance (fail-closed)".into())),
        Dispatch::Managed => return Ok(reason(verb, &words[i as usize + 1..]).map(|r| (verb, r))),
        _ => return Err(INVALID.into()),
    };
    Ok(decision.map(|(verb, msg)| (verb, msg.encode_utf16().collect())))
}

#[derive(Clone, Copy, PartialEq)]
enum Arity {
    Flag,
    Required,
    OptionalAttached,
}
use Arity::*;

struct Model {
    long: &'static [(&'static str, Arity, bool)],
    short: &'static [(char, Arity)],
    numeric: bool,
    unknown_flag: bool,
}

enum OptionError {
    Message(String),
    Short(u16),
}

impl From<String> for OptionError {
    fn from(s: String) -> Self {
        Self::Message(s)
    }
}

impl Model {
    fn resolve(&self, name: &str) -> Result<Option<(&'static str, Arity, bool)>> {
        for &(key, a, _) in self.long {
            if key == name {
                return Ok(Some((key, a, false)));
            }
        }
        if let Some(n) = name.strip_prefix("no-") {
            for &(key, a, neg) in self.long {
                if key == n && neg {
                    return Ok(Some((key, a, true)));
                }
            }
        }
        let mut candidate = None;
        for &(key, a, neg) in self.long {
            for flip in [false, true] {
                let hit = if flip {
                    neg && format!("no-{key}").starts_with(name)
                } else {
                    key.starts_with(name)
                };
                if hit && candidate.replace((key, a, flip)).is_some() {
                    return Err(format!("option '--{name}' is an ambiguous abbreviation"));
                }
            }
        }
        Ok(candidate)
    }

    fn parse<'a>(&self, tokens: &'a [String]) -> std::result::Result<Parsed<'a>, OptionError> {
        let mut p = Parsed::default();
        let mut iter = tokens.iter().map(String::as_str);
        while let Some(token) = iter.next() {
            if token == "--" {
                p.before = p.args.len();
                p.args.extend(iter);
                return Ok(p);
            }
            if let Some(body) = token.strip_prefix("--") {
                let (name, mut arg) = body
                    .split_once('=')
                    .map_or((body, None), |(k, v)| (k, Some(v)));
                let Some((key, arity, negated)) = self.resolve(name)? else {
                    if !self.unknown_flag {
                        return Err(
                            format!("option '--{name}' is not in git's option table").into()
                        );
                    }
                    p.flags.push((format!("--{name}"), arg));
                    continue;
                };
                let option = if negated {
                    format!("--no-{key}")
                } else {
                    format!("--{key}")
                };
                if (negated || arity == Flag) && arg.is_some() {
                    return Err(format!("option '{option}' takes no value").into());
                }
                if !negated && arity == Required && arg.is_none() {
                    arg = Some(
                        iter.next()
                            .ok_or_else(|| format!("option '{option}' is missing its value"))?,
                    );
                }
                p.flags.push((option, arg));
            } else if let Some(short) = token.strip_prefix('-').filter(|s| !s.is_empty()) {
                if self.numeric && short.as_bytes()[0].is_ascii_digit() {
                    p.flags.push(("-NUM".into(), Some(short)));
                    continue;
                }
                for (start, key) in short.char_indices() {
                    let Some(&(_, arity)) = self.short.iter().find(|(k, _)| *k == key) else {
                        if !self.unknown_flag {
                            return Err(OptionError::Short(key.encode_utf16(&mut [0; 2])[0]));
                        }
                        p.flags.push((format!("-{key}"), None));
                        continue;
                    };
                    if arity == Flag {
                        p.flags.push((format!("-{key}"), None));
                        continue;
                    }
                    let rest = &short[start + key.len_utf8()..];
                    let value = if !rest.is_empty() {
                        Some(rest)
                    } else if arity == Required {
                        Some(
                            iter.next()
                                .ok_or_else(|| format!("option '-{key}' is missing its value"))?,
                        )
                    } else {
                        None
                    };
                    p.flags.push((format!("-{key}"), value));
                    break;
                }
            } else {
                p.args.push(token);
            }
        }
        p.before = p.args.len();
        Ok(p)
    }
}

#[derive(Default)]
struct Parsed<'a> {
    flags: Vec<(String, Option<&'a str>)>,
    args: Vec<&'a str>,
    before: usize,
}
impl Parsed<'_> {
    fn has(&self, key: &str) -> bool {
        self.flags.iter().any(|(name, _)| name == key)
    }
    fn effective(&self, key: &str, short: Option<&str>) -> bool {
        let undo = format!("--no-{}", &key[2..]);
        let mut active = false;
        for (option, _) in &self.flags {
            if option == key || short == Some(option.as_str()) {
                active = true;
            } else if option == &undo {
                active = false;
            }
        }
        active
    }
}

fn reason(verb: &str, words: &[String]) -> Option<Vec<u16>> {
    let (model, words) = match verb {
        "show" => (SHOW, words),
        "cat-file" => (CAT_FILE, words),
        "archive" => (ARCHIVE, words),
        "worktree" if words.first().is_some_and(|s| s == "add") => (WORKTREE, &words[1..]),
        "checkout" => (CHECKOUT, words),
        "restore" => (RESTORE, words),
        "read-tree" => (READ_TREE, words),
        "checkout-index" => {
            return Some(
                "materializes index contents whose provenance is not a revision (fail-closed)"
                    .encode_utf16()
                    .collect(),
            );
        }
        _ => return None,
    };
    let p = match model.parse(words) {
        Ok(p) => p,
        Err(e) => {
            let mut msg = Vec::new();
            if verb == "worktree" {
                msg.extend("add ".encode_utf16());
            }
            match e {
                OptionError::Message(s) => msg.extend(s.encode_utf16()),
                // The CLR reports one char, even for a supplementary short option.
                OptionError::Short(unit) => {
                    msg.extend("option '-".encode_utf16());
                    msg.push(unit);
                    msg.extend("' is not in git's option table".encode_utf16());
                }
            }
            msg.extend(" (fail-closed)".encode_utf16());
            return Some(msg);
        }
    };
    operand(verb, p).map(|s| s.encode_utf16().collect())
}

fn revision_path(s: &str) -> Option<String> {
    let (revision, path) = s.split_once(':').map_or((s, false), |(r, _)| (r, true));
    if revision.contains('$') {
        Some(format!(
            "operand '{s}' names a revision of unknown provenance (fail-closed)"
        ))
    } else if !path || revision == "HEAD" {
        None
    } else if revision.is_empty() {
        Some(format!(
            "operand '{s}' reads index contents whose provenance is not a revision (fail-closed)"
        ))
    } else {
        Some(format!(
            "operand '{s}' materializes another revision's file"
        ))
    }
}

fn operand(verb: &str, p: Parsed<'_>) -> Option<String> {
    let args = &p.args;
    match verb {
        "show" => args[..p.before].iter().find_map(|s| revision_path(s)),
        "cat-file" => cat_file(&p),
        "archive" if p.effective("--list", Some("-l")) => None,
        "archive" if p.effective("--remote", None) => {
            Some("--remote archives another repository's tree (fail-closed)".into())
        }
        "archive" => match args.first() {
            None => Some("without an explicit HEAD tree-ish is fail-closed".into()),
            Some(&"HEAD") => None,
            Some(s) => Some(format!("'{s}' materializes another revision's tree")),
        },
        "worktree" => args
            .get(1)
            .filter(|s| **s != "HEAD")
            .map(|s| format!("add commit-ish '{s}' materializes another revision's tree")),
        "checkout" if p.before != 0 && args[0] != "HEAD" => {
            Some(format!("'{}' materializes another revision", args[0]))
        }
        "restore" => {
            let mut source = None;
            for (name, value) in p.flags {
                match name.as_str() {
                    "--source" | "-s" => source = value,
                    "--no-source" => source = None,
                    _ => (),
                }
            }
            source
                .filter(|s| *s != "HEAD")
                .map(|s| format!("--source '{s}' materializes another revision's files"))
        }
        "read-tree" if p.effective("--empty", None) => None,
        "read-tree" if args.is_empty() => Some("without a tree-ish is fail-closed".into()),
        "read-tree" => args
            .iter()
            .find(|s| !matches!(**s, "HEAD" | "HEAD^{tree}"))
            .map(|s| format!("tree-ish '{s}' materializes another revision into the index")),
        _ => None,
    }
}

fn cat_file(p: &Parsed<'_>) -> Option<String> {
    if p.flags.iter().any(|(name, _)| name.starts_with("--batch")) {
        return Some("--batch reads objects of unknown provenance (fail-closed)".into());
    }
    let mut operands = p.args.as_slice();
    if !(p.has("-p") || p.has("--textconv") || p.has("--filters")) {
        if p.has("-e") || p.has("-t") || p.has("-s") {
            return None;
        }
        if operands.len() < 2 || !matches!(operands[0], "blob" | "tree" | "commit" | "tag") {
            return Some("without a recognized mode is fail-closed".into());
        }
        operands = &operands[1..];
    }
    if operands.is_empty() {
        return Some("content mode without an operand is fail-closed".into());
    }
    operands
        .iter()
        .find(|s| {
            !(matches!(**s, "HEAD" | "HEAD^{tree}" | "HEAD^{commit}")
                || s.starts_with("HEAD:") && s.len() > 5)
        })
        .map(|s| format!("operand '{s}' materializes an object of another revision"))
}
