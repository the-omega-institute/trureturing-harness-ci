//! Collection and string diagnostics of the pinned xUnit assertions.
use crate::{Check, fail, policy};

pub const EMPTY: &str = "Assert.NotEmpty() Failure: Collection was empty";

pub fn quoted(value: &str) -> String {
    escaped_preview(value, 50, true)
}

fn escaped_preview(value: &str, limit: usize, collection: bool) -> String {
    let mut escaped = String::new();
    for c in value.chars().take(limit + 1) {
        match c {
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '\0' => escaped.push_str("\\0"),
            '\\' => escaped.push_str("\\\\"),
            '\x07' => escaped.push_str("\\a"),
            '\x08' => escaped.push_str("\\b"),
            '\x0c' => escaped.push_str("\\f"),
            '\x0b' => escaped.push_str("\\v"),
            '"' if collection => escaped.push_str("\\\""),
            '\x00'..='\x1f' if collection => escaped.push_str(&format!("\\x{:02x}", c as u32)),
            '\u{fffe}' | '\u{ffff}' if collection => {
                escaped.push_str(&format!("\\x{:04x}", c as u32))
            }
            _ => escaped.push(c),
        }
    }
    let bytes: Vec<_> = escaped.encode_utf16().take(limit + 1).collect();
    if bytes.len() > limit {
        format!("\"{}\"···", String::from_utf16_lossy(&bytes[..limit]))
    } else {
        format!("\"{escaped}\"")
    }
}

pub fn list(values: impl IntoIterator<Item = String>) -> String {
    let mut parts: Vec<_> = values.into_iter().take(6).collect();
    if parts.len() == 6 {
        parts[5] = "···".into();
    }
    format!("[{}]", parts.join(", "))
}

pub fn strings(values: &[&str]) -> String {
    list(values.iter().map(|s| quoted(s)))
}

pub fn missing(values: &[&str], path: &str) -> String {
    format!(
        "Assert.Contains() Failure: Item not found in collection\nCollection: {}\nNot found:  {}",
        strings(values),
        quoted(path)
    )
}

fn window(values: &[&str], other_len: usize, pos: usize, arrow: char) -> (String, Option<String>) {
    // Align the shorter side with the other window when its tail is missing.
    let span = if pos == values.len() {
        other_len
    } else {
        values.len()
    };
    let start = pos.saturating_sub(2).min(span.saturating_sub(5));
    let mut text = String::from("[");
    if start > 0 {
        text.push_str("···, ");
    }
    let mut pointer = None;
    for (index, item) in values.iter().enumerate().skip(start).take(5) {
        if index > start {
            text.push_str(", ");
        }
        if index == pos {
            let pad = " ".repeat(10 + text.encode_utf16().count());
            pointer = Some(format!("{pad}{arrow} (pos {pos})"));
        }
        text.push_str(&quoted(item));
    }
    if values.len() > start + 5 {
        text.push_str(", ···");
    }
    text.push(']');
    (text, pointer)
}

pub fn ordered(expected: &[&str], actual: &[&str]) -> Check {
    ordered_labels(expected, actual, "", "")
}

pub fn ordered_labels(
    expected: &[&str],
    actual: &[&str],
    expected_label: &str,
    actual_label: &str,
) -> Check {
    fn bytes<'a>(items: &[&'a str]) -> Vec<&'a [u8]> {
        items.iter().map(|s| s.as_bytes()).collect()
    }
    let Some(pos) = policy::difference(&bytes(expected), &bytes(actual)) else {
        return Ok(());
    };
    let (left, down) = window(expected, actual.len(), pos, '↓');
    let (right, up) = window(actual, expected.len(), pos, '↑');
    let mut lines = vec!["Assert.Equal() Failure: Collections differ".to_owned()];
    let width = expected_label.len().max(actual_label.len());
    let label = |s: &str| {
        if width == 0 {
            String::new()
        } else {
            format!("{s:width$} ")
        }
    };
    let pad = " ".repeat(label(expected_label).len());
    lines.extend(down.map(|line| format!("{pad}{line}")));
    lines.push(format!("Expected: {}{left}", label(expected_label)));
    lines.push(format!("Actual:   {}{right}", label(actual_label)));
    lines.extend(up.map(|line| format!("{pad}{line}")));
    fail(lines.join("\n"))
}

// Substring diagnostics truncate the original text before escaping. Collection
// items truncate the escaped representation instead.
pub fn preview(value: &str, limit: usize) -> String {
    let units: Vec<_> = value.encode_utf16().take(limit + 1).collect();
    let prefix = String::from_utf16_lossy(&units[..limit.min(units.len())]);
    let mut out = escaped_preview(&prefix, 2 * limit, false);
    if units.len() > limit {
        out.push_str("···");
    }
    out
}
