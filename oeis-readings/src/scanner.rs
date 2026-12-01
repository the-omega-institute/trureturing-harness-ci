use crate::policy::starts_statement;
use regex::Regex;
use std::sync::LazyLock;

static SETTLED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(include_str!("markers.regex").trim_end()).unwrap());
static MENTIONS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bconjectur").unwrap());
static EXPLICIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bconjecture\s*:").unwrap());

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Statement<'a> {
    pub text: &'a str,
    pub markers: Vec<&'a str>,
}

pub(super) fn statements(text: &str) -> Vec<Statement<'_>> {
    let mut result = Vec::new();
    for tag in ["%C ", "%F "] {
        for line in text.lines().filter(|line| line.starts_with(tag)) {
            let marker = SETTLED.is_match(line);
            if starts_statement(MENTIONS.is_match(line), EXPLICIT.is_match(line), marker) {
                result.push(Statement {
                    text: line,
                    markers: Vec::new(),
                });
            }
            if marker && let Some(statement) = result.last_mut() {
                statement.markers.push(line);
            }
        }
    }
    result
}

pub(super) fn render(id: &str, text: &str) -> String {
    use std::fmt::Write;
    let rows = statements(text);
    if rows.is_empty() {
        return String::new();
    }
    let status = if rows.iter().all(|row| !row.markers.is_empty()) {
        "settled-marker"
    } else {
        "mixed-or-open"
    };
    let mut result = format!("{id} {status}\n");
    for row in rows {
        let status = if row.markers.is_empty() {
            "no-marker"
        } else {
            "settled-marker"
        };
        writeln!(
            result,
            "   {status} | {}",
            row.text.chars().take(150).collect::<String>()
        )
        .unwrap();
        for marker in row.markers {
            writeln!(
                result,
                "     SETTLEMENT: {}",
                marker.chars().take(150).collect::<String>()
            )
            .unwrap();
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settlement_applies_only_within_each_conjecture() {
        let body = "%C A034448 Conjecture: a(n)=b(n).\n%C A034448 This conjecture is easily verified.\n%C A034448 Conjecture: positive for every n.\n%C A034448 True for all n <= 1000.";
        let rows = statements(body);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].markers.len(), 1);
        assert!(rows[1].markers.is_empty());
        assert!(render("A034448", body).starts_with("A034448 mixed-or-open\n"));
    }

    #[test]
    fn explicit_statement_can_carry_its_own_marker() {
        let entry = "%F A396111 Conjecture: now proved.\n%C A396111 Conjecture: a(n) is odd.\n%C A396111 True because it is 2*n+1.";
        let rows = statements(entry);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].text.starts_with("%C "));
        assert_eq!(rows[0].markers.len(), 1);
        assert_eq!(rows[1].markers, [rows[1].text]);
        assert!(render("A396111", entry).starts_with("A396111 settled-marker\n"));
        assert!(statements("%C A324605 Proof: here.").is_empty());
    }
}
