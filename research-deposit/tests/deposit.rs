mod cases;

use cases::{Fixture, Plan};
use std::{collections::BTreeMap, env, fs, os::unix::fs::PermissionsExt, path::Path};

const REPORT: &str = ".lake/build/stratalint/scoped-lean-report.json";
const STATE: &str = "Golden/Frozen/state/Subject.lean.json";
const FROZEN: &str = "{\"statement_id\":\"subject\"}\n";
// Synthetic object names are separate from the serialized trees.
const BASE: &str = "abc1234000000000000000000000000000000000";
const DEPOSIT: &str = "abc5678000000000000000000000000000000000";
const HEAD: &str = "refs/heads/research";
const DEV: &str = "origin/refs/heads/dev";
const REMOTE: &str = "origin/refs/heads/research";
const PROFILES: [&str; 4] = [
    "research-worktree",
    "research-header-check",
    "frozen-membership",
    "research-deposit-ledger",
];

fn files(dir: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, tree: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                walk(root, &path, tree);
            } else {
                assert!(kind.is_file());
                assert_eq!(entry.metadata().unwrap().permissions().mode() & 0o111, 0);
                tree.insert(
                    path.strip_prefix(root).unwrap().to_str().unwrap().into(),
                    fs::read_to_string(path).unwrap(),
                );
            }
        }
    }
    let mut tree = BTreeMap::new();
    walk(dir, dir, &mut tree);
    tree
}

// Persist the generated files, index, local tree and delivered ref independently.
fn apply(root: &Path, argv: &[String], code: i32) -> Option<String> {
    let write = |path: &str, body: &str| {
        fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    };
    match (argv[0].as_str(), argv[1].as_str()) {
        ("make", "lean-report-scoped") if code == 0 => write(REPORT, "{}\n"),
        ("make", "--no-print-directory") => {
            assert_eq!(fs::read_to_string(REPORT).unwrap(), "{}\n");
            if env::var("CASE").unwrap() != "missing" {
                write(STATE, FROZEN);
            }
        }
        ("make", "emit") if code == 0 => {
            fs::copy("prose.cs", "prose.md").unwrap();
        }
        ("git", "rev-parse") if argv[2] != "--abbrev-ref" => {
            let reference = match argv.last().unwrap().as_str() {
                "HEAD" => HEAD,
                "origin/dev" => DEV,
                arg => panic!("unexpected ref {arg}"),
            };
            let id = fs::read_to_string(root.join(reference)).unwrap();
            let width = if argv[2] == "--short" { 7 } else { id.len() };
            return Some(format!("{}\n", &id[..width]));
        }
        ("git", "add") => {
            fs::write(
                root.join("index"),
                serde_json::to_vec(&files(Path::new("."))).unwrap(),
            )
            .unwrap();
        }
        ("git", "commit") => {
            let head = fs::read_to_string(root.join(HEAD)).unwrap();
            let index = fs::read(root.join("index")).unwrap();
            let unchanged = index == fs::read(root.join(&head)).unwrap();
            assert_eq!(code, i32::from(unchanged));
            if !unchanged {
                assert_eq!(head, BASE);
                assert!(!root.join(DEPOSIT).exists());
                fs::write(root.join(DEPOSIT), index).unwrap();
                fs::write(root.join(HEAD), DEPOSIT).unwrap();
            }
        }
        ("git", "-c") => {
            assert_eq!(env::var("GIT_TERMINAL_PROMPT").as_deref(), Ok("0"));
            if code == 0 {
                let branch = format!("refs/heads/{}", argv.last().unwrap());
                fs::copy(root.join(&branch), root.join("origin").join(&branch)).unwrap();
            }
        }
        _ => {}
    }
    None
}

