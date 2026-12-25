//! The issued walker asks about one node or one enumeration at a time.
//! Map passes keep their own cursor while a child or command is visited.
use super::{Result, SUFFIX, shell};
use crate::{
    finding_order::judge_inputs::walk_yaml,
    policy::judge_inputs::{YamlStep, yaml_key},
    source_entry::manifest::yaml::{Node, actions::Stream},
};
use regex::Regex;
use std::collections::HashSet;
const INVALID: &str = "invalid native judge YAML traversal";
const LIMIT: usize = 64;

fn protected(reference: &str) -> Result<bool> {
    // CLR \b tests one UTF-16 code unit at a time. A supplementary
    // character begins with a non-word high surrogate.
    let pattern = Regex::new(
        r#"base_ref|pull_request(?:\.base(?:\z|[^\p{L}\p{Mn}\p{Nd}\p{Pc}\u200c\u200d]|[\x{10000}-\x{10ffff}])|\s*\[\s*["']base["']\s*\])"#,
    ).map_err(|e| e.to_string())?;
    Ok(pattern.is_match(reference))
}

enum Cursor<'a> {
    Pairs(std::slice::Iter<'a, (usize, usize)>, Option<(usize, usize)>),
    Items(std::slice::Iter<'a, usize>),
}
fn pair(stack: &[Cursor<'_>]) -> Result<(usize, usize)> {
    let Some(Cursor::Pairs(_, Some(pair))) = stack.last() else {
        return Err(INVALID.into());
    };
    Ok(*pair)
}

pub(super) fn scan(text: &str, messages: &mut Vec<Vec<u16>>) -> Result<()> {
    let stream = match Stream::parse(text) {
        Ok(s) => s,
        Err((line, error)) => {
            let error = error.trim();
            let message = format!(
                "line {line}: YAML on the judge surface does not parse ({error}) — fail-closed{SUFFIX}"
            );
            messages.push(message.encode_utf16().collect());
            return Ok(());
        }
    };
    let mut roots = stream.roots.iter();
    let mut visited = HashSet::new();
    let mut stack = Vec::new();
    let mut node = 0;
    let mut with = None;
    let mut failure = None;
    let mut respond = |step: YamlStep, offset: i32| -> Result<i32> {
        use YamlStep::*;
        match step {
            Root => {
                let Some(&id) = roots.next() else {
                    return Ok(0);
                };
                node = id;
                return Ok(2);
            }
            Deep => messages.push(
                format!(
                    "line {}: YAML nesting deeper than {LIMIT} levels is fail-closed{SUFFIX}",
                    stream.line(node)
                )
                .encode_utf16()
                .collect(),
            ),
            First => return Ok(visited.insert(node).into()),
            Kind => {
                return Ok(match stream.nodes[node] {
                    Node::Map(_) => 1,
                    Node::Sequence(_) => 2,
                    Node::Scalar(_) => 0,
                });
            }
            OpenJob | OpenMap => {
                if step == OpenJob {
                    with = None;
                }
                let Node::Map(items) = &stream.nodes[node] else {
                    return Err(INVALID.into());
                };
                stack.push(Cursor::Pairs(items.iter(), None));
            }
            JobKey | CommandKey | Pair => {
                let Some(Cursor::Pairs(items, current)) = stack.last_mut() else {
                    return Err(INVALID.into());
                };
                *current = items.next().copied();
                let Some((key, _)) = *current else {
                    return Ok(0);
                };
                let name = match &stream.nodes[key] {
                    Node::Scalar(s) => s.as_str(),
                    _ => "",
                };
                return Ok(yaml_key(&name.encode_utf16().collect::<Vec<_>>()));
            }
            SaveWith => with = Some(pair(&stack)?.1),
            OpenWith => {
                let Some(Node::Map(items)) = with.map(|id| &stream.nodes[id]) else {
                    return Ok(0);
                };
                stack.push(Cursor::Pairs(items.iter(), None));
                return Ok(1);
            }
            CloseJob | CloseWith | Close => {
                stack.pop().ok_or(INVALID)?;
            }
            Key => node = pair(&stack)?.0,
            Value => node = pair(&stack)?.1,
            OpenSequence => {
                let Node::Sequence(items) = &stream.nodes[node] else {
                    return Err(INVALID.into());
                };
                stack.push(Cursor::Items(items.iter()));
            }
            Item => {
                let Some(Cursor::Items(items)) = stack.last_mut() else {
                    return Err(INVALID.into());
                };
                let Some(&id) = items.next() else {
                    return Ok(0);
                };
                node = id;
                return Ok(1);
            }
            RunScalar | CommandScalar | RefScalar => {
                return Ok(matches!(stream.nodes[pair(&stack)?.1], Node::Scalar(_)).into());
            }
            BadRun | BadCommand => {
                let key = if step == BadRun {
                    "run"
                } else {
                    "with.command"
                };
                messages.push(
                    format!(
                        "line {}: a `{key}:` whose value is not a scalar is fail-closed{SUFFIX}",
                        stream.line(pair(&stack)?.1)
                    )
                    .encode_utf16()
                    .collect(),
                );
            }
            Pattern | BadRef | Style | Shell => {
                let id = pair(&stack)?.1;
                let Node::Scalar(s) = &stream.nodes[id] else {
                    return Err(INVALID.into());
                };
                match step {
                    Pattern => return Ok(protected(s)?.into()),
                    BadRef => {
                        let line = stream.line(id);
                        let message = format!(
                            "line {line}: a `ref:` naming the protected base '{s}' is not allowed on the judge surface{SUFFIX}"
                        );
                        messages.push(message.encode_utf16().collect());
                    }
                    Style => return Ok(stream.style(id)),
                    _ => shell::scan(s, stream.line(id) + offset as usize, messages)?,
                }
            }
            _ => return Err("invalid native judge YAML query".into()),
        }
        Ok(0)
    };
    let status = walk_yaml(LIMIT, |step, offset| {
        respond(step, offset).unwrap_or_else(|e| {
            failure = Some(e);
            -1
        })
    });
    if let Some(e) = failure {
        return Err(e);
    }
    if status != 0 || !stack.is_empty() {
        return Err(INVALID.into());
    }
    Ok(())
}
