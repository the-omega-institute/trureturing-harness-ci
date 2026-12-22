//! Read the Lean module header lazily. Planning reports the first failure,
//! while the historical closure probe defers it to the rule.
use indexmap::IndexSet;
use regex::Regex;
use std::sync::LazyLock;
use unicode_general_category::{GeneralCategory as C, get_general_category};

fn start(ch: char) -> bool {
    ch == '_'
        || (ch.len_utf16() == 1
            && matches!(
                get_general_category(ch),
                C::UppercaseLetter
                    | C::LowercaseLetter
                    | C::TitlecaseLetter
                    | C::ModifierLetter
                    | C::OtherLetter
                    | C::LetterNumber
            ))
}

fn part(ch: char) -> bool {
    start(ch)
        || matches!(ch, '\'' | '.' | '?' | '!')
        || (ch.len_utf16() == 1
            && matches!(
                get_general_category(ch),
                C::DecimalNumber | C::NonspacingMark | C::SpacingMark | C::OtherNumber
            ))
}

fn token(mut text: &str) -> Result<(&str, &str), &'static str> {
    loop {
        text = text.trim_start();
        if let Some(rest) = text.strip_prefix("--") {
            text = rest.split_once('\n').map_or("", |(_, tail)| tail);
        } else if let Some(rest) = text.strip_prefix("/-") {
            let mut depth = 1usize;
            text = rest;
            while depth > 0 {
                if let Some(rest) = text.strip_prefix("/-") {
                    depth += 1;
                    text = rest;
                } else if let Some(rest) = text.strip_prefix("-/") {
                    depth -= 1;
                    text = rest;
                } else {
                    let ch = text
                        .chars()
                        .next()
                        .ok_or("Lean block comment is unterminated.")?;
                    text = &text[ch.len_utf8()..];
                }
            }
        } else {
            break;
        }
    }
    let Some(first) = text.chars().next() else {
        return Ok(("", ""));
    };
    if first == '"' {
        let mut chars = text.char_indices().skip(1);
        while let Some((i, ch)) = chars.next() {
            match ch {
                '\\' => {
                    chars.next();
                }
                '"' => return Ok(text.split_at(i + 1)),
                _ => (),
            }
        }
        return Err("Lean string literal is unterminated.");
    }
    if matches!(first, ')' | ']' | '}') {
        return Err("Lean delimiters are unbalanced.");
    }
    if !start(first) && first != '«' {
        return Ok(text.split_at(first.len_utf8()));
    }
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '«' {
            rest = rest
                .split_once('»')
                .ok_or("Lean quoted identifier is unterminated.")?
                .1;
        } else if part(c) {
            rest = &rest[c.len_utf8()..];
        } else {
            break;
        }
    }
    Ok(text.split_at(text.len() - rest.len()))
}

pub(super) fn header(text: &str) -> Option<IndexSet<String>> {
    strict(text).ok()
}

pub(in crate::source_entry) fn strict(text: &str) -> Result<IndexSet<String>, String> {
    parse(text, false)
}

pub(in crate::source_entry) fn reported(text: &str) -> Result<Vec<String>, String> {
    let mut imports: Vec<_> = parse(text, true)?.into_iter().collect();
    imports.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    Ok(imports)
}

fn parse(text: &str, implicit_init: bool) -> Result<IndexSet<String>, String> {
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"«([\p{L}\p{Nl}_][\p{L}\p{Nl}\p{Nd}\p{Mn}\p{Mc}\p{No}_']*)»").unwrap()
    });
    let mut imports = IndexSet::new();
    let (mut word, mut rest) = token(text)?;
    if word == "module" {
        (word, rest) = token(rest)?;
    }
    if word == "prelude" {
        (word, rest) = token(rest)?;
    } else if implicit_init {
        imports.insert("Init".to_owned());
    }
    loop {
        for keyword in ["public", "meta"] {
            if word == keyword {
                (word, rest) = token(rest)?;
            }
        }
        if word != "import" {
            return Ok(imports);
        }
        (word, rest) = token(rest)?;
        if word == "all" {
            (word, rest) = token(rest)?;
        }
        let first = word
            .chars()
            .next()
            .filter(|&ch| start(ch) || !ch.is_ascii())
            .ok_or("Lean import requires a module identifier.")?;
        // The original tokenizer consumes one UTF-16 code unit for a symbol.
        // A lone high surrogate cannot name a repository file. Its trailing
        // low surrogate then ends the import header before the next command.
        if first.len_utf16() == 2 {
            return Ok(imports);
        }
        let name = PLAIN.replace_all(word, |parts: &regex::Captures<'_>| {
            // .NET tests letter categories one UTF-16 code unit at a time.
            // Keep quotes around segments containing a surrogate pair.
            let plain = parts[1].chars().all(|c| c.len_utf16() == 1);
            parts[usize::from(plain)].to_owned()
        });
        imports.insert(name.into_owned());
        (word, rest) = token(rest)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supplementary_characters_follow_utf16_header_boundaries() {
        let text = "import «Ω».«𝒜»\nimport «A𝒜»\nimport 𝒜\nimport Later";
        for parsed in [header(text).unwrap(), strict(text).unwrap()] {
            assert_eq!(parsed.into_iter().collect::<Vec<_>>(), ["Ω.«𝒜»", "«A𝒜»"]);
        }
    }

    #[test]
    fn only_the_header_is_consumed() {
        let text = "module prelude /- /- a -/ -/ public meta import all «Reg».Foo\n-- comment\nimport Reg.Foo\nimport A.«b.c»\nimport Ω.δ\ndef f := /-";
        for parsed in [header(text).unwrap(), strict(text).unwrap()] {
            assert_eq!(
                parsed.into_iter().collect::<Vec<_>>(),
                ["Reg.Foo", "A.«b.c»", "Ω.δ"]
            );
        }
    }

    #[test]
    fn planning_reports_the_first_error_and_the_historical_probe_defers_it() {
        let identifier = "Lean import requires a module identifier.";
        let literal = "Lean string literal is unterminated.";
        let brackets = "Lean delimiters are unbalanced.";
        let comment = "Lean block comment is unterminated.";
        for (text, message) in [
            ("import", identifier),
            ("import\n", identifier),
            ("import 3", identifier),
            ("import 3 /-", identifier),
            ("import all -- missing", identifier),
            ("import (", identifier),
            ("import A /-", comment),
            ("import A /- /-inner-/", comment),
            ("import «X", "Lean quoted identifier is unterminated."),
            ("import A.«B", "Lean quoted identifier is unterminated."),
            ("import A )", brackets),
            ("import B public meta ]", brackets),
            ("import all }", brackets),
            ("import A \"", literal),
            ("import \"escape\\", literal),
            ("import \"closed\"", identifier),
        ] {
            assert_eq!(strict(text).unwrap_err(), message, "{text}");
            assert!(header(text).is_none(), "{text}");
        }
    }

    #[test]
    fn planning_stops_after_the_first_non_import_token() {
        for suffix in [
            "def broken := /-",
            "(",
            "\"escaped\\\"quote\" )",
            "theorem «",
        ] {
            let text =
                format!("import First\npublic meta import all «First»\nimport Next\n{suffix}");
            assert_eq!(
                strict(&text).unwrap().into_iter().collect::<Vec<_>>(),
                ["First", "Next"],
                "{suffix}"
            );
        }
        assert!(strict("module prelude -- no imports").unwrap().is_empty());
    }
}
