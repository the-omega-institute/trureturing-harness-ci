mod policy;

use chrono::{Datelike, Local, NaiveDate};
use fancy_regex::Regex;
use policy::{Window, classify_window};
use std::collections::{BTreeSet, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::LazyLock;

const DEEP: &str = include_str!("../templates/search-brief.md");
const QUICK: &str = include_str!("../templates/search-brief-quick.md");
const USAGE: &str = "usage: trureturing-search-brief SEAT_ID OUT [deep|quick] [WINDOW]";
type Failure = (u8, String);

fn command(program: &str, args: &[&str]) -> Result<String, Failure> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| (12, format!("{program}: {error}")))?;
    if !output.status.success() {
        return Err((
            output
                .status
                .code()
                .and_then(|n| n.try_into().ok())
                .unwrap_or(1),
            String::from_utf8_lossy(&output.stderr)
                .trim_end()
                .to_string(),
        ));
    }
    String::from_utf8(output.stdout).map_err(|error| (1, error.to_string()))
}

fn open_issues() -> Result<String, Failure> {
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for query in ["Preregister in:title", "preregistration in:title"] {
        let issues = command(
            "gh",
            &[
                "issue",
                "list",
                "--state",
                "open",
                "--search",
                query,
                "--limit",
                "500",
                "--json",
                "number,title",
                "--jq",
                r##".[] | "#\(.number) \(.title)""##,
            ],
        )?;
        for row in issues.lines() {
            let key = row.split_whitespace().next().unwrap_or("");
            if seen.insert(key.to_owned()) {
                rows.push(row.to_owned());
            }
        }
    }
    Ok(if rows.is_empty() {
        "(none)".to_owned()
    } else {
        rows.join("\n")
    })
}

static SOURCE_IDS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?<![\d.])\d{4}\.\d{4,5}(?!\d)",
        r"(?<![\w.-])[a-z]+(?:-[a-z]+)*(?:\.[A-Z]{2})?/\d{7}(?!\d)",
        r"\bA\d{6}\b",
        r"\bMO ?\d{5,6}\b",
        r"\b10\.\d{4,9}/[^\s,;]+",
    ]
    .into_iter()
    .map(|pattern| Regex::new(pattern).expect("valid source identifier pattern"))
    .collect()
});

fn oracle_listing(list: &str) -> Result<String, Failure> {
    let mut rows = Vec::new();
    for row in list.lines() {
        let Some((number, title)) = row.split_once(' ').filter(|(n, _)| {
            n.strip_prefix('#')
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        }) else {
            rows.push(row.to_owned());
            continue;
        };
        let mut ids = BTreeSet::new();
        for pattern in SOURCE_IDS.iter() {
            for found in pattern.find_iter(title) {
                let matched = found.map_err(|error| (1, error.to_string()))?.as_str();
                ids.insert(matched.trim_end_matches([')', ':', '.', ',', ';']));
            }
        }
        let label = if ids.is_empty() {
            title.chars().take(70).collect()
        } else {
            ids.into_iter().collect::<Vec<_>>().join(", ")
        };
        rows.push(format!("{number} {label}"));
    }
    Ok(rows.join("\n"))
}

fn calendar_window(text: &str, today: NaiveDate) -> Result<String, Failure> {
    let generated;
    let period = if text.is_empty() {
        let previous = today
            .with_day(1)
            .and_then(|d| d.pred_opt())
            .ok_or((1, "invalid calendar date".into()))?;
        generated = format!("{}-{}", previous.format("%y%m"), today.format("%y%m"));
        &generated
    } else {
        text
    };
    let (first, last) = period.split_once('-').unwrap_or((period, period));
    let endpoint = |s: &str| -> Result<u16, Failure> {
        if s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(s.parse().expect("four decimal digits fit in u16"));
        }
        Err((
            13,
            format!("WINDOW must be YYMM or YYMM-YYMM, got '{period}'"),
        ))
    };
    let start = endpoint(first)?;
    let end = endpoint(last)?;
    match classify_window(start, end) {
        Window::Reversed => return Err((13, format!("WINDOW end {last} precedes start {first}"))),
        Window::InvalidMonth => return Err((1, "month must be in 1..12".into())),
        Window::Valid => {}
    }
    let name = |value: u16| {
        NaiveDate::from_ymd_opt(2000 + i32::from(value / 100), u32::from(value % 100), 1)
            .expect("validated month")
            .format("%B %Y")
            .to_string()
    };
    if start == end {
        Ok(format!("{} (arXiv identifiers {first}.*)", name(start)))
    } else {
        Ok(format!(
            "{} to {} (arXiv identifiers {first}.* to {last}.*)",
            name(start),
            name(end)
        ))
    }
}

