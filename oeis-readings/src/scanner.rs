use crate::mine::{fetch, search_ids};
use crate::policy::starts_statement;
use regex::Regex;
use serde::{Deserialize, Serialize};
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

#[derive(Serialize)]
struct Conjecture<'a> {
    conjecture: &'a str,
    settlement_lines: Vec<&'a str>,
    status: &'static str,
}

#[derive(Serialize)]
struct Entry<'a> {
    a: &'a str,
    conjectures: Vec<Conjecture<'a>>,
    status: &'static str,
}

fn classify<'a>(id: &'a str, body: &'a str) -> Option<Entry<'a>> {
    let rows = statements(body);
    if rows.is_empty() {
        return None;
    }
    let conjectures: Vec<_> = rows
        .into_iter()
        .map(|row| Conjecture {
            conjecture: row.text,
            status: if row.markers.is_empty() {
                "no-marker"
            } else {
                "settled-marker"
            },
            settlement_lines: row.markers,
        })
        .collect();
    let settled = conjectures.iter().all(|row| row.status == "settled-marker");
    Some(Entry {
        a: id,
        conjectures,
        status: if settled {
            "settled-marker"
        } else {
            "mixed-or-open"
        },
    })
}

#[derive(Deserialize)]
struct Case {
    name: String,
    body: String,
    statuses: Vec<String>,
}

fn selftest() -> Result<u8, String> {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("scan-cases.json")).map_err(|e| e.to_string())?;
    let mut failed = 0;
    for case in &cases {
        let statuses: Vec<_> = classify("A0", &case.body)
            .into_iter()
            .flat_map(|entry| entry.conjectures.into_iter().map(|row| row.status))
            .collect();
        if statuses == case.statuses {
            println!("ok   {}", case.name);
        } else {
            println!(
                "FAIL {}: want {:?} got {:?}",
                case.name, case.statuses, statuses
            );
            failed += 1;
        }
    }
    println!("SELFTEST cases={} failed={failed}", cases.len());
    Ok(u8::from(failed != 0))
}

pub(super) fn run(args: impl Iterator<Item = String>) -> Result<u8, String> {
    let args: Vec<_> = args.collect();
    let ids = match args.as_slice() {
        [flag] if flag == "--selftest" => return selftest(),
        [flag, ids] if flag == "--ids" => Ok(ids
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect()),
        [flag] if flag == "--ids" => return Ok(1),
        [query] => search_ids(query, 3, fetch),
        [query, pages] => match pages.parse::<isize>() {
            Ok(pages) => search_ids(query, pages.max(0) as usize, fetch),
            Err(_) => {
                eprintln!("invalid page count: {pages}");
                return Ok(1);
            }
        },
        _ => {
            eprintln!(
                "usage: trureturing-prereg-readings scan QUERY [PAGES] | --ids A123456,A234567 | --selftest"
            );
            return Ok(1);
        }
    };
    let ids = match ids {
        Ok(ids) => ids,
        Err(reason) => {
            eprintln!("FETCH_FAILED: {reason}");
            return Ok(1);
        }
    };
    let mut records = Vec::new();
    for id in &ids {
        let body = match fetch(&format!("id:{id}"), None) {
            Ok(body) => body,
            Err(reason) => {
                eprintln!("FETCH_FAILED {id}: {reason}");
                return Ok(1);
            }
        };
        if let Some(entry) = classify(id, &body) {
            // Keep records until all entries have succeeded, as the original scanner does.
            records.push(serde_json::to_value(entry).map_err(|e| e.to_string())?);
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&records).map_err(|e| e.to_string())?
    );
    Ok(0)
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
