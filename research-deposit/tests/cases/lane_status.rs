use super::{Fixture, Plan};
use std::{env, fs, os::unix::fs::symlink};

const SHA: &str = "4f028bc0073688eea523fb864e02dfe8b62ac211";
const READING: &str = "pr             #42 draft=true OPEN\nchecks         [SUCCESS,,SKIPPED]\n";

pub fn check(fixture: &Fixture) {
    let root = &fixture.0;
    let host = root.join("host");
    fs::create_dir(&host).unwrap();
    let tree = root.join("research tree");
    fs::create_dir(&tree).unwrap();
    let removed = root.join("removed");
    let gh = root.join("commands/gh");
    for (path, branch, clean, reading, query) in [
        (&tree, "topic", Some("yes"), READING, Some(0)),
        (&tree, "topic", Some("no"), "", Some(0)),
        (&removed, "deleted", None, "", Some(0)),
        (&removed, "topic", None, "partial\n", Some(1)),
        (&removed, "deleted", None, "", None),
        (&tree, "topic", Some("yes"), READING, Some(0)),
    ] {
        let path = path.to_str().unwrap();
        let mut plan = Plan::default();
        let mut expected =
            format!("lane           sample\nbranch         {branch}\nworktree       {path}\n");
        if let Some(clean) = clean {
            plan.step(
                &["git", "-C", path, "rev-parse", "HEAD"],
                &format!("{SHA}\n"),
                0,
            );
            let dirty = if clean == "yes" { "" } else { "?? reading\n" };
            plan.step(&["git", "-C", path, "status", "--porcelain"], dirty, 0);
            expected += &format!("head           {SHA}\nclean          {clean}\n");
        } else {
            expected += "head           (no worktree)\n";
        }
        let (remote, refs) = if branch == "topic" {
            (SHA, format!("{SHA}\trefs/heads/topic\n"))
        } else {
            ("", String::new())
        };
        plan.step(
            &[
                "git",
                "-C",
                host.to_str().unwrap(),
                "ls-remote",
                "origin",
                branch,
            ],
            &refs,
            0,
        );
        expected += &format!("remote         {remote}\n{reading}");
        if let Some(code) = query {
            plan.step(&["gh","pr","list","--head",branch,"--json","number,isDraft,state,statusCheckRollup","--jq",
                r#".[] | "pr             #\(.number) draft=\(.isDraft) \(.state)\nchecks         [\([.statusCheckRollup[]? | (.conclusion // .state)] | join(","))]""#], reading, code);
            if code != 0 {
                expected += "pr             (gh query unavailable)\n";
            }
        } else {
            fs::remove_file(&gh).unwrap();
        }
        plan.run(
            root,
            fixture
                .command()
                .current_dir(&host)
                .env("MOCK_CWD", "host")
                .arg("--lane-status")
                .arg(&host)
                .arg("sample")
                .env("LANE_WORKTREE", path)
                .env("LANE_BRANCH", branch),
            0,
            &expected,
            "",
        );
        if query.is_none() {
            symlink(env::current_exe().unwrap(), &gh).unwrap();
        }
    }
    println!("lane status: clean, dirty, reclaimed, failed and missing gh, recovery passed");
}
