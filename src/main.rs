mod policy;

use regex::{RegexSet, RegexSetBuilder};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::ffi::OsString;
use std::fs;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
struct Contract {
    #[serde(rename = "CI_UNITS")]
    lines: Vec<String>,
    units: BTreeMap<String, serde_json::Value>,
}

fn patterns(lines: &[String], exclude: bool) -> Result<RegexSet> {
    let mut expressions = Vec::new();
    for line in lines.iter().filter(|line| line.starts_with('!') == exclude) {
        let pattern = line.strip_prefix('!').unwrap_or(line);
        if pattern.is_empty()
            || pattern == "!"
            || pattern
                .chars()
                .any(|ch| ch.is_ascii_control() || "[]{}()|\\@".contains(ch))
        {
            return Err(format!("unsupported CI pattern {line:?}").into());
        }
        let mut expression = String::from(r"\A");
        for ch in pattern.chars() {
            match ch {
                '*' => expression.push_str(".*"),
                '?' => expression.push('.'),
                literal => expression.push_str(&regex::escape(&literal.to_string())),
            }
        }
        expression.push_str(r"\z");
        expressions.push(expression);
    }
    Ok(RegexSetBuilder::new(expressions)
        .dot_matches_new_line(true)
        .build()?)
}

fn filemap_patterns(contract: Contract) -> Result<(RegexSet, RegexSet)> {
    let mut sections = BTreeMap::new();
    let mut current = None;
    for line in contract
        .lines
        .iter()
        // The host parses each string with Python's splitlines() and strip().
        .flat_map(|line| {
            line.split([
                '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
                '\u{2029}',
            ])
        })
        .map(|line| line.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{1f}'))
    {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let name = line
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .ok_or("invalid section")?;
            if name != "*"
                && !name.split('-').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                })
            {
                return Err(format!("invalid section {line:?}").into());
            }
            if sections.insert(name, BTreeSet::new()).is_some() {
                return Err(format!("duplicate section {name}").into());
            }
            current = Some(name);
        } else if !sections
            .get_mut(current.ok_or("pattern before section")?)
            .unwrap()
            .insert(line.to_owned())
        {
            return Err(format!("duplicate pattern {line:?}").into());
        }
    }
    let shared = sections.remove("*").unwrap_or_default();
    if shared.iter().any(|line| line.starts_with('!')) {
        return Err("shared exclusions are unsupported".into());
    }
    if !sections.contains_key("current")
        || contract.units.contains_key("current")
        || sections.len() != contract.units.len() + 1
        || !contract
            .units
            .keys()
            .all(|unit| sections.contains_key(unit.as_str()))
    {
        return Err("unit definitions and sections differ".into());
    }
    let mut rules = sections.remove("filemap").ok_or("missing FILEMAP unit")?;
    rules.extend(shared);
    if !rules.iter().any(|line| !line.starts_with('!')) {
        return Err("FILEMAP has no include".into());
    }
    let lines: Vec<_> = rules.into_iter().collect();
    Ok((patterns(&lines, false)?, patterns(&lines, true)?))
}

fn changed_paths(bytes: &[u8]) -> Result<Vec<&str>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let list = std::str::from_utf8(
        bytes
            .strip_suffix(&[0])
            .ok_or("unterminated changed path list")?,
    )?;
    let paths: Vec<_> = list.split('\0').collect();
    if paths
        .iter()
        .any(|path| path.split('/').any(|part| matches!(part, "" | "." | "..")))
    {
        return Err("invalid relative changed path".into());
    }
    Ok(paths)
}

fn run(args: &[OsString]) -> Result<()> {
    let [command, contract_path, paths_path] = args else {
        return Err("usage: trureturing-ci select-filemap CONTRACT CHANGED_PATHS".into());
    };
    if command != "select-filemap" {
        return Err("unknown CI operation".into());
    }
    let contract: Contract = serde_json::from_slice(&fs::read(contract_path)?)?;
    let (include, exclude) = filemap_patterns(contract)?;
    let manifest = fs::read(paths_path)?;
    let observations: Vec<_> = changed_paths(&manifest)?
        .into_iter()
        .map(|path| (include.is_match(path), exclude.is_match(path)))
        .collect();
    println!("{}", policy::selects_path(&observations));
    Ok(())
}

fn main() {
    if let Err(error) = run(&std::env::args_os().skip(1).collect::<Vec<_>>()) {
        eprintln!("FILEMAP selector: {error}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(rules: &[&str], manifest: &[u8]) -> Result<bool> {
        let contract: Contract = serde_json::from_value(serde_json::json!({
            "CI_UNITS": rules,
            "units": {"filemap": {}}
        }))?;
        let (includes, excludes) = filemap_patterns(contract)?;
        let observations: Vec<_> = changed_paths(manifest)?
            .into_iter()
            .map(|path| (includes.is_match(path), excludes.is_match(path)))
            .collect();
        Ok(policy::selects_path(&observations))
    }

    const RULES: &[&str] = &[
        "[*]",
        "Meta/ci-units.json",
        "[current]",
        "*",
        "[filemap]",
        "D5/*.lean",
        "docs/?.md",
        "!D5/generated/*",
    ];

    #[test]
    fn applies_shared_paths_and_scoped_exclusions() -> Result<()> {
        assert!(selected(RULES, b"Meta/ci-units.json\0")?);
        assert!(selected(RULES, b"D5/S3/Results.lean\0")?);
        assert!(!selected(RULES, b"D5/generated/X.lean\0README.md\0")?);
        assert!(selected(RULES, b"D5/generated/X.lean\0D5/Kept.lean\0")?);
        assert!(!selected(RULES, b"")?);
        Ok(())
    }

    #[test]
    fn honors_the_host_contract_line_boundaries() -> Result<()> {
        for boundary in [
            "\r", "\r\n", "\u{b}", "\u{c}", "\u{1c}", "\u{1d}", "\u{1e}", "\u{85}", "\u{2028}",
            "\u{2029}",
        ] {
            let contract =
                format!("[current]{boundary}*{boundary}[filemap]{boundary}D5/*.lean\u{1f}");
            assert!(selected(&[&contract], b"D5/Proof.lean\0")?);
            assert!(!selected(&[&contract], b"README.md\0")?);
        }
        Ok(())
    }

    #[test]
    fn matches_one_unicode_character_and_literal_regex_punctuation() -> Result<()> {
        assert!(selected(RULES, "docs/数.md\0".as_bytes())?);
        assert!(!selected(RULES, "docs/数字.md\0".as_bytes())?);
        assert!(!selected(RULES, b"docs/xAmd\0")?);
        assert!(selected(RULES, b"D5/A\nB.lean\0")?);
        Ok(())
    }

    #[test]
    fn rejects_unusable_inputs() {
        for manifest in [
            &b"not-terminated"[..],
            b"/absolute\0",
            b"x/../y\0",
            b"x//y\0",
            b"\xff\0",
        ] {
            assert!(selected(RULES, manifest).is_err());
        }
        for rules in [
            &["[current]", "*"][..],
            &["[*]", "!x", "[current]", "*", "[filemap]", "*"],
            &["[current]", "*", "[filemap]", "*", "[filemap]", "*"],
            &["[current]", "*", "[filemap]", "!x"],
            &["[current]", "*", "[filemap]", ".{rs,py}"],
        ] {
            assert!(selected(rules, b"x\0").is_err());
        }
    }
}