fn provider(
    plan: &mut Plan,
    profile: &str,
    package: &str,
    tree: &str,
    args: &[&str],
    reply: &str,
    code: i32,
) {
    plan.step(
        &[
            "mise",
            "--quiet",
            "config",
            "get",
            "--file",
            &format!("{profile}/mise.toml"),
            &format!("tools.\"http:{package}\".version"),
        ],
        "1.0\n",
        0,
    );
    let mut call = vec!["mise", "--quiet", "-C", profile, "exec"];
    let pin = format!("http:{package}@1.0");
    call.extend([pin.as_str(), "--", "/usr/bin/env", "-C", tree, package]);
    call.extend_from_slice(args);
    plan.step(&call, reply, code);
}

// Exercise the operator through its public command. A directory may be known
// before a first installation or remain after the program is withdrawn.
fn header(plan: &mut Plan, tree: &str, mode: &str) -> (i32, &'static str) {
    const PROFILE: &str = "Meta/research-header-check";
    const PIN: &str = "0.1.0-alpha.1.pr.1137";
    const INVALID: &str = "invalid research header installation selection\n";
    let version = match mode {
        "empty-pin" => "",
        "alias" => "latest",
        "prefix" => "0.1",
        _ => PIN,
    };
    plan.step(
        &[
            "mise",
            "--quiet",
            "config",
            "get",
            "--file",
            &format!("{PROFILE}/mise.toml"),
            "tools.\"http:trureturing-admission\".version",
        ],
        &format!("{version}\n"),
        0,
    );
    if version != PIN {
        return (1, "expected a full research header release version\n");
    }

    let dir = format!("/selected tools/http-trureturing-admission/{PIN}");
    let mut row = serde_json::json!({
        "source": {"path": format!("{tree}/{PROFILE}/mise.toml")},
        "requested_version": PIN,
        "version": PIN,
        "install_path": dir,
        "installed": mode != "first-use"
    });
    match mode {
        "other-profile" => row["source"]["path"] = "/elsewhere/mise.toml".into(),
        "other-request" => row["requested_version"] = "latest".into(),
        "other-version" => row["version"] = "0.1.0-alpha.1.pr.1013".into(),
        "other-dir" => row["install_path"] = format!("{dir}0").into(),
        "other-tool" => row["install_path"] = format!("/other/{PIN}").into(),
        "relative" => row["install_path"] = dir[1..].into(),
        "parent" => row["install_path"] = format!("/elsewhere/..{dir}").into(),
        _ => {}
    }
    let reply = match mode {
        "no-selection" => "[]".to_owned(),
        "multiple" => format!("[{row},{row}]"),
        "bad-json" => "[".to_owned(),
        _ => format!("[{row}]"),
    };
    plan.step(
        &[
            "mise",
            "--quiet",
            "-C",
            PROFILE,
            "ls",
            "--current",
            "--json",
            "http:trureturing-admission",
        ],
        &reply,
        i32::from(mode == "lookup-failure"),
    );
    let code = match mode {
        "lookup-failure" => return (1, "research header lookup failed\n"),
        "other-profile" | "other-request" | "other-version" | "other-dir" | "other-tool"
        | "relative" | "parent" | "no-selection" | "multiple" | "bad-json" => return (1, INVALID),
        "withdrawn" => 127,
        "header" => 1,
        _ => 0,
    };
    plan.step(
        &[
            "mise",
            "--quiet",
            "-C",
            PROFILE,
            "exec",
            &format!("http:trureturing-admission@{PIN}"),
            "--",
            "/usr/bin/env",
            "-C",
            tree,
            &format!("{dir}/trureturing-admission"),
            "header-check",
            "Subject.lean",
        ],
        "",
        code,
    );
    (code, "")
}

#[derive(Debug)]
enum Caller {
    Worktree,
    External,
}

