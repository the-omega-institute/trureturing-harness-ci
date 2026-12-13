use crate::policy::collect_exit;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const STATUS_KEYS: [&str; 4] = [
    "\"status\"",
    "\"reason_code\"",
    "\"carrier_exit\"",
    "\"duration_seconds\"",
];
const SCOPE: [&str; 5] = ["D5/", "Blueprint/", "Golden/", "Reg/", "Evidence/"];
const REPORT: &str = include_str!("collect_envelope.py");

fn git(tree: &Path, args: &[&str]) -> String {
    match Command::new("git")
        .arg("-C")
        .arg(tree)
        .args(args)
        .stderr(Stdio::inherit())
        .output()
    {
        Ok(output) => String::from_utf8_lossy(&output.stdout)
            .trim_end_matches('\n')
            .to_owned(),
        Err(err) => {
            eprintln!("git: {err}");
            String::new()
        }
    }
}

fn show_lines<'a>(lines: impl Iterator<Item = &'a str>, width: usize) {
    for line in lines {
        println!("{}", line.chars().take(width).collect::<String>());
    }
}

fn changes(tree: &Path, base: &str) {
    let range = format!("{base}..HEAD");
    show_lines(git(tree, &["log", "--oneline", &range]).lines(), 110);
    println!("=== non-added paths vs merge-base");
    show_lines(
        git(tree, &["diff", "--name-status", &range])
            .lines()
            .filter(|line| !line.starts_with('A')),
        140,
    );
    println!("=== out-of-scope paths");
    show_lines(
        git(tree, &["diff", "--name-only", &range])
            .lines()
            .filter(|line| !SCOPE.iter().any(|prefix| line.starts_with(prefix))),
        140,
    );
    println!("=== buckets");
    let added = git(tree, &["diff", "--name-only", "--diff-filter=A", &range]);
    let lean_dirs: Vec<_> = added
        .lines()
        .filter(|name| name.starts_with("D5/") && name.ends_with(".lean"))
        .filter_map(|name| name.rsplit_once('/').map(|(dir, _)| dir))
        .collect();
    for dir in lean_dirs.iter().copied().collect::<BTreeSet<_>>() {
        let dev = git(
            tree,
            &["ls-tree", "origin/dev", "--name-only", &format!("{dir}/")],
        );
        let previous = dev.lines().filter(|name| name.ends_with(".lean")).count();
        let new = lean_dirs.iter().filter(|&&parent| parent == dir).count();
        println!("{dir} dev={previous} +branch={new}");
    }
    println!("=== merge-tree");
    let clean = Command::new("git")
        .arg("-C")
        .arg(tree)
        .args(["merge-tree", "--write-tree", "origin/dev", "HEAD"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    println!("{}", if clean { "clean" } else { "CONFLICT" });
}

pub fn run(args: &[String]) -> u8 {
    let tree = Path::new(args.get(1).map(String::as_str).unwrap_or(""));
    let flight = args.first().map(String::as_str).unwrap_or("");
    let attempt = args
        .get(2)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("1");
    let temp = env::var_os("TMPDIR")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/private/tmp".into());
    let dir = Path::new(&temp).join(format!("consensus-rnd/sshx/{flight}/attempt-{attempt}"));
    let status = dir.join("status.json");
    let dot_git = tree.join(".git");
    let exit = collect_exit(
        args.len() >= 2,
        status.is_file(),
        dot_git.is_dir() || dot_git.is_file(),
    );
    match exit {
        64 => eprintln!("COLLECT_USAGE: collect_lane.sh FLIGHT_ID WORKTREE [ATTEMPT]"),
        65 => eprintln!("COLLECT_NO_STATUS={}", dir.display()),
        66 => eprintln!("COLLECT_BAD_WORKTREE={}", tree.display()),
        _ => {}
    }
    if exit != 0 {
        return exit;
    }

    println!("=== status");
    match fs::read_to_string(status) {
        Ok(body) => {
            for line in body
                .split('\n')
                .filter(|line| STATUS_KEYS.iter().any(|key| line.contains(key)))
            {
                print!("{}", line.replace(' ', ""));
            }
        }
        Err(err) => eprintln!("{err}"),
    }
    println!();
    let sentinel = if dir.join("completion.sentinel").is_file() {
        "present"
    } else {
        "ABSENT"
    };
    println!("sentinel={sentinel}");
    let envelope = dir.join("result.json");
    if envelope.is_file() {
        println!("=== envelope");
        // The operator report uses Python's original JSON and scalar formatting.
        crate::execute(
            Command::new("python3")
                .args(["-X", "utf8", "-c", REPORT])
                .arg(envelope),
        );
    } else {
        println!("=== envelope ABSENT");
    }

    println!("=== tree");
    for line in git(tree, &["status", "--porcelain"]).lines().take(5) {
        println!("{line}");
    }
    let branch = git(tree, &["rev-parse", "--abbrev-ref", "HEAD"]);
    println!("branch: {branch}");
    if let Ok(base) = Command::new("git")
        .arg("-C")
        .arg(tree)
        .args(["merge-base", "origin/dev", "HEAD"])
        .output()
    {
        if base.status.success() {
            changes(tree, String::from_utf8_lossy(&base.stdout).trim());
        }
    }
    println!("=== PR");
    crate::execute(Command::new("gh").env_remove("GH_TOKEN").env_remove("GITHUB_TOKEN").args([
        "pr", "list", "--repo", "the-omega-institute/trureturing", "--head", &branch, "--state", "all",
        "--json", "number,state,isDraft,autoMergeRequest,mergeStateStatus", "--jq",
        r#".[]|"\(.number) \(.state) draft=\(.isDraft) auto=\(.autoMergeRequest!=null) \(.mergeStateStatus)""#,
    ]));
    println!("COLLECT_OK");
    0
}
