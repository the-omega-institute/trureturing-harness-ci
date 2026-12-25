//! Assertion messages used by the original cases.
use crate::{FailureKind, assertion, policy};

pub fn quoted(text: &str) -> String {
    quoted_limit(text, 50)
}

fn quoted_limit(text: &str, limit: usize) -> String {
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
            '"' => escaped.push_str("\\\""),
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
    // Each side gets its own 41-unit raw UTF-16 window. String differences
    // preserve Unicode in the console. TRX encoding belongs to the writer.
    let render = |s: &str| {
        let length = s.encode_utf16().count();
        let start = policy::string_start(pos, length);
        let mut input = s.encode_utf16().skip(start);
        let mut shown = if start > 0 {
            String::from("···\"")
        } else {
            String::from("\"")
        };
        for ch in String::from_utf16_lossy(&input.by_ref().take(41).collect::<Vec<_>>()).chars() {
            match ch {
                '\r' => shown.push_str("\\r"),
                '\n' => shown.push_str("\\n"),
                '\t' => shown.push_str("\\t"),
                '\\' => shown.push_str("\\\\"),
                _ => shown.push(ch),
            }
        }
        shown.push('"');
        if input.next().is_some() {
            shown.push_str("···");
        }
        let pad = " ".repeat(11 + pos - start + if start > 0 { 3 } else { 0 });
        (shown, (pos < length).then_some(pad))
    };
    let (expected, down) = render(expected);
    let (actual, up) = render(actual);
    let mut msg = String::from("Assert.Equal() Failure: Strings differ");
    if let Some(pad) = down {
        msg.push_str(&format!("\n{pad}↓ (pos {pos})"));
    }
    msg.push_str(&format!("\nExpected: {expected}\nActual:   {actual}"));
    if let Some(pad) = up {
        msg.push_str(&format!("\n{pad}↑ (pos {pos})"));
    }
    msg
}
