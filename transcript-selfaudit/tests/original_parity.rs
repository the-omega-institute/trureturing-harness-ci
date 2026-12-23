//! The pins and expected streams in fixtures/history.json come from the CI
//! comparison contract. Only the candidate and Rust command fixtures run.
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::env;
use std::fmt::Write;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, UNIX_EPOCH};

const BINARY: &str = env!("CARGO_BIN_EXE_trureturing-transcript-selfaudit");
const SELECTED: &str = "project-transcripts/selected.jsonl";
const LATEST: &str = "project-transcripts/latest with spaces.jsonl";
const SHAPES: &str = "project-transcripts/matcher shapes.jsonl";
const BLOCK: &str = "[iii-a #0] TaskOutput block=true\n";
const PRIMARY_ERR: &str =
    "[ii  #0] make test\n[i   #1] printf done &\n[iii-a #0] TaskOutput block=true\n";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("audit-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        for child in ["project-transcripts", "bin", "home"] {
            fs::create_dir(root.join(child)).unwrap();
        }
        Self(root)
    }

    fn command(&self, exe: impl AsRef<Path>) -> Command {
        let mut cmd = Command::new(exe.as_ref());
        cmd.current_dir(&self.0)
            .env_clear()
            .env("HOME", self.0.join("home"))
            .env("PATH", self.0.join("bin"))
            .env("LC_ALL", "C")
            .env("CLAUDE_PROJECT_DIR", self.0.join("project-transcripts"));
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(BINARY).args(args).output().unwrap()
    }

    fn put(&self, path: &str, data: &str, seconds: u64) {
        let file = self.0.join(path);
        fs::write(&file, data).unwrap();
        File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn check(output: Output, status: i32, stdout: &str, stderr: &str) {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(String::from_utf8(output.stderr).unwrap(), stderr);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), stdout);
}

fn summary([calls, amp, legal, foreground, extra]: [usize; 5]) -> String {
    format!(
        "bash_calls={calls} viol_i_amp_no_wait={amp} legal_amp_with_wait={legal} \
        viol_ii_foreground_long={foreground} viol_iii_extra_wait_channel={extra}\n"
    )
}

fn record(calls: &[Value]) -> String {
    format!("{}\n", json!({"message": {"content": calls}}))
}

fn bash(command: &str, background: bool) -> Value {
    json!({"type":"tool_use","name":"Bash","input":{"command":command,"run_in_background":background}})
}

fn task(block: Value) -> Value {
    json!({"type":"tool_use","name":"TaskOutput","input":{"block":block}})
}

fn primary() -> String {
    [
        bash("make test", false),
        bash("printf done &", false),
        bash("wait", false),
        bash("make test", true),
        task(json!(true)),
    ]
    .map(|call| record(&[call]))
    .concat()
}

#[test]
fn selection_and_recovery() {
    let project = Project::new("selection");
    let latest = record(&[bash("printf ok", false)]);
    project.put(SELECTED, &primary(), 100);
    project.put(LATEST, &latest, 200);
    project.put(
        "project-transcripts/.invisible.jsonl",
        &record(&[bash("make gate", false)]),
        300,
    );
    let quiet = summary([1, 0, 0, 0, 0]);
    let full = summary([4, 1, 0, 1, 1]);
    check(project.run(&[SELECTED]), 0, &full, PRIMARY_ERR);
    check(
        project.run(&[SELECTED, "1"]),
        0,
        &summary([1, 0, 0, 0, 1]),
        BLOCK,
    );
    for args in [&[][..], &[LATEST], &["", "0"]] {
        check(project.run(args), 0, &quiet, "");
    }
    let directory = project.0.join("project-transcripts/directory.jsonl");
    fs::create_dir(&directory).unwrap();
    check(project.run(&[]), 0, &quiet, "");
    fs::remove_dir(directory).unwrap();
    project.put(SELECTED, &primary(), 200);
    check(project.run(&[]), 0, &quiet, "");

    let dir = project.0.join("project-transcripts");
    for args in [
        &["project-transcripts/absent.jsonl"][..],
        &["absent", "no"],
        &[dir.to_str().unwrap()],
    ] {
        check(
            project.run(args),
            2,
            "",
            &format!("SELFAUDIT_TRANSCRIPT_NOT_FOUND path={}\n", args[0]),
        );
    }
    for path in [LATEST, SELECTED] {
        fs::remove_file(project.0.join(path)).unwrap();
    }
    check(
        project.run(&[]),
        2,
        "",
        &format!("SELFAUDIT_TRANSCRIPT_NOT_FOUND dir={}\n", dir.display()),
    );
    project.put(SELECTED, &primary(), 100);
    check(project.run(&[]), 0, &full, PRIMARY_ERR);
}

