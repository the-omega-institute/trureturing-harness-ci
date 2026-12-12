use crate::policy;
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::env;
use std::process::Command;

fn github(args: &[&str]) -> Result<String, String> {
    let output = Command::new("gh")
        .args(args)
        .output()
        .map_err(|err| format!("could not execute gh: {err}"))?;
    if !output.status.success() {
        let diagnostic = if output.stderr.is_empty() {
            &output.stdout
        } else {
            &output.stderr
        };
        let detail = String::from_utf8_lossy(diagnostic);
        let tail = detail.trim().lines().last().unwrap_or("no diagnostic");
        let prefix = args.iter().take(2).copied().collect::<Vec<_>>().join(" ");
        return Err(format!(
            "gh {prefix} exited {}: {tail}",
            output.status.code().unwrap_or(-1)
        ));
    }
    String::from_utf8(output.stdout).map_err(|err| err.to_string())
}

fn read_paths(repo: &str, raw: &str, expected: u32) -> Result<Vec<String>, String> {
    let tree: Value = serde_json::from_str(raw)
        .map_err(|err| format!("{repo} tree response is not JSON: {err}"))?;
    if tree["truncated"].as_bool() != Some(false) {
        return Err(format!(
            "{repo} tree is truncated or its truncation flag is absent; a miss would be a false negative"
        ));
    }
    let entries = tree
        .get("tree")
        .ok_or_else(|| format!("{repo} tree response has no 'tree' key"))?
        .as_array()
        .ok_or_else(|| format!("{repo} tree is not an array"))?;
    let paths = entries
        .iter()
        .map(|entry| {
            entry["path"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{repo} tree contains an entry without a path"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !policy::prior_art_coverage(paths.len() as u64, expected) {
        return Err(format!(
            "{repo} returned {} paths against roughly {expected} expected; the corpus changed shape and a miss would mean nothing",
            paths.len()
        ));
    }
    Ok(paths)
}

fn fetch(repo: &str, expected: u32) -> Result<Vec<String>, String> {
    let branch = github(&[
        "repo",
        "view",
        repo,
        "--json",
        "defaultBranchRef",
        "-q",
        ".defaultBranchRef.name",
    ])?;
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(format!("{repo} reported an empty default branch"));
    }
    let raw = github(&[
        "api",
        &format!("repos/{repo}/git/trees/{branch}?recursive=1"),
    ])?;
    read_paths(repo, &raw, expected)
}

fn ids(args: impl Iterator<Item = String>) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    for raw in args {
        let id = raw.trim().to_uppercase();
        if !id
            .strip_prefix('A')
            .is_some_and(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_digit()))
        {
            return Err(format!(
                "not an A-number: '{raw}' (expected A followed by exactly six digits)"
            ));
        }
        ids.push(id);
    }
    if ids.is_empty() {
        return Err(
            "usage: trureturing-prereg-readings prior-art <A-number> [<A-number> ...]".into(),
        );
    }
    Ok(ids)
}

