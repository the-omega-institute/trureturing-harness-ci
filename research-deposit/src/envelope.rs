//! Read-only operator display. A bad envelope must not suppress the tree and PR queries.
use crate::policy::{detail, prefix_length, Detail};
use serde_json::Value;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::Path;

fn prefix(text: &str, limit: usize) -> &str {
    let count = prefix_length(text.chars().count(), limit);
    match text.char_indices().nth(count) {
        Some((offset, _)) => &text[..offset],
        None => text,
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

#[derive(Clone, Copy)]
enum Style {
    AsciiJson,
    Json,
    Repr,
}

impl Style {
    fn quote(self, s: &str) -> String {
        if matches!(self, Self::Repr) {
            let quote = if s.contains('\'') && !s.contains('"') {
                '"'
            } else {
                '\''
            };
            let mut out = String::from(quote);
            for c in s.chars() {
                match c {
                    '\t' => out.push_str("\\t"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    _ if c == quote || c == '\\' => {
                        out.push('\\');
                        out.push(c);
                    }
                    _ if c.is_control() || (c != ' ' && c.is_whitespace()) => {
                        if (c as u32) < 256 {
                            write!(out, "\\x{:02x}", c as u32).unwrap();
                        } else {
                            write!(out, "\\u{:04x}", c as u32).unwrap();
                        }
                    }
                    _ => out.push(c),
                }
            }
            out.push(quote);
            return out;
        }
        let quoted = serde_json::to_string(s).unwrap();
        if matches!(self, Self::Json) {
            return quoted;
        }
        let mut out = String::new();
        for unit in quoted.encode_utf16() {
            if unit < 127 {
                out.push(unit as u8 as char);
            } else {
                write!(out, "\\u{unit:04x}").unwrap();
            }
        }
        out
    }

    // JSON summaries use spaces after separators. Nested gate values use Python repr.
    fn render(self, value: &Value) -> String {
        match value {
            Value::String(s) => self.quote(s),
            Value::Null if matches!(self, Self::Repr) => "None".into(),
            Value::Bool(b) if matches!(self, Self::Repr) => {
                if *b { "True" } else { "False" }.into()
            }
            Value::Array(a) => format!(
                "[{}]",
                a.iter()
                    .map(|v| self.render(v))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Object(o) => format!(
                "{{{}}}",
                o.iter()
                    .map(|(k, v)| format!("{}: {}", self.quote(k), self.render(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Value::Number(n) if n.is_f64() => {
                let text = format!("{:?}", n.as_f64().unwrap());
                match text.split_once('e') {
                    Some((digits, exp)) => format!("{digits}e{:+03}", exp.parse::<i32>().unwrap()),
                    None => text,
                }
            }
            _ => value.to_string(),
        }
    }
}

fn scalar(v: &Value) -> String {
    match v.as_str() {
        Some(s) => s.to_owned(),
        None => Style::Repr.render(v),
    }
}

fn slice(v: &Value, width: usize) -> io::Result<String> {
    match v {
        Value::String(text) => Ok(prefix(text, width).to_owned()),
        Value::Array(items) => {
            let count = prefix_length(items.len(), width);
            Ok(Style::Repr.render(&Value::Array(items[..count].to_vec())))
        }
        _ => Err(io::Error::other("expected a string or list field")),
    }
}

fn field(v: &Value, width: usize) -> io::Result<String> {
    if truthy(v) {
        slice(v, width)
    } else {
        Ok(String::new())
    }
}

fn display(root: &Value, mut out: impl Write) -> io::Result<()> {
    let c = root
        .get("conclusion")
        .filter(|v| v.is_object())
        .ok_or_else(|| io::Error::other("expected conclusion object"))?;
    writeln!(
        out,
        "lane {} branch {} base {} pr {}",
        scalar(&c["lane"]),
        scalar(&c["branch"]),
        scalar(&c["base"]),
        prefix(&Style::AsciiJson.render(&c["pr"]), 200)
    )?;
    writeln!(
        out,
        "lean {} scribe {} mt {} gate {} door_closed {}",
        scalar(&c["full_lean_build_exit"]),
        scalar(&c["scribe_selftest_exit"]),
        scalar(&c["merge_tree_conflict_count"]),
        scalar(&c["gate_exits"]),
        scalar(&c["door_closed"])
    )?;
    let atoms = match c.get("atoms") {
        None => &[][..],
        Some(Value::Array(items)) => items,
        _ => return Err(io::Error::other("expected atoms array")),
    };
    let mut defects = Vec::new();
    for atom in atoms {
        let a = atom
            .as_object()
            .ok_or_else(|| io::Error::other("expected atom object"))?;
        let id = match a.get("atom_id") {
            None => String::new(),
            Some(value) => slice(value, 28)?,
        };
        let class = &atom["ejection_class"];
        writeln!(
            out,
            "  {} {} {} {} {}",
            id,
            scalar(&atom["outcome"]),
            if truthy(class) {
                scalar(class)
            } else {
                String::new()
            },
            field(&atom["gid"], 110)?,
            if truthy(&atom["bind_only"]) {
                "bind"
            } else {
                ""
            }
        )?;
        let trail = &atom["mathlib_trail"];
        match detail(atom["outcome"] == "deposited", truthy(trail)) {
            Detail::Omit => (),
            Detail::Trail => writeln!(out, "     {}", field(trail, 240)?)?,
            Detail::Notes => writeln!(out, "     {}", field(&atom["notes"], 240)?)?,
        }
        let rows = match &atom["clause_matrix"] {
            Value::Array(rows) => rows.len().to_string(),
            other => scalar(other),
        };
        let check = &atom["tautology_check"];
        let check = if truthy(check) {
            Style::AsciiJson.render(check)
        } else {
            "None".into()
        };
        writeln!(
            out,
            "     clause_matrix rows: {rows} | tautology_check: {}",
            prefix(&check, 160)
        )?;
        defects.push(Style::Json.render(&atom["known_source_defects"]));
    }
    writeln!(
        out,
        "routing_check: {}",
        prefix(&Style::Json.render(&c["routing_check"]), 300)
    )?;
    writeln!(
        out,
        "ksd: {}",
        prefix(&format!("[{}]", defects.join(", ")), 400)
    )
}

pub fn report(path: &Path) -> io::Result<()> {
    let value: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    display(&value, io::stdout().lock())
}

#[cfg(test)]
mod tests;