fn render(args: &[OsString]) -> Result<(), Failure> {
    if !(2..=4).contains(&args.len()) || args[0].is_empty() || args[1].is_empty() {
        return Err((10, USAGE.into()));
    }
    let string = |i: usize| {
        args.get(i)
            .map(|arg| arg.to_str().ok_or((1, "invalid UTF-8 argument".into())))
            .transpose()
    };
    let seat = string(0)?.expect("seat required");
    let output = PathBuf::from(&args[1]);
    let track = string(2)?.filter(|s| !s.is_empty()).unwrap_or("deep");
    let window = string(3)?.unwrap_or("");
    let mut text = match track {
        "quick" => QUICK.replace(
            "__WINDOW__",
            &calendar_window(window, Local::now().date_naive())?,
        ),
        "deep" if window.is_empty() => DEEP.to_owned(),
        "deep" => return Err((13, "WINDOW applies only to the quick track".into())),
        _ => return Err((13, format!("TRACK must be deep or quick, got '{track}'"))),
    };
    command("git", &["fetch", "-q", "origin", "dev"])?;
    let sha = command("git", &["rev-parse", "origin/dev"])?;
    let sha = sha.trim_end_matches('\n');
    let mut listing = open_issues()?;
    if seat.starts_with("nyxid-oracle:") {
        listing = oracle_listing(&listing)?;
        text = text.replace(
            "Open preregistration issues (number and title, one per line):",
            "Open preregistration issues (number, then the source identifiers its title names, or its title cut to 70 characters):",
        );
    }
    text = text
        .replace("__SEAT_ID__", seat)
        .replace("__SHA__", sha)
        .replace("__OPEN_PREREGISTRATIONS__", &listing);
    fs::write(&output, &text).map_err(|error| (1, format!("{}: {error}", output.display())))?;
    println!(
        "RENDERED track={track} out={} sha={sha} bytes={}",
        output.display(),
        text.len()
    );
    Ok(())
}

fn main() -> ExitCode {
    match render(&env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err((status, error)) => {
            eprintln!("trureturing-search-brief: {error}");
            ExitCode::from(status)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_windows_cover_calendar_rollover_and_invalid_ranges() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert_eq!(
            calendar_window("", today).unwrap(),
            "December 2025 to January 2026 (arXiv identifiers 2512.* to 2601.*)"
        );
        assert_eq!(
            calendar_window("2601-2601", today).unwrap(),
            "January 2026 (arXiv identifiers 2601.*)"
        );
        for (input, status) in [
            ("251-2601", 13),
            ("2601-2512", 13),
            ("2600", 1),
            ("2613", 1),
        ] {
            assert_eq!(calendar_window(input, today).unwrap_err().0, status);
        }
    }

    #[test]
    fn oracle_titles_use_sorted_identifiers_and_unicode_fallback() {
        let raw = format!(
            "#9 A123456 MO 123456 2412.00001 math.PR/0501234 10.1000/abc). A123456\n#11 {}",
            "甲".repeat(80)
        );
        assert_eq!(
            oracle_listing(&raw).unwrap(),
            format!(
                "#9 10.1000/abc, 2412.00001, A123456, MO 123456, math.PR/0501234\n#11 {}",
                "甲".repeat(70)
            )
        );
        assert_eq!(oracle_listing("(none)").unwrap(), "(none)");
    }
}