fn deposit(mode: &str, code: i32, caller: Caller) {
    let fixture = Fixture::new();
    let root = &fixture.0;
    let tree = root.join("research tree");
    for name in PROFILES {
        let dir = tree.join("Meta").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("mise.toml"), "[tools]\n").unwrap();
    }
    fs::write(tree.join("Subject.lean"), "-- research fixture\n").unwrap();
    fs::create_dir_all(root.join("Meta/research-worktree")).unwrap();
    fs::write(root.join("Meta/research-worktree/mise.toml"), "[tools]\n").unwrap();
    for path in ["prose.cs", "prose.md"] {
        fs::write(tree.join(path), "old\n").unwrap();
    }
    let before = files(&tree);
    fs::create_dir_all(root.join("refs/heads")).unwrap();
    fs::create_dir_all(root.join("origin/refs/heads")).unwrap();
    fs::write(root.join(BASE), serde_json::to_vec(&before).unwrap()).unwrap();
    fs::write(root.join(HEAD), BASE).unwrap();
    fs::write(root.join(DEV), BASE).unwrap();
    fs::write(tree.join("prose.cs"), "new\n").unwrap();
    let trailer = root.join("trailer");
    fs::write(&trailer, "Research-Input: controlled\n").unwrap();
    let anchor = match caller {
        Caller::Worktree => &tree,
        Caller::External => root,
    };
    println!("deposit caller: {caller:?}, case: {mode}");
    run(&fixture, &before, anchor, mode, code);
    if code != 0 || mode == "push" {
        // Clear only the injected fault. Keep the caller, worktree, index and refs.
        let retry = if mode == "push" {
            "retry-push"
        } else {
            "retry"
        };
        run(&fixture, &before, anchor, retry, 0);
        println!("deposit {mode}: recovered in the same worktree");
    }
}