fn control_result(command: &str, finding: &str) -> Value {
    let (counts, tag) = match finding {
        "" => ([1, 0, 0, 0, 0], ""),
        "i" => ([1, 1, 0, 0, 0], "i  "),
        "ii" => ([1, 0, 0, 1, 0], "ii "),
        "iii" => ([1, 0, 0, 0, 1], "iii"),
        _ => panic!("unknown finding {finding}"),
    };
    let stderr = if tag.is_empty() {
        String::new()
    } else {
        format!("[{tag} #0] {command}\n")
    };
    json!({"exit": 0, "stdout": summary(counts), "stderr": stderr})
}

fn single(project: &Project, command: &str, background: bool, expected: &Value) {
    project.put(SELECTED, &record(&[bash(command, background)]), 100);
    check(
        project.run(&[SELECTED]),
        i32::try_from(expected["exit"].as_i64().unwrap()).unwrap(),
        expected["stdout"].as_str().unwrap(),
        expected["stderr"].as_str().unwrap(),
    );
}

fn fixtures() -> Value {
    serde_json::from_str(include_str!("fixtures/audit.json")).unwrap()
}

#[test]
fn predecessor_controls_and_selftest() {
    let project = Project::new("controls");
    let history: Value = serde_json::from_str(include_str!("fixtures/history.json")).unwrap();
    let originals = history["legacy_controls"].as_object().unwrap();
    let overrides = history["predecessor_changes"].as_object().unwrap();
    assert_eq!(originals.len(), 24);
    assert_eq!(overrides.len(), 3);
    // Last two fields are the #226/#229/alpha.1 finding and the #282 finding.
    let cases: Vec<(String, String, bool, String, String)> =
        serde_json::from_value(fixtures()["controls"].take()).unwrap();
    assert_eq!(cases.len(), 24);
    assert_eq!(
        cases
            .iter()
            .map(|case| &case.0)
            .collect::<BTreeSet<_>>()
            .len(),
        24
    );
    let mut changes = Vec::new();
    let mut legacy = Vec::new();
    let mut selftest = String::new();
    for (index, (name, command, bg, old, finding)) in cases.iter().enumerate() {
        let original = &originals[name];
        let paired = overrides.get(name).unwrap_or(original);
        assert_eq!(*original, control_result(command, old), "{name}");
        assert_eq!(*paired, control_result(command, finding), "{name}");
        single(&project, command, *bg, paired);
        if old != finding {
            changes.push((name.as_str(), old.as_str(), finding.as_str()));
        }
        let flags = |which: &str| match which {
            "i" => "(True, False, False)",
            "ii" => "(False, True, False)",
            "iii" => "(False, False, True)",
            "" => "(False, False, False)",
            _ => unreachable!(),
        };
        let line = |value| format!("  ok   {name:22} exp={value} got={value}\n");
        selftest.push_str(&line(flags(finding)));
        if !(9..18).contains(&index) {
            legacy.push(line(flags(old)));
        }
    }
    assert_eq!(
        changes,
        [
            ("真ii 前台 mise broker", "", "ii"),
            ("真ii 前台 native broker", "", "ii"),
            ("负 历史 broker 只是参数", "ii", ""),
        ]
    );
    assert_eq!(legacy.len(), 15);
    selftest.push_str("SELFTEST_PASS cases=24 failed=0\n");
    let original = legacy.concat() + "SELFTEST_PASS cases=15 failed=0\n";
    assert_eq!(
        history["selftests"]["legacy"],
        json!({"exit": 0, "stdout": original, "stderr": ""})
    );
    assert_eq!(
        history["selftests"]["predecessor"],
        json!({"exit": 0, "stdout": selftest, "stderr": ""})
    );
    for args in [&["--selftest"][..], &["--selftest", "not a window"]] {
        let output = project.run(args);
        let lines: Vec<_> = std::str::from_utf8(&output.stdout)
            .unwrap()
            .split_inclusive('\n')
            .collect();
        assert_eq!(lines.len(), 25);
        assert_eq!([&lines[..9], &lines[18..24]].concat(), legacy);
        check(output, 0, &selftest, "");
    }
    let extra: Vec<(String, bool)> = serde_json::from_value(fixtures()["extra"].take()).unwrap();
    assert_eq!(extra.len(), 12);
    for (command, foreground) in extra {
        single(
            &project,
            &command,
            false,
            &control_result(&command, if foreground { "ii" } else { "" }),
        );
    }
}

