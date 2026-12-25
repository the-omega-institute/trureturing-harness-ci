//! Lake uses ParseStrict with a source name. The inventory profile uses
//! TomlSerializer directly, with its own diagnostics and key assignment.
use super::boundary::LAKE;
use toml_edit::{Document, TableLike, TomlError};

fn at(name: &str, before: &str) -> String {
    let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    format!("{name}({line},{column}) : error : ")
}

fn token(tail: &str, profile: bool) -> &str {
    if tail.is_empty() {
        return if profile { "Eof" } else { "<eof>" };
    }
    if tail.starts_with(['\r', '\n']) {
        return "␤";
    }
    if tail.starts_with("]]") {
        return "]]";
    }
    let n = tail
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        .count();
    &tail[..if n == 0 {
        tail.chars().next().map_or(0, char::len_utf8)
    } else {
        n
    }]
}

fn header(name: &str, text: &str, start: usize, empty: bool) -> String {
    let profile = name.is_empty();
    let double = text[..start]
        .rsplit('\n')
        .next()
        .unwrap_or("")
        .trim_start()
        .starts_with("[[");
    let (expected, kind) = if double {
        ("]]", "closebracketdouble")
    } else {
        ("]", "closebracket")
    };
    let mut pos = start;
    if double && text[..pos].ends_with(']') {
        pos -= 1
    }
    let mut prefix = at(name, &text[..pos]);
    let mut found = token(&text[pos..], profile);
    if profile {
        return if empty {
            format!("{prefix}Unexpected token `{found}` while parsing a key.")
        } else {
            format!("{prefix}Expected `{expected}` but was `{found}`.")
        };
    }
    let mut result = String::new();
    if empty {
        result.push_str(&format!(
            "{prefix}Unexpected token `{found}` for a base key\n"
        ));
        if pos == text.len() {
            prefix = at(name, "");
        } else {
            pos += if found == "␤" { 1 } else { found.len() };
            prefix = at(name, &text[..pos]);
            found = token(&text[pos..], false);
        }
    }
    let actual = match found {
        "<eof>" => "eof",
        "␤" => "newline",
        "]" => "closebracket",
        "]]" => "closebracketdouble",
        _ => "basickey",
    };
    result.push_str(&format!("{prefix}Unexpected token found `{found}` (token: `{actual}`) while expecting `{expected}` (token: `{kind}`)\n"));
    // A newline consumed in place of the close token exposes the next
    // assignment to the strict parser's end-of-statement check.
    if let Some(rest) = text[pos..].strip_prefix('\n')
        && let Some((key, value)) = rest.split_once('=')
        && key == token(rest, false)
        && !key.is_empty()
        && value.starts_with(['"', '\''])
        && !value.contains('\n')
        && Document::parse(rest).is_ok()
    {
        let row = at(name, &text[..pos + 1]);
        let eq = at(name, &text[..pos + 1 + key.len()]);
        let end = at(name, text);
        result.push_str(&format!("{row}Unexpected token found `{key}` (token: `basickey`) while expecting token `newline`\n{eq}Unexpected token [=] found\n{end}Expecting `=` after a key instead of <eof>\n"));
    }
    result
}

