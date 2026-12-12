use crate::{git_value, policy, scanner};
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeSet, HashSet};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::Duration;
use wait_timeout::ChildExt;

static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bA\d{6}\b").unwrap());
static SEARCH_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^%I (A\d{6})").unwrap());
const KNOWN_PATHS: [&str; 4] = [
    "Problems",
    "tools/scripts/agent/openproblem/SCREENED-OUT.md",
    "D5",
    "Library",
];

struct Options {
    pages: usize,
    json: bool,
    excluded: BTreeSet<String>,
    queries: Vec<String>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        pages: 2,
        json: false,
        excluded: BTreeSet::new(),
        queries: Vec::new(),
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--pages" => {
                options.pages = args
                    .next()
                    .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    .map(|n| n.parse().unwrap_or(usize::MAX))
                    .ok_or("--pages needs a number")?;
            }
            "--json" => options.json = true,
            "--exclude" => {
                let list = args
                    .next()
                    .ok_or("--exclude needs a comma-separated list of A-numbers")?;
                options.excluded.extend(
                    NUMBER
                        .find_iter(&list.to_uppercase())
                        .map(|m| m.as_str().to_owned()),
                );
            }
            value if value.starts_with('-') => return Err(format!("unknown option {value:?}")),
            _ => options.queries.push(arg),
        }
    }
    if options.queries.is_empty() {
        return Err("usage: trureturing-prereg-readings mine [--pages N] [--json] [--exclude A123456,A234567] QUERY ...".into());
    }
    Ok(options)
}

fn grep_path(root: &Path, path: &str) -> io::Result<Vec<u8>> {
    let mut child = Command::new("git")
        .current_dir(root)
        .args(["grep", "-h", "-o", "-E", "A[0-9]{6}", "--", path])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdout = child.stdout.take().expect("git stdout is piped");
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes)?;
            Ok(bytes)
        });
        if child.wait_timeout(Duration::from_secs(120))?.is_none() {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "git grep timed out",
            ));
        }
        reader
            .join()
            .map_err(|_| io::Error::other("git stdout reader failed"))?
    })
}

fn known(root: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for path in KNOWN_PATHS {
        if root.join(path).exists()
            && let Ok(output) = grep_path(root, path)
        {
            names.extend(
                NUMBER
                    .find_iter(&String::from_utf8_lossy(&output))
                    .map(|m| m.as_str().to_owned()),
            );
        }
    }
    names
}

