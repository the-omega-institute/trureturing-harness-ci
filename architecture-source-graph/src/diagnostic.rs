//! Collection and string diagnostics of the pinned xUnit assertions.

fn quoted(value: &str) -> String {
    const LIMIT: usize = 50;
    let mut escaped = String::new();
    for c in value.chars().take(LIMIT + 1) {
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
            '"' => escaped.push_str("\\\""),
            '\x00'..='\x1f' => escaped.push_str(&format!("\\x{:02x}", c as u32)),
            '\u{fffe}' | '\u{ffff}' => escaped.push_str(&format!("\\x{:04x}", c as u32)),
            _ => escaped.push(c),
        }
    }
    let bytes: Vec<_> = escaped.encode_utf16().take(LIMIT + 1).collect();
    if bytes.len() > LIMIT {
        format!("\"{}\"···", String::from_utf16_lossy(&bytes[..LIMIT]))
    } else {
        format!("\"{escaped}\"")
    }
}

fn list(values: impl IntoIterator<Item = String>) -> String {
    let mut parts: Vec<_> = values.into_iter().take(6).collect();
    if parts.len() == 6 {
        parts[5] = "···".into();
    }
    format!("[{}]", parts.join(", "))
}

pub fn single(names: &[String]) -> String {
    if names.is_empty() {
        return "Assert.Single() Failure: The collection was empty".to_owned();
    }
    format!(
        "Assert.Single() Failure: The collection contained {} items\nCollection: {}",
        names.len(),
        list(names.iter().map(|n| quoted(n)))
    )
}

pub fn membership(paths: &[&str], wanted: &str) -> String {
    let Some(index) = paths.iter().position(|&p| p == wanted) else {
        return format!(
            "Assert.Contains() Failure: Item not found in collection\nCollection: {}\nNot found:  {}",
            list(paths.iter().map(|p| quoted(p))),
            quoted(wanted)
        );
    };
    let start = index.saturating_sub(2).min(paths.len().saturating_sub(5));
    let mut items = Vec::new();
    if start > 0 {
        items.push("···".to_owned());
    }
    let mut indent = 13;
    for (i, p) in paths.iter().enumerate().skip(start).take(5) {
        if i == index {
            indent += items
                .iter()
                .map(|s| s.encode_utf16().count() + 2)
                .sum::<usize>();
        }
        items.push(quoted(p));
    }
    if start + 5 < paths.len() {
        items.push("···".to_owned());
    }
    format!(
        "Assert.DoesNotContain() Failure: Item found in collection\n{}↓ (pos {index})\nCollection: [{}]\nFound:      {}",
        " ".repeat(indent),
        items.join(", "),
        quoted(wanted)
    )
}