fn diagnostic(name: &str, text: &str, error: TomlError) -> String {
    let profile = name.is_empty();
    let start = text.floor_char_boundary(error.span().map_or(text.len(), |s| s.start));
    let before = &text[..start];
    let prefix = at(name, before);
    let found = token(&text[start..], profile);
    let msg = error.message();
    let empty_key = msg.starts_with("unquoted keys cannot be empty");
    if msg.starts_with("unclosed table")
        || msg.starts_with("unclosed array table")
        || empty_key && before.trim_end().ends_with('[')
    {
        return header(name, text, start, empty_key);
    }
    if profile {
        for (error, what) in [
            ("unclosed array", "array"),
            ("unclosed inline table", "inline table"),
        ] {
            if msg.starts_with(error) {
                return format!("{prefix}Unexpected end-of-file while parsing {what}.");
            }
        }
    } else {
        let shared = crate::source_entry::manifest::toml_syntax(name, text, error.clone());
        if shared.starts_with(name) {
            return shared;
        }
    }
    if msg.starts_with("invalid basic string") || msg.starts_with("invalid literal string") {
        let place = if let Some((left, _)) = before.rsplit_once('\n').filter(|(_, s)| s.is_empty())
        {
            at(name, left)
        } else if start == text.len() {
            at(
                name,
                &before[..before.char_indices().next_back().map_or(0, |(i, _)| i)],
            )
        } else {
            prefix
        };
        let mut s = String::new();
        if text[start..].starts_with(['\n', '\r']) || before.ends_with('\n') {
            s.push_str(&format!("{place}Invalid newline in a string\n"));
        }
        s.push_str(&format!(
            "{place}Invalid End-Of-File found on string literal\n"
        ));
        return s;
    }
    if msg.starts_with("key with no value") || msg.starts_with("invalid unquoted key") {
        let line = before.rsplit('\n').next().unwrap_or("").trim_start();
        if line.starts_with(|c: char| {
            !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | '"' | '\'')
        }) {
            let begin = at(name, &before[..before.len() - line.len()]);
            let first = token(line, profile);
            return if profile {
                format!("{begin}Unexpected token `{first}` while parsing TOML document.")
            } else {
                format!("{begin}Unexpected token [{first}] found\n")
            };
        }
        return if profile {
            format!("{prefix}Expected `=` after key but was `{found}`.")
        } else {
            format!("{prefix}Expecting `=` after a key instead of {found}\n")
        };
    }
    if let Some(span) = error.span()
        && let Some(raw) = text.get(span)
        && let Some((first, next)) = raw.split_once(char::is_whitespace)
        && !next.trim_start().is_empty()
        && Document::parse(format!("value={first}").as_str()).is_ok()
    {
        let next = next.trim_start();
        let prefix = at(name, &text[..start + raw.len() - next.len()]);
        let item = token(next, profile);
        let kind = match item {
            "true" | "false" => item,
            _ if item.parse::<i64>().is_ok() => "integer",
            _ => "basickey",
        };
        return if profile {
            format!("{prefix}Expected end-of-line after value but was `{item}`.")
        } else {
            format!(
                "{prefix}Unexpected token found `{item}` (token: `{kind}`) while expecting token `newline`\n"
            )
        };
    }
    if profile {
        if matches!(found, "Eof" | "␤") {
            format!("{prefix}Missing value after `=`.")
        } else {
            format!("{prefix}Unexpected token `{found}` while parsing a value.")
        }
    } else if found == "␤" {
        format!("{prefix}Unexpected token end-of-line found while expecting a value\n")
    } else {
        format!("{prefix}Unexpected token `{found}` for a value\n")
    }
}

pub(super) fn lake(text: &str, error: TomlError) -> String {
    diagnostic(LAKE, text, error)
}

// Keep the last assignment when the non-strict profile contains a repeated
// key. Match replacements by parser span so user keys cannot alias them.
pub(super) fn version(profile: &str, tool: &str) -> Result<Option<String>, String> {
    let mut input = std::borrow::Cow::Borrowed(profile);
    let mut aliases = std::collections::HashMap::new();
    let doc = loop {
        match Document::parse(input.as_ref()) {
            Ok(doc) => break doc,
            Err(error) => {
                if error.message().contains("duplicate key")
                    && let Some(span) = error.span()
                    && let Some(key) = input
                        .get(span.clone())
                        .and_then(|s| s.parse::<toml_edit::Key>().ok())
                    && !aliases.contains_key(&span.start)
                {
                    let mut replacement = format!("__duplicate_at_{}", span.start);
                    while input.contains(&replacement) {
                        replacement.push('_')
                    }
                    aliases.insert(span.start, key.get().to_owned());
                    input.to_mut().replace_range(span, &replacement);
                } else {
                    return Err(diagnostic("", &input, error));
                }
            }
        }
    };
    fn select(
        table: &dyn TableLike,
        aliases: &std::collections::HashMap<usize, String>,
        path: &[&str],
        selected: &mut Option<String>,
    ) {
        let Some((key, remaining)) = path.split_first() else {
            return;
        };
        for (k, v) in table.iter() {
            let name = table
                .key(k)
                .and_then(|x| x.span())
                .and_then(|s| aliases.get(&s.start))
                .map_or(k, String::as_str);
            if name != *key {
                continue;
            }
            if remaining.is_empty() {
                *selected = v.as_str().map(str::to_owned);
            } else if let Some(child) = v.as_table_like() {
                select(child, aliases, remaining, selected);
            } else {
                *selected = None;
            }
        }
    }
    let mut selected = None;
    select(
        doc.as_table(),
        &aliases,
        &["tools", tool, "version"],
        &mut selected,
    );
    Ok(selected)
}
