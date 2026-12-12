use crate::policy::report_unavailable_query;
use std::env;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CHECKS: &str = r#".[] | "pr             #\(.number) draft=\(.isDraft) \(.state)\nchecks         [\([.statusCheckRollup[]? | (.conclusion // .state)] | join(","))]""#;

fn git(tree: &Path, args: &[&str]) -> Vec<u8> {
    let mut output = Command::new("git")
        .arg("-C")
        .arg(tree)
        .args(args)
        .output()
        .map(|result| result.stdout)
        .unwrap_or_default();
    while output.last() == Some(&b'\n') {
        output.pop();
    }
    output
}

fn nonempty(name: &str) -> Option<std::ffi::OsString> {
    env::var_os(name).filter(|value| !value.is_empty())
}

fn display(host: &Path, lane: &str, out: &mut impl Write) -> io::Result<()> {
    let tree = nonempty("LANE_WORKTREE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = nonempty("HOME").unwrap_or_default();
            PathBuf::from(home).join(format!("trureturing-op-{lane}"))
        });
    let branch = nonempty("LANE_BRANCH").unwrap_or_else(|| format!("lane/math/op-{lane}").into());
    writeln!(out, "lane           {lane}")?;
    out.write_all(b"branch         ")?;
    out.write_all(branch.as_encoded_bytes())?;
    out.write_all(b"\nworktree       ")?;
    out.write_all(tree.as_os_str().as_encoded_bytes())?;
    out.write_all(b"\n")?;
    if tree.is_dir() {
        out.write_all(b"head           ")?;
        out.write_all(&git(&tree, &["rev-parse", "HEAD"]))?;
        let clean = git(&tree, &["status", "--porcelain"]).is_empty();
        writeln!(out, "\nclean          {}", if clean { "yes" } else { "no" })?;
    } else {
        writeln!(out, "head           (no worktree)")?;
    }
    let remote = Command::new("git")
        .arg("-C")
        .arg(host)
        .args(["ls-remote", "origin"])
        .arg(&branch)
        .output()
        .map(|result| result.stdout)
        .unwrap_or_default();
    out.write_all(b"remote         ")?;
    let mut first = true;
    for line in remote
        .split(|ch| *ch == b'\n')
        .filter(|line| !line.is_empty())
    {
        if !first {
            out.write_all(b"\n")?;
        }
        out.write_all(line.split(|ch| *ch == b'\t').next().unwrap_or_default())?;
        first = false;
    }
    out.write_all(b"\n")?;
    let query = Command::new("gh")
        .args(["pr", "list", "--head"])
        .arg(branch)
        .args([
            "--json",
            "number,isDraft,state,statusCheckRollup",
            "--jq",
            CHECKS,
        ])
        .stderr(Stdio::null())
        .output();
    if let Ok(available) = &query {
        out.write_all(&available.stdout)?;
    }
    if report_unavailable_query(
        query.is_ok(),
        query.as_ref().is_ok_and(|output| output.status.success()),
    ) {
        writeln!(out, "pr             (gh query unavailable)")?;
    }
    Ok(())
}

pub fn run(args: &[String]) -> u8 {
    let [host, lane, ..] = args else {
        eprintln!("lane: usage: trureturing-research-deposit --lane-status HOST LANE");
        return 2;
    };
    if host.is_empty() || lane.is_empty() {
        eprintln!("lane: usage: trureturing-research-deposit --lane-status HOST LANE");
        return 2;
    }
    match display(Path::new(host), lane, &mut io::stdout().lock()) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("lane: {error}");
            1
        }
    }
}
