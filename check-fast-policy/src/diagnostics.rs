//! Assertion messages used by the original cases.
use crate::{FailureKind, assertion, policy};

pub fn quoted(text: &str) -> String {
    quoted_limit(text, 50, true)
}

fn quoted_limit(text: &str, limit: usize, escape_quotes: bool) -> String {
    let mut result = String::from("\"");
    let mut units = 0;
    for ch in text.chars() {
        units += ch.len_utf16();
        if units > limit {
            result.push_str("\"···");
            return result;
        }
        match ch {
            '\r' => result.push_str("\\r"),
            '\n' => result.push_str("\\n"),
            '\t' => result.push_str("\\t"),
            '"' if escape_quotes => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            _ => result.push(ch),
        }
    }
    result.push('"');
    result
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
        let units = s.encode_utf16().skip(start).collect::<Vec<_>>();
        let prefix = if start > 0 { "···" } else { "" };
        format!(
            "{prefix}{}",
            quoted_limit(&String::from_utf16_lossy(&units), 41, false)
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