fn run(fixture: &Fixture, before: &BTreeMap<String, String>, anchor: &Path, mode: &str, code: i32) {
    let root = &fixture.0;
    let tree = root.join("research tree");
    let retry_push = mode == "retry-push";
    let start = if retry_push { DEPOSIT } else { BASE };
    assert_eq!(fs::read_to_string(root.join(HEAD)).unwrap(), start);
    assert!(!root.join(REMOTE).exists());
    let mut cmd = fixture.command();
    cmd.env("CASE", mode)
        .env("MOCK_CWD", "research tree")
        .arg(&tree)
        .args(["Subject", "research", "Deposit changes"])
        .arg(root.join("trailer"));
    let tree = tree.to_str().unwrap();
    let mut plan = Plan::default();
    let mut expected = String::new();
    let mut error = String::new();
    let mut generated = before.clone();
    generated.insert("prose.cs".into(), "new\n".into());
    cmd.current_dir(anchor);
    let anchor = anchor.to_str().unwrap();
    let foreign = mode == "foreign";
    let reply = if foreign {
        r#"{"common_dir":"actual","expected_common_dir":"wanted"}"#
    } else {
        r#"{"common_dir":"actual","expected_common_dir":"actual"}"#
    };
    provider(
        &mut plan,
        &format!("{anchor}/Meta/research-worktree"),
        "chrono-worktree",
        tree,
        &["require-common-dir", "--anchor", anchor, "--path", tree],
        reply,
        i32::from(foreign),
    );

    'stages: {
        if foreign {
            error =
                format!("BASE_CHECK_FOREIGN_CLONE path={tree} common-dir=actual expected=wanted\n");
            expected += "LAND_ABORT_FOREIGN_CLONE\n";
            break 'stages;
        }
        plan.step(
            &["df", "-g", "/System/Volumes/Data"],
            "volume 200 150 50\n",
            0,
        );
        plan.step(&["date", "+%T"], "11:12:13\n", 0);
        plan.step(&["git", "rev-parse", "--short", "HEAD"], "", 0);
        plan.step(
            &["git", "rev-parse", "--abbrev-ref", "HEAD"],
            "research\n",
            0,
        );
        plan.step(&["git", "fetch", "-q", "origin", "dev"], "", 0);
        plan.step(&["git", "merge", "-q", "--no-edit", "origin/dev"], "", 0);
        plan.step(&["git", "rev-parse", "--short", "HEAD"], "", 0);
        plan.step(&["git", "rev-parse", "--short", "origin/dev"], "", 0);
        plan.step(
            &["git", "merge-base", "--is-ancestor", "origin/dev", "HEAD"],
            "",
            i32::from(mode == "ancestry"),
        );
        let short = &start[..7];
        expected += &format!("BASE_CHECK_OK path={tree} common-dir=actual free-gi=50\n\
            LAND_START=11:12:13 HEAD0={short} BRANCH=research\nMERGE_DEV_EXIT=0 HEAD1={short} dev=abc1234\n");
        if mode == "ancestry" {
            expected += "BASE_IS_ANCESTOR=no\n";
            break 'stages;
        }
        expected += "BASE_IS_ANCESTOR=yes\n";
        plan.step(
            &["make", "lean-report-prepare", "LEAN_TARGETS=Subject"],
            "prepare\n",
            if mode == "report" { 2 } else { 0 },
        );
        if mode == "report" {
            expected += "LEAN_REPORT_EXIT=2\nprepare\n";
            break 'stages;
        }
        plan.step(
            &["make", "lean-report-scoped", "LEAN_TARGETS=Subject"],
            "scoped\n",
            if mode == "scoped" { 19 } else { 0 },
        );
        if mode == "scoped" {
            expected += "LEAN_REPORT_EXIT=19\nprepare\nscoped\n";
            break 'stages;
        }
        generated.insert(REPORT.into(), "{}\n".into());
        plan.step(&["ls", "-la", REPORT], "report ready\n", 0);
        plan.step(
            &[
                "make",
                "--no-print-directory",
                "research-ledger-add",
                "RESEARCH_MODULE=Subject.lean",
                &format!("RESEARCH_REPORT={REPORT}"),
            ],
            "LEDGER checked\n",
            0,
        );
        expected += "LEAN_REPORT_EXIT=0\nreport ready\nLEDGER_ALIGN_EXIT=0\nLEDGER checked\n";
        if mode == "missing" {
            expected += "FROZEN_STATE=MISSING\nLEDGER checked\n";
            break 'stages;
        }
        generated.insert(STATE.into(), FROZEN.into());
        provider(
            &mut plan,
            "Meta/frozen-membership",
            "trureturing-frozen-refresh",
            tree,
            &["membership", "Subject.lean"],
            "",
            0,
        );
        expected += "FROZEN_STATE=present {\"statement_id\":\"subject\"}\nLEDGER_FROZEN_EXIT=0\n";
        plan.step(
            &["make", "emit"],
            "noise\nchanged prose\n",
            if mode == "emit1" { 2 } else { 0 },
        );
        if mode == "emit1" {
            expected +=
                "EMIT1_EXIT=2\nchanged prose\nLAND_ABORT_EMIT log=/tmp/op-land-emit1-{pid}.log\n";
            break 'stages;
        }
        generated.insert("prose.md".into(), "new\n".into());
        expected += "EMIT1_EXIT=0\nchanged prose\n";
        plan.step(
            &["make", "emit"],
            "stable\n",
            if mode == "emit2" { 2 } else { 0 },
        );
        if mode == "emit2" {
            expected += "EMIT2_EXIT=2\nstable\nLAND_ABORT_EMIT2\n";
            break 'stages;
        }
        expected += "EMIT2_EXIT=0\nstable\n";
        let (header_code, diagnostic) = header(&mut plan, tree, mode);
        error += diagnostic;
        expected += &format!("HEADER_EXIT={header_code}\n");
        if header_code != 0 {
            expected += "LAND_ABORT_HEADER\n";
            break 'stages;
        }
        let status = if retry_push {
            ""
        } else {
            " M prose.cs\n M prose.md\n?? .lake/\n?? Golden/\n"
        };
        plan.step(&["git", "status", "--short"], status, 0);
        plan.step(&["git", "add", "-A"], "", 0);
        let commit = i32::from(retry_push);
        plan.step(&["git", "commit", "-q", "-F", "<message-file>"], "", commit);
        plan.step(&["git", "rev-parse", "HEAD"], "", 0);
        plan.step(
            &["git", "show", "--stat", "--format=%h %s", "HEAD"],
            "abc5678 Deposit changes\n",
            0,
        );
        plan.step(
            &["git", "show", "--name-only", "--format=", "HEAD"],
            &format!("{REPORT}\n{STATE}\nprose.cs\nprose.md\n"),
            0,
        );
        let push = if mode == "push" { 23 } else { 0 };
        plan.step(
            &[
                "git",
                "-c",
                "credential.helper=!gh auth git-credential",
                "push",
                "-u",
                "--",
                "origin",
                "research",
            ],
            if push == 0 {
                "delivered\n"
            } else {
                "rejected\n"
            },
            push,
        );
        plan.step(&["date", "+%T"], "11:12:19\n", 0);
        expected += &format!("{status}COMMIT_EXIT={commit} HEAD={DEPOSIT}\n\
            abc5678 Deposit changes\nACCEPTED_STATE=Golden/Frozen/state/Subject.lean.json\nSTATEMENT_ID=subject\n");
        expected += if mode == "push" {
            "PUSH_EXIT=23\nrejected\n"
        } else {
            "PUSH_EXIT=0\ndelivered\n"
        };
        expected += "LAND_END=11:12:19\n";
    }
    plan.run(root, &mut cmd, code, &expected, &error);
    assert_eq!(files(Path::new(tree)), generated);
    let head = fs::read_to_string(root.join(HEAD)).unwrap();
    assert_eq!(fs::read_to_string(root.join(DEV)).unwrap(), BASE);
    assert_eq!(
        fs::read(root.join(BASE)).unwrap(),
        serde_json::to_vec(before).unwrap()
    );
    if code == 0 {
        assert_eq!(head, DEPOSIT);
        let index = fs::read(root.join("index")).unwrap();
        assert_eq!(index, serde_json::to_vec(&generated).unwrap());
        assert_eq!(fs::read(root.join(&head)).unwrap(), index);
    } else {
        assert_eq!(head, BASE);
        assert!(!root.join("index").exists());
        assert!(!root.join(DEPOSIT).exists());
    }
    let remote = match fs::read_to_string(root.join(REMOTE)) {
        Ok(id) => Some(id),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("{REMOTE}: {e}"),
    };
    assert_eq!(
        remote.as_ref(),
        (code == 0 && mode != "push").then_some(&head)
    );
    println!("deposit {mode}: exit {code}, HEAD={head}, remote={remote:?}, commands, streams, trees and refs passed");
}

fn main() {
    if let Some(root) = env::var_os("DEPOSIT_FIXTURE") {
        cases::mock(Path::new(&root));
    }
    let fixture = Fixture::new();
    cases::stale_log(&fixture.0);
    cases::collect::check(&fixture);
    cases::lane_status::check(&fixture);
    drop(fixture);
    for (mode, code) in [
        ("foreign", 7),
        ("report", 2),
        ("missing", 3),
        ("emit1", 5),
        ("emit2", 5),
        ("header", 6),
        ("success", 0),
    ] {
        deposit(mode, code, Caller::Worktree);
        deposit(mode, code, Caller::External);
    }
    deposit("first-use", 0, Caller::External);
    for mode in [
        "empty-pin",
        "alias",
        "prefix",
        "lookup-failure",
        "no-selection",
        "multiple",
        "bad-json",
        "other-profile",
        "other-request",
        "other-version",
        "other-dir",
        "other-tool",
        "relative",
        "parent",
        "withdrawn",
    ] {
        deposit(mode, 6, Caller::External);
    }
    for (mode, code) in [("ancestry", 4), ("scoped", 19), ("push", 0)] {
        deposit(mode, code, Caller::External);
    }
}
