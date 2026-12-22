//! Only consume the Lean module header. A malformed header defers the
//! diagnostic to the rule, just like malformed package metadata.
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

fn token(mut text: &str) -> Option<(&str, &str)> {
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
                    text = &text[text.chars().next()?.len_utf8()..];
                }
            }
        } else {
            break;
        }
    }
    let Some(first) = text.chars().next() else {
        return Some(("", ""));
    };
    if first == '"' {
        let mut chars = text.char_indices().skip(1);
        while let Some((i, ch)) = chars.next() {
            match ch {
                '\\' => {
                    chars.next()?;
                }
                '"' => return Some(text.split_at(i + 1)),
                _ => (),
            }
        }
        return None;
    }
    if matches!(first, ')' | ']' | '}') {
        return None;
    }
    if !start(first) && first != '«' {
        return Some(text.split_at(first.len_utf8()));
    }
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '«' {
            rest = rest.split_once('»')?.1;
        } else if part(c) {
            rest = &rest[c.len_utf8()..];
        } else {
            break;
        }
    }
    Some(text.split_at(text.len() - rest.len()))
}

pub(super) fn header(text: &str) -> Option<IndexSet<String>> {
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"«([\p{L}\p{Nl}_][\p{L}\p{Nl}\p{Nd}\p{Mn}\p{Mc}\p{No}_']*)»").unwrap()
    });
    let mut imports = IndexSet::new();
    let (mut word, mut rest) = token(text)?;
    for keyword in ["module", "prelude"] {
        if word == keyword {
            (word, rest) = token(rest)?;
        }
    }
    loop {
        for keyword in ["public", "meta"] {
            if word == keyword {
                (word, rest) = token(rest)?;
            }
        }
        if word != "import" {
            return Some(imports);
        }
        (word, rest) = token(rest)?;
        if word == "all" {
            (word, rest) = token(rest)?;
        }
        let first = word.chars().next()?;
        if !start(first) && first.is_ascii() {
            return None;
        }
        // The original tokenizer consumes one UTF-16 code unit for a symbol.
        // A lone high surrogate cannot name a repository file. Its trailing
        // low surrogate then ends the import header before the next command.
        if first.len_utf16() == 2 {
            return Some(imports);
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
        assert_eq!(
            header(text).unwrap().into_iter().collect::<Vec<_>>(),
            ["Ω.«𝒜»", "«A𝒜»"]
        );
    }

    #[test]
    fn only_the_header_is_consumed() {
        let text = "module prelude /- /- a -/ -/ public meta import all «Reg».Foo\n-- comment\nimport Reg.Foo\nimport A.«b.c»\nimport Ω.δ\ndef f := /-";
        assert_eq!(
            header(text).unwrap().into_iter().collect::<Vec<_>>(),
            ["Reg.Foo", "A.«b.c»", "Ω.δ"]
        );
        for text in [
            "import",
            "import 3",
            "import A /-",
            "import «X",
            "import A )",
            "import A \"",
        ] {
            assert!(header(text).is_none(), "{text}");
        }
    }
}
