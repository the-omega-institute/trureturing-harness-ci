use crate::{git_value, policy, tool_available};
use std::env;
use std::path::Path;
use std::process::{Command, Stdio};

fn section(bytes: &[u8], limit: usize) -> bool {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<_> = text.lines().take(limit).collect();
    let found = lines.join("\n");
    if found.is_empty() {
        println!("(none)");
        return false;
    }
    println!("{found}");
    true
}

fn requested_setting(key: &str, fallback: &str) -> String {
    env::var(key)
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.into())
}

fn search_branches(term: &str) -> Vec<u8> {
    let Ok(branches) = Command::new("git")
        .args(["branch", "-r", "--list", "origin/*"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    let mut branches = branches;
    let matches = Command::new("grep")
        .args(["-i", "--", term])
        .stdin(branches.stdout.take().expect("piped branch listing"))
        .output();
    let _ = branches.wait();
    matches.map(|out| out.stdout).unwrap_or_default()
}

pub fn run(terms: impl Iterator<Item = String>) -> Result<u8, String> {
    let mut terms = terms.peekable();
    if terms.peek().is_none() {
        return Err(
            "usage: trureturing-prereg-readings repository-prior-art <term> [<term> ...]".into(),
        );
    }
    if !tool_available("git") {
        return Err("git not found".into());
    }
    let cwd = Path::new(".");
    git_value(cwd, &["rev-parse", "--git-dir"]).map_err(|_| "not inside a git repository")?;
    let base = requested_setting("PRIOR_ART_BASE", "origin/dev");
    git_value(cwd, &["rev-parse", "--verify", "--quiet", &base])
        .map_err(|_| format!("revision '{base}' not found; fetch first"))?;
    let repository = requested_setting("PRIOR_ART_REPO", "the-omega-institute/trureturing");
    let historical_theory = git_value(
        cwd,
        &[
            "ls-tree",
            "-d",
            "--name-only",
            &base,
            "--",
            "docs/develop/theory",
        ],
    )
    .is_ok_and(|p| p == "docs/develop/theory");
    let mut paths = vec!["D5/**", "Blueprint/**", "Library/**"];
    let heading = if historical_theory {
        paths.push("docs/develop/theory/**");
        "D5 / Blueprint / Library / theory"
    } else {
        "D5 / Blueprint / Library"
    };
    let has_gh = tool_available("gh");
    let mut surfaces = 0_u64;
    for term in terms {
        println!("\n=== {term} ===\n--- {base} ({heading}) ---");
        let files = Command::new("git")
            .args(["grep", "-il", "-e", &term, &base, "--"])
            .args(&paths)
            .output();
        let tree_hit = section(&files.map(|out| out.stdout).unwrap_or_default(), 20);
        let pr_hit = if has_gh {
            println!("--- open pull requests ---");
            let result = Command::new("gh")
                .args([
                    "pr",
                    "list",
                    "--repo",
                    &repository,
                    "--state",
                    "open",
                    "--search",
                    &term,
                    "--limit",
                    "10",
                    "--json",
                    "number,title",
                    "-q",
                    r##".[]|"#\(.number) \(.title)""##,
                ])
                .output();
            section(
                &result.map(|out| out.stdout).unwrap_or_default(),
                usize::MAX,
            )
        } else {
            println!("--- open pull requests: SKIPPED, gh not found ---");
            false
        };
        println!("--- remote branches ---");
        let branch_hit = section(&search_branches(&term), 10);
        surfaces += u64::from(policy::prior_art_surfaces(tree_hit, pr_hit, branch_hit));
    }
    println!();
    let code = policy::prior_art_exit(surfaces > 0);
    if code == 3 {
        println!("PRIOR_ART_RESULT outcome=hits surfaces={surfaces}");
        println!("Read them before dispatching. A seat that rediscovers an existing module");
        println!("costs a full seat lifetime and produces a bind-only duplicate.");
    } else {
        println!("PRIOR_ART_RESULT outcome=clear");
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_nonempty_search_surface_counts_once() {
        for mask in 0u8..8 {
            assert_eq!(
                u32::from(policy::prior_art_surfaces(
                    mask & 1 != 0,
                    mask & 2 != 0,
                    mask & 4 != 0
                )),
                mask.count_ones()
            );
        }
        assert!(!section(b"", 20));
        assert!(!section(b"value", 0));
        assert!(section(b"value\nvalue\n", 1));
    }
}
