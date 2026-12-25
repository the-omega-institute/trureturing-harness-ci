//! Local SL-015 FormulaValidation edge. Read the entire material selection
//! before walking any JSON. Invalid registration is one finding at its source.
use super::{CheckedScope, Finding, Result};
use crate::{
    gid::semantic_path,
    policy::formula::{self, Action, Shape, Token},
    source_entry::{
        materials::{self, Failure},
        process, rules,
    },
};
use regex::Regex;
use std::{collections::HashSet, path::Path, sync::LazyLock};

#[cfg(test)]
mod tests;

impl CheckedScope {
    pub fn formula_findings(&self, managed: &Path) -> Result<Vec<Finding>> {
        let snapshot = &self.inputs.current;
        let files = match materials::formula_inputs(snapshot, managed) {
            Ok(files) => files,
            Err(Failure::Invalid(message)) => {
                return Ok(vec![Finding::new(
                    materials::registry(snapshot),
                    &message,
                    None,
                )]);
            }
            Err(Failure::Infrastructure(message)) => return Err(message),
        };
        let mut rows = Vec::new();
        for (path, bytes) in files {
            if semantic_path::historical(&path) != 0
                || !rules::valid_path(&path, &self.policy)?
                || !path.ends_with(".json")
            {
                continue;
            }
            let text = process::strict(&bytes)?.trim_start_matches('\u{feff}');
            match materials::formula_document(text) {
                Ok(raw) => walk(raw.get().as_bytes(), &path, &mut rows)?,
                Err(message) => rows.push(Finding::new(
                    &path,
                    &format!("invalid JSON: {message}"),
                    None,
                )),
            }
        }
        Ok(rows)
    }
}

// TryGetProperty compares the supplied name without converting unrelated
// property names to strings. Duplicate matches use the final value.
fn last<'a>(fields: &[(&[u8], &'a [u8])], name: &str) -> Result<Option<&'a [u8]>> {
    for &(key, value) in fields.iter().rev() {
        let raw = &key[1..key.len() - 1];
        if raw == name.as_bytes() {
            return Ok(Some(value));
        }
        // An escaped key can only match when its literal prefix matches
        // and there is space for the first decoded byte in the sought key.
        if raw.len() > name.len()
            && let Some(i) = raw.iter().position(|&b| b == b'\\')
            && i < name.len()
            && name.as_bytes().starts_with(&raw[..i])
            && materials::document_string(key)?.as_deref() == Some(name)
        {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

fn walk(raw: &[u8], path: &str, rows: &mut Vec<Finding>) -> Result<()> {
    match raw.first() {
        Some(b'{') => {
            let members = materials::document_members(raw)?;
            let value = last(&members, "formula")?.unwrap_or(b"null");
            let string = value.starts_with(b"\"");
            let refs = if string {
                last(&members, "refs")?
            } else {
                None
            };
            match formula::shape(
                value == b"null",
                string,
                refs.is_some_and(|v| v.starts_with(b"{")),
            ) {
                Shape::Omit => (),
                Shape::Invalid => rows.push(Finding::new(
                    path,
                    "formula and refs must be string/object",
                    None,
                )),
                Shape::Check => {
                    let source = materials::document_string(value)?.unwrap_or_default();
                    let mut names = HashSet::new();
                    for (key, _) in materials::document_members(refs.expect("checked object"))? {
                        names.insert(materials::document_string(key)?.expect("property name"));
                    }
                    if let Err(message) = validate(&source, &names) {
                        rows.push(Finding::new(path, &message, None));
                    }
                }
            }
            // Enumeration, unlike lookup, descends through every duplicate.
            for (_, child) in members {
                walk(child, path, rows)?;
            }
        }
        Some(b'[') => {
            for child in materials::document_array(raw)? {
                walk(child, path, rows)?;
            }
        }
        _ => (),
    }
    Ok(())
}

// Lex the entire trimmed source before checking a reference or a factor.
fn validate(source: &str, names: &HashSet<String>) -> Result<()> {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A\s*([0-9]+(?:\.[0-9]+)?|[A-Za-z][A-Za-z0-9_.]*|.)").unwrap()
    });
    let mut tail = source.trim();
    if !formula::ascii(tail.as_bytes()) {
        return Err("formula must be ASCII".into());
    }
    let mut tokens = Vec::new();
    while !tail.is_empty() {
        let item = TOKEN
            .captures(tail)
            .and_then(|c| c.get(1))
            .ok_or("formula tokenization failed")?;
        let token = item.as_str();
        if !token.as_bytes()[0].is_ascii_alphanumeric()
            && !matches!(token, "+" | "-" | "*" | "/" | "(" | ")")
        {
            return Err(format!("illegal formula character '{token}'"));
        }
        tokens.push(token);
        tail = &tail[item.end()..];
    }
    // The grammar computes no arithmetic result. Both binary precedence
    // levels require the same next factor. Preserve the kind of each opener.
    let mut frames = Vec::new();
    let mut factor = true;
    let mut tokens = tokens.into_iter().peekable();
    loop {
        let s = tokens.next().unwrap_or("");
        let token = match s {
            "" => Token::End,
            "+" | "-" => Token::Sign,
            "*" | "/" => Token::Product,
            "(" => Token::Left,
            ")" => Token::Right,
            "sqrt" => Token::Sqrt,
            _ if s.as_bytes()[0].is_ascii_digit() => Token::Number,
            _ => Token::Name,
        };
        let bound = factor && matches!(token, Token::Name) && names.contains(s);
        match formula::step(
            factor,
            token,
            bound,
            tokens.peek() == Some(&"("),
            frames.last().copied(),
        ) {
            Action::Prefix | Action::Infix => factor = true,
            Action::Value => factor = false,
            Action::Group => frames.push(false),
            Action::Function => {
                tokens.next();
                frames.push(true);
            }
            Action::Close => {
                frames.pop();
            }
            Action::Done => return Ok(()),
            Action::Factor => return Err("expected formula factor".into()),
            Action::Unbound => return Err(format!("unbound formula ref {s}")),
            Action::NeedLeft => return Err("sqrt requires parentheses".into()),
            Action::NeedRight => return Err("missing closing parenthesis".into()),
            Action::NeedSqrtRight => return Err("sqrt is missing a closing parenthesis".into()),
            Action::Trailing => return Err("trailing formula tokens".into()),
        }
    }
}
