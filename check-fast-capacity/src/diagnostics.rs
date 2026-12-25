//! xUnit diagnostic conventions shared with check-fast-policy. String
//! comparisons clip raw UTF-16. Collection entries clip their escaped text.
use crate::policy;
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
            if let Some(code) = policy::escape_code(ch as u32) {
                shown.push('\\');
                shown.push(char::from(code));
            } else {
                shown.push(ch);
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

// The fixture requests exactly three indexed records in ordinal path order.
pub fn collection(expected: &[&str], actual: &[&str], expected_type: &str) -> Option<String> {
    let matches = expected
        .iter()
        .zip(actual)
        .map(|(a, b)| a == b)
        .collect::<Vec<_>>();
    let pos = policy::first_mismatch(&matches);
    if pos == expected.len() && pos == actual.len() {
        return None;
    }
    let actual_type = "ListSelectIterator<ValueTuple<string, string>, string>";
    let width = expected_type.len().max(actual_type.len());
    let render = |items: &[&str], name: &str| {
        let shown = items.iter().map(|s| quoted(s)).collect::<Vec<_>>();
        let offset = 12
            + width
            + shown
                .iter()
                .take(pos)
                .map(|s| s.encode_utf16().count() + 2)
                .sum::<usize>();
        (
            format!("{name:width$} [{}]", shown.join(", ")),
            " ".repeat(offset),
        )
    };
    let (left, down) = render(expected, expected_type);
    let (right, up) = render(actual, actual_type);
    let mut msg = String::from("Assert.Equal() Failure: Collections differ");
    if pos < expected.len() {
        msg.push_str(&format!("\n{down}↓ (pos {pos})"));
    }
    msg.push_str(&format!("\nExpected: {left}\nActual:   {right}"));
    if pos < actual.len() {
        msg.push_str(&format!("\n{up}↑ (pos {pos})"));
    }
    Some(msg)
}
