use super::{Fixture, Plan};
use std::fs;

const MERGE_BASE: &str = "dbabc1234567890abcdef1234567890abcdef123";

pub fn check(fixture: &Fixture) {
    let root = &fixture.0;
    let attempt = root.join("consensus-rnd/sshx/w72/attempt-1");
    let status = attempt.join("status.json");
    let command = || {
        let mut cmd = fixture.command();
        cmd.arg("--collect-lane")
            .env("GH_TOKEN", "test")
            .env("GITHUB_TOKEN", "test");
        cmd
    };
    let refused = |args: &[&str], code, error: &str| {
        Plan::default().run(root, command().args(args), code, "", error);
    };
    refused(
        &[],
        64,
        "COLLECT_USAGE: collect_lane.sh FLIGHT_ID WORKTREE [ATTEMPT]\n",
    );
    let lane = root.join("lane");
    let registered = root.join("registered");
    fs::create_dir_all(lane.join(".git")).unwrap();
    fs::create_dir(&registered).unwrap();
    fs::write(
        registered.join(".git"),
        "gitdir: ../lane/.git/worktrees/registered\n",
    )
    .unwrap();
    let linked = ["w72", registered.to_str().unwrap()];
    let missing = format!("COLLECT_NO_STATUS={}\n", attempt.display());
    refused(&linked, 65, &missing);
    fs::create_dir_all(&attempt).unwrap();
    fs::write(
        status,
        "{\n  \"status\": \"COMPLETE\",\n  \"carrier_exit\": 0\n}",
    )
    .unwrap();
    refused(
        &["w72", root.to_str().unwrap()],
        66,
        &format!("COLLECT_BAD_WORKTREE={}\n", root.display()),
    );

    let report = |args: &[&str], branch: &str, envelope: &str, conflict: bool| {
        let mut plan = Plan::default();
        let tree = args[1];
        plan.step(&["git", "-C", tree, "status", "--porcelain"], "", 0);
        plan.step(
            &["git", "-C", tree, "rev-parse", "--abbrev-ref", "HEAD"],
            &format!("{branch}\n"),
            0,
        );
        plan.step(
            &["git", "-C", tree, "merge-base", "origin/dev", "HEAD"],
            &format!("{MERGE_BASE}\n"),
            0,
        );
        let range = format!("{MERGE_BASE}..HEAD");
        plan.step(
            &["git", "-C", tree, "log", "--oneline", &range],
            "adc1234 New atom\n",
            0,
        );
        plan.step(
            &["git", "-C", tree, "diff", "--name-status", &range],
            "A\tD5/Test/Atom.lean\nM\tREADME\n",
            0,
        );
        plan.step(
            &["git", "-C", tree, "diff", "--name-only", &range],
            "D5/Test/Atom.lean\nREADME\n",
            0,
        );
        plan.step(
            &[
                "git",
                "-C",
                tree,
                "diff",
                "--name-only",
                "--diff-filter=A",
                &range,
            ],
            "D5/Test/Atom.lean\n",
            0,
        );
        plan.step(
            &[
                "git",
                "-C",
                tree,
                "ls-tree",
                "origin/dev",
                "--name-only",
                "D5/Test/",
            ],
            "",
            0,
        );
        plan.step(
            &[
                "git",
                "-C",
                tree,
                "merge-tree",
                "--write-tree",
                "origin/dev",
                "HEAD",
            ],
            "ignored tree\n",
            i32::from(conflict),
        );
        plan.step(&["gh","pr","list","--repo","the-omega-institute/trureturing","--head",branch,"--state","all",
                   "--json","number,state,isDraft,autoMergeRequest,mergeStateStatus","--jq",
                   r#".[]|"\(.number) \(.state) draft=\(.isDraft) auto=\(.autoMergeRequest!=null) \(.mergeStateStatus)""#], "issue 42 merged\n", 0);
        let merge = if conflict { "CONFLICT" } else { "clean" };
        let expected = format!(
            "=== status\n\"status\":\"COMPLETE\",\"carrier_exit\":0\n{envelope}\
             === tree\nbranch: {branch}\nadc1234 New atom\n\
             === non-added paths vs merge-base\nM\tREADME\n\
             === out-of-scope paths\nREADME\n=== buckets\nD5/Test dev=0 +branch=1\n\
             === merge-tree\n{merge}\n=== PR\nissue 42 merged\nCOLLECT_OK\n"
        );
        plan.run(root, command().args(args), 0, &expected, "");
    };
    report(
        &linked,
        "linked",
        "sentinel=ABSENT\n=== envelope ABSENT\n",
        false,
    );
    fs::write(attempt.join("completion.sentinel"), []).unwrap();
    let literal = r#"{"conclusion":{"lane":"w72","atoms":[
        {"atom_id":"A","outcome":"ejected","notes":"needs review","known_source_defects":["δ"],"clause_matrix":[1,2]}]}}"#;
    let escaped = literal.replace('δ', r"\u03b4");
    assert_ne!(literal, escaped);
    let envelope = concat!(
        "sentinel=present\n=== envelope\nlane w72 branch None base None pr null\n",
        "lean None scribe None mt None gate None door_closed None\n",
        "  A ejected   \n     needs review\n     clause_matrix rows: 2 | tautology_check: None\n",
        "routing_check: null\nksd: [[\"δ\"]]\n"
    );
    for result in [literal, &escaped] {
        fs::write(attempt.join("result.json"), result).unwrap();
        report(
            &["w72", lane.to_str().unwrap(), "1"],
            "collection",
            envelope,
            false,
        );
    }
    report(&linked, "linked", envelope, true);
    refused(
        &["w72", linked[1], "2"],
        65,
        &format!(
            "COLLECT_NO_STATUS={}\n",
            attempt.with_file_name("attempt-2").display()
        ),
    );
    report(&linked, "linked", envelope, false);
    println!(
        "collect: refusal order, linked and ordinary trees, envelope, conflict and recovery passed"
    );
}