#[test]
fn mixed_records_and_independent_windows() {
    let project = Project::new("windows");
    let mut commands: Vec<String> = serde_json::from_value(fixtures()["commands"].take()).unwrap();
    assert_eq!(commands.len(), 49);
    commands[45] = commands[45].replace("汉é🧪", &"汉é🧪".repeat(52));
    let mut calls: Vec<_> = commands.iter().map(|cmd| bash(cmd, false)).collect();
    for (call, flag) in calls[13..=20].iter_mut().zip([
        json!({"truthy":true}),
        json!([]),
        json!("false"),
        json!(0),
        json!("huge"),
        json!("nan"),
        json!("inf"),
        json!("-inf"),
    ]) {
        call["input"]["run_in_background"] = flag;
    }
    calls.push(json!({"type":"tool_use","name":"Bash","input":{}}));
    calls.extend(
        [
            json!(true),
            json!(false),
            json!(1),
            json!("true"),
            Value::Null,
            json!(true),
        ]
        .map(task),
    );
    calls.push(json!({"type":"tool_use","name":"TaskOutput"}));
    let junk = [
        "not json",
        "{",
        "{}",
        r#"{"message":null}"#,
        r#"{"message":{"content":42.0e-9999}}"#,
        r#"{"message":{"content":[null,4,[],{},{"type":"text","text":"make test"}]}}"#,
    ]
    .join("\r\n");
    let body = record(&calls)
        .replace("\"huge\"", &format!("1{}", "0".repeat(60)))
        .replace("\"nan\"", "NaN")
        .replace("\"inf\"", "Infinity")
        .replace("\"-inf\"", "-Infinity");
    project.put(SHAPES, &format!("{junk}\r{}", body.trim_end()), 100);

    // Original Bash indices, in diagnostic order, from #226/#229 and alpha.1.
    let findings = [
        (0, "ii "),
        (1, "ii "),
        (2, "ii "),
        (3, "ii "),
        (6, "ii "),
        (7, "ii "),
        (8, "ii "),
        (9, "ii "),
        (10, "ii "),
        (14, "ii "),
        (16, "ii "),
        (22, "ii "),
        // The heredoc pattern can backtrack from AB to A. Only the gate remains.
        (25, "ii "),
        (27, "ii "),
        (30, "i  "),
        (31, "i  "),
        (32, "i  "),
        (33, "iii"),
        (34, "iii"),
        (35, "iii"),
        (36, "iii"),
        (41, "iii"),
        (43, "iii"),
        (45, "i  "),
        (45, "ii "),
        (46, "i  "),
        (46, "ii "),
        (46, "iii"),
    ];
    let all = [50, 5, 2, 16, 9];
    let mut changed = 0;
    for (window, bash_start, task_start, mut counts) in [
        ("", 0, 0, all),
        ("0", 0, 0, all),
        ("-0", 0, 0, all),
        ("1", 49, 6, [1, 0, 0, 0, 0]),
        ("3", 47, 4, [3, 0, 0, 0, 1]),
        ("-1", 1, 1, [49, 5, 2, 15, 8]),
        ("-3", 3, 3, [47, 5, 2, 13, 8]),
        ("+٠_٣", 47, 4, [3, 0, 0, 0, 1]),
        (" \t2\n", 48, 5, [2, 0, 0, 0, 1]),
        ("999999999999999999999999", 0, 0, all),
        ("-999999999999999999999999", 50, 7, [0; 5]),
    ] {
        let mut stderr = String::new();
        for (index, tag) in findings {
            if index >= bash_start {
                let excerpt: String = commands[index].chars().take(140).collect();
                writeln!(stderr, "[{tag} #{}] {excerpt}", index - bash_start).unwrap();
            }
        }
        // #282 adds exactly the foreground broker, before the TaskOutput diagnostics.
        if bash_start <= 47 {
            changed += 1;
            counts[3] += 1;
            writeln!(stderr, "[ii  #{}] {}", 47 - bash_start, commands[47]).unwrap();
        }
        for index in [0, 5] {
            if index >= task_start {
                writeln!(
                    stderr,
                    "[iii-a #{}] TaskOutput block=true",
                    index - task_start
                )
                .unwrap();
            }
        }
        check(project.run(&[SHAPES, window]), 0, &summary(counts), &stderr);
    }
    assert_eq!(changed, 8);
}

