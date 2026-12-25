//! Assertion messages used by the original cases.
use crate::{FailureKind, assertion, policy};

pub fn quoted(text: &str) -> String {
    quoted_limit(text, 50, true)
}

fn quoted_limit(text: &str, limit: usize, escape_quotes: bool) -> String {
    // Collection formatting escapes the value before clipping the UTF-16
    // display. A split surrogate is replaced when the message is encoded.
    let mut escaped = String::new();
    let mut width = 0;
    for ch in text.chars() {
        let before = escaped.len();
        match ch {
            '\0' => escaped.push_str("\\0"),
            '\x07' => escaped.push_str("\\a"),
            '\x08' => escaped.push_str("\\b"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\x0b' => escaped.push_str("\\v"),
            '\x0c' => escaped.push_str("\\f"),
            '\r' => escaped.push_str("\\r"),
            c if c < ' ' => escaped.push_str(&format!("\\x{:02x}", c as u32)),
            '"' if escape_quotes => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            _ => escaped.push(ch),
        }
        width += if ch.is_ascii() {
            escaped.len() - before
        } else {
            ch.len_utf16()
        };
        if width > limit {
            break;
        }
    }
    let mut chars = escaped.encode_utf16();
    let units = chars.by_ref().take(limit).collect::<Vec<_>>();
    let ellipsis = if chars.next().is_some() { "···" } else { "" };
    format!("\"{}\"{ellipsis}", String::from_utf16_lossy(&units))
}

pub fn window(items: &[&str], index: usize, start: usize) -> (String, String) {
    let mut parts = Vec::new();
    if start > 0 {
        parts.push("···".to_owned());
    }
    let mut offset = 11;
    for (i, s) in items.iter().enumerate().skip(start).take(5) {
        if i == index {
            offset += parts
                .iter()
                .map(|s| s.encode_utf16().count() + 2)
                .sum::<usize>();
        }
        parts.push(quoted(s));
    }
    if items.len() > start + 5 {
        parts.push("···".to_owned());
    }
    (format!("[{}]", parts.join(", ")), " ".repeat(offset))
}

pub fn collection(items: &[&str], render: fn(&str) -> String) -> String {
    let mut shown = items.iter().take(5).map(|s| render(s)).collect::<Vec<_>>();
    if items.len() > 5 {
        shown.push("···".to_string());
    }
    format!("[{}]", shown.join(", "))
}

pub fn single(
    items: &[&str],
    matches: &[usize],
    render: fn(&str) -> String,
) -> Result<usize, (FailureKind, String)> {
    if policy::single(matches.len()) {
        return Ok(matches[0]);
    }
    let list = collection(items, render);
    let message = if matches.is_empty() {
        "Assert.Single() Failure: The collection did not contain any matching items\nExpected:   (predicate expression)\nCollection: ".to_owned()+&list
    } else {
        let indexes = matches
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "Assert.Single() Failure: The collection contained {} matching items\nExpected:      (predicate expression)\nCollection:    {list}\nMatch indices: {indexes}",
            matches.len()
        )
    };
    Err(assertion(message))
}

pub fn strings(expected: &str, actual: &str) -> String {
    let pos = expected
        .encode_utf16()
        .zip(actual.encode_utf16())
        .take_while(|(a, b)| a == b)
        .count();
    // The comparison window is 41 UTF-16 units, centered when possible.
    let shorter = expected
        .encode_utf16()
        .count()
        .min(actual.encode_utf16().count());
    let start = pos.saturating_sub(20).min(shorter.saturating_sub(41));
    let render = |s: &str| {
        let mut input = s.encode_utf16().skip(start);
        let units = input.by_ref().take(41).collect::<Vec<_>>();
        let suffix = if input.next().is_some() { "···" } else { "" };
        let prefix = if start > 0 { "···" } else { "" };
        format!(
            "{prefix}{}{suffix}",
            quoted_limit(&String::from_utf16_lossy(&units), 41 * 4, false)
        )
    };
    let pad = " ".repeat(11 + pos - start + if start > 0 { 3 } else { 0 });
    let mut msg = String::from("Assert.Equal() Failure: Strings differ");
    if pos < expected.encode_utf16().count() {
        msg.push_str(&format!("\n{pad}↓ (pos {pos})"));
    }
    msg.push_str(&format!(
        "\nExpected: {}\nActual:   {}",
        render(expected),
        render(actual)
    ));
    if pos < actual.encode_utf16().count() {
        msg.push_str(&format!("\n{pad}↑ (pos {pos})"));
    }
    msg
}