pub fn run(args: impl Iterator<Item = String>) -> Result<u8, String> {
    let ids = ids(args)?;
    let sequencelib =
        env::var("OEIS_SEQUENCELIB_REPO").unwrap_or_else(|_| "provables/sequencelib".into());
    let formal_conjectures = env::var("OEIS_FORMALCONJ_REPO")
        .unwrap_or_else(|_| "google-deepmind/formal-conjectures".into());
    let lean_proofs =
        env::var("OEIS_LEANPROOFS_REPO").unwrap_or_else(|_| "plby/lean-proofs".into());
    let sequence_paths = fetch(&sequencelib, 26336)?;
    let conjecture_paths = fetch(&formal_conjectures, 1733)?;

    let number = Regex::new(r"A[0-9]{6}").unwrap();
    let indexed: HashSet<_> = sequence_paths
        .iter()
        .filter_map(|path| number.find(path).map(|m| m.as_str()))
        .collect();
    if !policy::prior_art_coverage(indexed.len() as u64, 25465) {
        return Err(format!(
            "{sequencelib} exposes {} A-numbers in paths against roughly 25465 expected; its layout changed and a miss would mean nothing",
            indexed.len()
        ));
    }
    let maximum = indexed
        .into_iter()
        .max()
        .expect("coverage requires a nonempty index");
    let concept_module = Regex::new(r"^Sequencelib/[A-Z][A-Za-z]+\.lean$").unwrap();
    let named = sequence_paths
        .iter()
        .filter(|p| concept_module.is_match(p))
        .count();
    let statement = Regex::new(r"^FormalConjectures/OEIS/([0-9]+)\.lean$").unwrap();
    let statements: HashMap<_, _> = conjecture_paths
        .iter()
        .filter_map(|path| {
            let captures = statement.captures(path)?;
            Some((captures.get(1)?.as_str(), path))
        })
        .collect();
    if !policy::prior_art_coverage(statements.len() as u64, 227) {
        return Err(format!(
            "{formal_conjectures} exposes {} OEIS statements against roughly 227 expected; its layout changed and a miss would mean nothing",
            statements.len()
        ));
    }

    let mut hits = 0_u64;
    let mut above_range = 0_u64;
    for id in &ids {
        println!("\n=== {id} ===\n--- {sequencelib} ---");
        let filename = format!("{id}.lean");
        let mut found = false;
        for path in &sequence_paths {
            if path.rsplit('/').next() != Some(filename.as_str()) {
                continue;
            }
            found = true;
            let note = if path.starts_with("Sequencelib/Synthetic/") {
                "machine-synthesised DEFINITION, not a proof"
            } else if path.starts_with("Sequencelib/AISynth/") {
                "AI-synthesised DEFINITION, not a proof"
            } else {
                "curated definition"
            };
            println!("HIT  {path}  [{note}]");
        }
        if found {
            hits += 1;
        } else if id.as_str() > maximum {
            println!(
                "NO SIGNAL  above this corpus range (highest indexed {maximum}); a miss here means nothing"
            );
            above_range += 1;
        } else {
            println!("no indexed path  (range A000004..{maximum}; {named} concept-named");
            println!(
                "                 modules carry A-numbers only in contents and are not searched)"
            );
        }
        println!("--- {formal_conjectures} ---");
        let decimal = id[1..]
            .parse::<u32>()
            .expect("six decimal digits")
            .to_string();
        if let Some(path) = statements.get(decimal.as_str()) {
            println!("HIT  {path}  [open `sorry` statement: written down, not settled]");
            hits += 1;
        } else {
            println!(
                "no indexed path  ({} OEIS statements indexed)",
                statements.len()
            );
        }
        println!("--- {lean_proofs} ---");
        println!("UNKNOWN  no A-number appears in any path of this repository; its file");
        println!("         tree cannot answer the question. Not evidence of absence.");
    }
    let code = policy::prior_art_exit(hits > 0);
    println!();
    if code == 3 {
        println!("RESULT hits={hits} -- read them before dispatching");
    } else {
        println!("RESULT no matching indexed path in any corpus searched.");
        println!("       This does NOT establish absence and does NOT establish novelty:");
        println!("       {lean_proofs} is not searchable by path at all (UNKNOWN);");
        println!("       {named} concept-named sequencelib modules are not searched;");
        if above_range > 0 {
            println!(
                "       {above_range} of the queries sit above the sequencelib range (NO SIGNAL)."
            );
        }
        println!("       Literature outside these three repositories is not consulted here.");
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_each_id_and_normalizes_whitespace_and_case() {
        assert_eq!(
            ids([" a000045 ".into(), "A000000".into()].into_iter()).unwrap(),
            ["A000045", "A000000"]
        );
        for invalid in ["A", "A12345", "A1234567", "A１２３４５６"] {
            assert!(ids(["A000045".into(), invalid.into()].into_iter()).is_err());
        }
        assert!(ids([].into_iter()).is_err());
    }

    #[test]
    fn rejects_incomplete_trees_before_they_can_produce_a_miss() {
        for invalid in [
            r#"{"tree":[]}"#,
            r#"{"truncated":true,"tree":[]}"#,
            r#"{"truncated":false}"#,
            r#"{"truncated":false,"tree":[{}]}"#,
        ] {
            assert!(read_paths("test", invalid, 1).is_err());
        }
        let one = r#"{"truncated":false,"tree":[{"path":"source"}]}"#;
        assert_eq!(read_paths("test", one, 1).unwrap(), ["source"]);
        assert!(read_paths("test", one, 2).is_err());
        assert!(!policy::prior_art_coverage(181, 227));
        assert!(policy::prior_art_coverage(182, 227));
        assert_eq!(policy::prior_art_exit(false), 0);
        assert_eq!(policy::prior_art_exit(true), 3);
    }
}
