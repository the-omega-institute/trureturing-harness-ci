pub(super) fn at(text: &str, offset: usize) -> String {
    let prefix = &text[..offset];
    let row = prefix.matches('\n').count() + 1;
    let col = prefix
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    format!("({row},{col}) : error : ")
}

pub(super) fn extension(name: &str) -> String {
    format!("Cannot extend inline table '{name}' with a non-inline table definition.")
}

fn bare(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

fn token(s: &str) -> &str {
    match s.chars().next() {
        None => "Eof",
        Some('\n' | '\r') => "␤",
        Some(c) if bare(c) => s.split(|c| !bare(c)).next().unwrap_or_default(),
        Some(c) => &s[..c.len_utf8()],
    }
}

pub(super) fn error(text: &str, error: &toml_edit::TomlError) -> String {
    let msg = error.message();
    let start = error.span().map_or(text.len(), |r| r.start);
    let rest = &text[start..];
    let pos = at(text, start);
    let next = token(rest);
    if msg.contains("cannot extend value of type inline table")
        && let Some(span) = error.span()
        && let Ok(name) = text[span].parse::<toml_edit::Key>()
    {
        return extension(name.get());
    }
    if msg.starts_with("unclosed table") {
        return format!("{pos}Expected `]` but was `{next}`.");
    }
    if msg.starts_with("unclosed array") || msg.starts_with("unclosed inline table") {
        let kind = if msg.contains("array") {
            "array"
        } else {
            "inline table"
        };
        return format!(
            "{}Unexpected end-of-file while parsing {kind}.",
            at(text, text.len())
        );
    }
    if msg.starts_with("unquoted keys") {
        return format!("{pos}Unexpected token `{next}` while parsing a key.");
    }
    if (msg.starts_with("invalid basic string") || msg.starts_with("invalid literal string"))
        && (rest.is_empty() || rest.starts_with(['\n', '\r']))
    {
        let p = if rest.is_empty() {
            at(text, text.char_indices().next_back().map_or(0, |(i, _)| i))
        } else {
            pos
        };
        let mut result = String::new();
        if !rest.is_empty() {
            result.push_str(&format!("{p}Invalid newline in a string\n"));
        }
        return result + &format!("{p}Invalid End-Of-File found on string literal\n");
    }
    if msg.contains("may only go between digits")
        && rest.starts_with('_')
        && rest[1..].trim().is_empty()
    {
        return format!(
            "{}Missing a digit after a trailing underscore `_`\n",
            at(text, start + 1)
        );
    }
    if msg.starts_with("unexpected key or value") || msg == "invalid float, expected nothing" {
        return format!("{pos}Expected end-of-line after value but was `{next}`.");
    }
    if msg.starts_with("string values")
        || msg.starts_with("invalid float")
        || msg.starts_with("invalid boolean")
    {
        if rest.is_empty() || rest.starts_with(['\r', '\n']) {
            return format!("{pos}Missing value after `=`.");
        }
        return format!("{pos}Unexpected token `{next}` while parsing a value.");
    }
    if msg.starts_with("key with no value") {
        let line = text[..start]
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .trim_start();
        if line.starts_with(|c: char| !bare(c) && c != '"' && c != '\'') {
            let s = &text[start - line.len()..];
            return format!(
                "{}Unexpected token `{}` while parsing TOML document.",
                at(text, start - line.len()),
                token(s)
            );
        }
        return format!("{pos}Expected `=` after key but was `{next}`.");
    }
    format!("{pos}Unexpected token `{next}` while parsing TOML document.")
}