#[test]
fn malformed_input_keeps_prior_diagnostics_and_recovers() {
    let project = Project::new("errors");
    let valid = record(&[bash("make test", false)]);
    let first = "[ii  #0] make test\n";
    for (body, window, prior, error) in [
        (valid.clone(), "oops", "", "invalid recent window \"oops\""),
        ("null".into(), "", "", "transcript record is not an object"),
        (
            record(&[json!({"type":"tool_use","name":"Bash"})]),
            "",
            "",
            "Bash input is missing or is not an object",
        ),
        (
            record(&[json!({"type":"tool_use","name":"Bash","input":{"command":null}})]),
            "",
            "",
            "Bash command is not a string",
        ),
        (
            record(&[
                bash("make test", false),
                json!({"type":"tool_use","name":"TaskOutput","input":true}),
            ]),
            "",
            first,
            "TaskOutput input is not an object",
        ),
    ] {
        project.put(SHAPES, &body, 100);
        let args = if window.is_empty() {
            &[SHAPES][..]
        } else {
            &[SHAPES, window][..]
        };
        check(
            project.run(args),
            1,
            "",
            &format!("{prior}SELFAUDIT_ERROR {error}\n"),
        );
        project.put(SHAPES, &valid, 100);
        check(project.run(&[SHAPES]), 0, &summary([1, 0, 0, 1, 0]), first);
    }
}

fn mock(project: &Project, name: &str) -> PathBuf {
    let dest = project.0.join("bin").join(name);
    let example = Path::new(BINARY).with_file_name("examples/selfaudit-commands");
    // Cargo places both executables and CARGO_TARGET_TMPDIR on the target volume.
    // Link immutable executables so a concurrent spawn cannot inherit a writer.
    fs::hard_link(example, &dest).unwrap();
    dest
}

