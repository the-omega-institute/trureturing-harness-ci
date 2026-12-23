//! The source view only records the last kind of each authored declaration.
//! It never expands a macro or runs the candidate's Lean code.
use super::{Result, wire::plain};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};
use unicode_general_category::{GeneralCategory as C, get_general_category};

fn ident(c: char) -> bool {
    matches!(c, '_' | '\'' | '!' | '?')
        || matches!(
            get_general_category(c),
            C::UppercaseLetter
                | C::LowercaseLetter
                | C::TitlecaseLetter
                | C::ModifierLetter
                | C::OtherLetter
                | C::DecimalNumber
                | C::NonspacingMark
                | C::SpacingMark
                | C::LetterNumber
                | C::OtherNumber
        )
}
fn starts(s: &str) -> bool {
    s.starts_with('«') || s.starts_with(ident)
}

fn token(s: &str) -> Result<&str> {
    let mut rest = s;
    loop {
        rest = if let Some(t) = rest.strip_prefix('«') {
            t.split_once('»')
                .ok_or("unterminated Lean escaped identifier")?
                .1
        } else {
            rest.trim_start_matches(ident)
        };
        let Some(next) = rest.strip_prefix('.').filter(|v| starts(v)) else {
            break;
        };
        rest = next;
    }
    Ok(&s[..s.len() - rest.len()])
}

fn bump(s: &str) -> &str {
    s.chars().next().map_or("", |c| &s[c.len_utf8()..])
}

// Strings may contain interpolations whose contents contain strings. Keep
// these scopes separate from the top-level declaration bracket counter.
enum Scope {
    String(bool),
    Interpolation(usize),
}
fn tokens(mut s: &str) -> Result<Vec<&str>> {
    let mut scopes = Vec::new();
    let mut out = Vec::new();
    while let Some(c) = s.chars().next() {
        if let Some(Scope::String(interpolated)) = scopes.last() {
            s = bump(s);
            match c {
                '"' => {
                    scopes.pop();
                }
                '\\' => s = bump(s),
                '{' if *interpolated => scopes.push(Scope::Interpolation(1)),
                _ => (),
            }
            continue;
        }
        if c.is_whitespace() {
            s = bump(s);
            continue;
        }
        if s.starts_with("--") {
            s = s.split_once('\n').map_or("", |(_, rest)| rest);
            continue;
        }
        if let Some(after) = s.strip_prefix("/-") {
            s = after;
            let mut n = 1;
            while n > 0 {
                if let Some(t) = s.strip_prefix("/-") {
                    s = t;
                    n += 1;
                } else if let Some(t) = s.strip_prefix("-/") {
                    s = t;
                    n -= 1;
                } else if s.is_empty() {
                    return Err("unterminated Lean comment in declaration-name source".into());
                } else {
                    s = bump(s);
                }
            }
            continue;
        }
        if let Some(t) = s.strip_prefix('r') {
            let end = t.trim_start_matches('#');
            if let Some(body) = end.strip_prefix('"') {
                let close = format!("\"{}", &t[..t.len() - end.len()]);
                s = body
                    .split_once(&close)
                    .ok_or("unterminated Lean raw string in declaration-name source")?
                    .1;
                continue;
            }
        }
        let end = s.trim_start_matches(ident);
        if let Some(rest) = end.strip_prefix('"')
            && s[..s.len() - end.len()].ends_with('!')
        {
            scopes.push(Scope::String(true));
            s = rest;
            continue;
        }
        if c == '"' {
            s = bump(s);
            scopes.push(Scope::String(false));
            continue;
        }
        if c == '\'' && !s[1..].is_empty() {
            let after = bump(&s[1..]);
            if let Some(rest) = after.strip_prefix('\'') {
                s = rest;
                continue;
            }
            if s[1..].starts_with('\\')
                && let Some((_, rest)) = bump(after).split_once('\'')
            {
                s = rest;
                continue;
            }
        }
        if let Some(Scope::Interpolation(depth)) = scopes.last_mut() {
            if c == '{' {
                *depth += 1;
            }
            if c == '}' {
                *depth -= 1;
            }
            if *depth == 0 {
                scopes.pop();
            }
            s = if ident(c) { end } else { bump(s) };
        } else {
            let part = if starts(s) {
                token(s)?
            } else {
                &s[..c.len_utf8()]
            };
            out.push(part);
            s = &s[part.len()..];
        }
    }
    match scopes.last() {
        Some(Scope::Interpolation(_)) => {
            Err("unterminated Lean interpolation in declaration-name source".into())
        }
        Some(Scope::String(_)) => Err("unterminated Lean string in declaration-name source".into()),
        None => Ok(out),
    }
}

fn qualify(prefix: &str, name: &str) -> String {
    static QUOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new("«([^»]*)»").unwrap());
    let qualified = if let Some(rest) = name.strip_prefix("_root_.") {
        rest.to_owned()
    } else if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}.{name}")
    };
    QUOTE
        .replace_all(&qualified, |m: &regex::Captures<'_>| {
            if plain(&m[1]) {
                m[1].to_owned()
            } else {
                m[0].to_owned()
            }
        })
        .into_owned()
}

pub(super) fn public(source: &str) -> Result<HashMap<String, bool>> {
    let input = tokens(source)?;
    let mut names = HashMap::new();
    let mut prefix = String::new();
    let mut scopes = Vec::new();
    let mut depth = 0i64;
    let mut i = 0;
    while i < input.len() {
        let curr = input[i];
        let next = input.get(i + 1).copied();
        match curr {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ if depth != 0 => (),
            "namespace" if next.is_some() => {
                scopes.push(prefix.clone());
                i += 1;
                prefix = qualify(&prefix, input[i]);
            }
            "section" | "mutual" => scopes.push(prefix.clone()),
            "end" => {
                if let Some(p) = scopes.pop() {
                    prefix = p;
                }
            }
            "theorem" | "lemma" | "def" | "instance" | "abbrev" | "structure"
                if next.is_some_and(starts) =>
            {
                let private = input[..i]
                    .iter()
                    .rev()
                    .copied()
                    .take_while(|t| {
                        matches!(
                            *t,
                            "private" | "protected" | "noncomputable" | "unsafe" | "partial"
                        )
                    })
                    .any(|t| t == "private");
                i += 1;
                names.insert(
                    qualify(&prefix, input[i]),
                    !private && matches!(curr, "theorem" | "lemma"),
                );
            }
            _ => (),
        }
        i += 1;
    }
    Ok(names)
}