pub(super) fn fetch(query: &str, start: Option<usize>) -> Result<String, String> {
    let mut command = Command::new("curl");
    command.args([
        "--get",
        "--fail",
        "--silent",
        "--show-error",
        "--max-time",
        "45",
        "--retry",
        "2",
        "--retry-all-errors",
        "--retry-delay",
        "2",
        "--user-agent",
        "trureturing-openproblem/1.0",
        "--data",
        "fmt=text",
    ]);
    if let Some(start) = start {
        command.args(["--data", &format!("start={start}")]);
    }
    let output = command
        .args([
            "--data-urlencode",
            &format!("q={query}"),
            "https://oeis.org/search",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[derive(Serialize)]
struct Candidate {
    a: String,
    query: String,
    conjectures: Vec<String>,
}

pub(super) fn search_ids(
    query: &str,
    pages: usize,
    mut retrieve: impl FnMut(&str, Option<usize>) -> Result<String, String>,
) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    let mut found = HashSet::new();
    for page in 0..pages {
        let text = retrieve(query, Some(page.saturating_mul(10)))?;
        let mut entries = SEARCH_ID.captures_iter(&text).peekable();
        if entries.peek().is_none() {
            break;
        }
        for entry in entries {
            if found.insert(entry[1].to_owned()) {
                ids.push(entry[1].to_owned());
            }
        }
    }
    Ok(ids)
}

fn scan(
    query: &str,
    pages: usize,
    mut retrieve: impl FnMut(&str, Option<usize>) -> Result<String, String>,
    mut pause: impl FnMut(),
) -> Result<Vec<Candidate>, String> {
    let ids = search_ids(query, pages, &mut retrieve)?;
    let mut candidates = Vec::new();
    for id in ids {
        let body = retrieve(&format!("id:{id}"), None)?;
        let conjectures = scanner::statements(&body)
            .into_iter()
            .filter(|s| s.markers.is_empty())
            .map(|s| s.text.to_owned())
            .collect();
        candidates.push(Candidate {
            a: id,
            query: query.to_owned(),
            conjectures,
        });
        pause();
    }
    Ok(candidates)
}

fn selftest(root: &Path) -> Result<u8, String> {
    let body =
        "%C A193649 Conjecture: first.\n%C A193649 Now proved.\n%F A193649 Conjecture: second.";
    let statements = scanner::statements(body);
    let filtered: Vec<_> = statements
        .iter()
        .filter(|s| policy::mine_candidate(s.markers.is_empty(), false, false))
        .map(|s| s.text)
        .collect();
    if filtered != ["%F A193649 Conjecture: second."]
        || policy::mine_exit(true, false) != 3
        || parse(["--exclude".to_owned()].into_iter()).is_ok()
    {
        return Err("candidate miner selftest failed".into());
    }
    println!(
        "CANDIDATE_MINE_SELFTEST=ok  repo_known={}",
        known(root).len()
    );
    Ok(0)
}

pub fn run(args: impl Iterator<Item = String>) -> Result<u8, String> {
    let args: Vec<_> = args.collect();
    if args == ["--selftest"] {
        let path = git_value(Path::new("."), &["rev-parse", "--show-toplevel"])?;
        return selftest(Path::new(&path));
    }
    let options = parse(args.into_iter())?;
    let path = git_value(Path::new("."), &["rev-parse", "--show-toplevel"])
        .map_err(|e| format!("repository: {e}"))?;
    let mut known = known(Path::new(&path));
    known.extend(options.excluded);
    let mut rows = Vec::new();
    let mut emitted = HashSet::new();
    let mut failed = false;
    for query in &options.queries {
        let candidates = match scan(query, options.pages, fetch, || {
            std::thread::sleep(Duration::from_millis(400))
        }) {
            Ok(candidates) => candidates,
            Err(error) => {
                eprintln!(
                    "scan failed for {query:?}: {}",
                    error.chars().take(400).collect::<String>()
                );
                failed = true;
                continue;
            }
        };
        for candidate in candidates {
            if policy::mine_candidate(
                !candidate.conjectures.is_empty(),
                known.contains(&candidate.a),
                emitted.contains(&candidate.a),
            ) {
                emitted.insert(candidate.a.clone());
                rows.push(candidate);
            }
        }
    }
    if options.json {
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
        let mut writer =
            serde_json::Serializer::with_formatter(std::io::stdout().lock(), formatter);
        rows.serialize(&mut writer).map_err(|e| e.to_string())?;
        println!();
    } else {
        println!(
            "queries={}  candidates={}  already-known A-numbers in repo={}",
            options.queries.len(),
            rows.len(),
            known.len()
        );
        for row in &rows {
            println!("\n{}  [{}]", row.a, row.query);
            for item in &row.conjectures {
                println!("   {}", item.chars().take(300).collect::<String>());
            }
        }
    }
    Ok(policy::mine_exit(failed, !rows.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_documented_defaults_exclusion_boundaries_and_invalid_invocations() {
        let args = [
            "--exclude",
            "xa193649,a034693,A000001Z",
            "--json",
            "first",
            "second",
        ]
        .into_iter()
        .map(str::to_owned);
        let options = parse(args).unwrap();
        assert_eq!(options.pages, 2);
        assert!(options.json);
        assert_eq!(options.excluded, BTreeSet::from(["A034693".to_owned()]));
        assert_eq!(options.queries, ["first", "second"]);
        for invalid in [
            vec![],
            vec!["--exclude"],
            vec!["--pages", "+1", "q"],
            vec!["--invalid", "q"],
        ] {
            assert!(parse(invalid.into_iter().map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn scan_deduplicates_pages_and_keeps_unsettled_statements_in_order() {
        let mut calls = Vec::new();
        let rows = scan("mixed",2, |q,start|{
            calls.push((q.to_owned(),start));
            Ok(match (q,start) {
                ("mixed",Some(0))=>"%I A193649\n%I A034693",
                ("mixed",Some(10))=>"%I A193649",
                ("id:A193649",None)=>"%C A193649 Conjecture: first.\n%C A193649 Now proved.\n%F A193649 Conjecture: second.",
                ("id:A034693",None)=>"%C A034693 Conjecture: third.",
                _=>panic!("unexpected retrieval"),
            }.into())
        },||{}).unwrap();
        assert_eq!(calls.len(), 4);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].a, "A193649");
        assert_eq!(rows[0].conjectures, ["%F A193649 Conjecture: second."]);
        assert_eq!(rows[1].conjectures, ["%C A034693 Conjecture: third."]);
    }

    #[test]
    fn failed_entry_discards_that_query_and_empty_page_stops_requests() {
        let failure = scan(
            "q",
            1,
            |_, start| match start {
                Some(_) => Ok("%I A193649".into()),
                None => Err("server unavailable".into()),
            },
            || {},
        );
        assert!(failure.is_err());
        let mut calls = 0;
        assert!(
            scan(
                "q",
                2,
                |_, _| {
                    calls += 1;
                    Ok("no entries".into())
                },
                || {}
            )
            .unwrap()
            .is_empty()
        );
        assert_eq!(calls, 1);
        assert!(!policy::mine_candidate(true, true, false));
        assert!(!policy::mine_candidate(true, false, true));
        assert!(!policy::mine_candidate(false, false, false));
        assert!(policy::mine_candidate(true, false, false));
        assert_eq!(policy::mine_exit(true, true), 0);
        assert_eq!(policy::mine_exit(true, false), 3);
        assert_eq!(policy::mine_exit(false, false), 0);
    }
}