#[test]
fn linked_checkout_uses_common_directory_and_recovers() {
    let project = Project::new("linked");
    mock(&project, "git");
    let linked = project.0.join("linked checkout");
    fs::create_dir(&linked).unwrap();
    let checkout = project.0.join("primary checkout");
    let key = checkout.to_str().unwrap().replace('/', "-");
    let dir = project.0.join("home/.claude/projects").join(key);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("linked session.jsonl"),
        record(&[bash("make test", false)]),
    )
    .unwrap();
    let discover = || {
        let out = project
            .command(BINARY)
            .current_dir(&linked)
            .env_remove("CLAUDE_PROJECT_DIR")
            .output()
            .unwrap();
        assert_eq!(fs::read(linked.join("called")).unwrap(), b"git");
        fs::remove_file(linked.join("called")).unwrap();
        out
    };
    let failure = linked.join("failure");
    fs::write(&failure, "").unwrap();
    check(
        discover(),
        2,
        "",
        "SELFAUDIT_TRANSCRIPT_NOT_FOUND dir=<未解析>\n",
    );
    fs::remove_file(failure).unwrap();
    check(
        discover(),
        0,
        &summary([1, 0, 0, 1, 0]),
        "[ii  #0] make test\n",
    );
    project.put(SELECTED, &primary(), 100);
    check(
        project
            .command(BINARY)
            .current_dir(&linked)
            .output()
            .unwrap(),
        0,
        &summary([4, 1, 0, 1, 1]),
        PRIMARY_ERR,
    );
    assert!(!linked.join("called").exists());
}

#[test]
fn withdrawn_binary_and_explicit_script_rollback() {
    let project = Project::new("withdraw");
    let shell = mock(&project, "bash");
    project.put(SELECTED, &primary(), 100);
    fs::write(project.0.join("primary.input"), primary()).unwrap();
    let bin = project.0.join("artifact/trureturing-transcript-selfaudit");
    fs::create_dir(bin.parent().unwrap()).unwrap();
    fs::hard_link(BINARY, &bin).unwrap();
    let original = fs::read(BINARY).unwrap();
    let saved = bin.with_extension("withdrawn");
    let invoke = || project.command(&bin).arg(SELECTED).output();
    let before = invoke().unwrap();
    check(before.clone(), 0, &summary([4, 1, 0, 1, 1]), PRIMARY_ERR);
    fs::rename(&bin, &saved).unwrap();
    assert_eq!(invoke().unwrap_err().kind(), ErrorKind::NotFound);

    // 127 belongs to the calling shell. The auditor never dispatches a fallback.
    let unavailable = |args: &[&str], path: &str| {
        let out = project.command(&shell).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(127));
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8(out.stderr).unwrap().contains(path));
    };
    let path = bin.to_str().unwrap();
    unavailable(&["-c", "\"$@\"", "bash", path, SELECTED], path);
    // These are inert, path-specific stand-ins for two explicit operator choices.
    let scripts = [
        (
            "tools/scripts/agent/selfaudit.sh",
            b"fixture\0selfaudit 313068d2e25587ad4963a11e993058d7959d7772226546d11303c488f46b8490\n",
        ),
        (
            "tools-282-selfaudit.sh",
            b"fixture\0selfaudit cef25e4a4eb2c3706f4b5abc0b3e08fa42581757df4395dc0b43b9e29c144b1a\n",
        ),
    ];
    let rollback = |script: &str| {
        project
            .command(&shell)
            .args([script, SELECTED])
            .output()
            .unwrap()
    };
    for (script, bytes) in scripts {
        let file = project.0.join(script);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    for (index, (script, bytes)) in scripts.iter().copied().enumerate() {
        let (other, wrong) = scripts[1 - index];
        let file = project.0.join(script);
        assert_eq!(rollback(script), before);
        fs::remove_file(&file).unwrap();
        unavailable(&[script, SELECTED], script);
        assert_eq!(rollback(other), before);
        fs::write(&file, wrong).unwrap();
        check(
            rollback(script),
            126,
            "",
            &format!("bash: {script}: invalid selfaudit fixture\n"),
        );
        fs::write(&file, bytes).unwrap();
        assert_eq!(rollback(script), before);
    }
    fs::rename(saved, &bin).unwrap();
    assert_eq!(fs::read(&bin).unwrap(), original);
    assert_eq!(invoke().unwrap(), before);
    for (script, _) in scripts {
        fs::remove_file(project.0.join(script)).unwrap();
        unavailable(&[script, SELECTED], script);
    }
    assert_eq!(invoke().unwrap(), before);
}
