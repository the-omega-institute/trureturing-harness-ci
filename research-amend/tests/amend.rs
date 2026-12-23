use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Read},
    os::{
        fd::AsFd,
        unix::fs::{symlink, MetadataExt, PermissionsExt},
    },
    path::Path,
    process::{self, Command, Stdio},
};

const PROFILE: &str = "Meta/research-renderer-corpus";
const QUERY: &str = "tools.\"http:trureturing-scribe\".version";
const BASE: &str = "abc1234000000000000000000000000000000000";
const AMENDED: &str = "def5678000000000000000000000000000000000";
const REVISED: &str = "fed9876000000000000000000000000000000000";
const LEAN: &str = "theorem example_test : True := True.intro\n";
const CORRECTED: &str = "Corrected prose\n";
const NEXT: &str = "Second correction\n";

// Only a mock that received the newly created file can mark it for cleanup.
fn remember_log(root: &Path, stage: &str, file: impl AsFd) {
    let file = fs::File::from(file.as_fd().try_clone_to_owned().unwrap());
    let meta = file.metadata().unwrap();
    assert!(meta.is_file());
    fs::write(root.join(stage), format!("{}:{}", meta.dev(), meta.ino())).unwrap();
}

fn remove_log(root: &Path, stage: &str, path: &Path) -> bool {
    let witness = root.join(stage);
    if !witness.exists() {
        return false;
    }
    let id = fs::read_to_string(&witness).unwrap();
    fs::remove_file(witness).unwrap();
    let meta = fs::symlink_metadata(path).unwrap();
    if !meta.is_file() || id != format!("{}:{}", meta.dev(), meta.ino()) {
        return false;
    }
    fs::remove_file(path).unwrap();
    true
}

fn stale_log(root: &Path) {
    let path = root.join("op-amend-emit1-1.log");
    fs::write(&path, "stale").unwrap();
    assert!(!remove_log(root, "emit1", &path));
    let other = fs::File::create_new(root.join("other.log")).unwrap();
    remember_log(root, "emit1", other);
    assert!(!remove_log(root, "emit1", &path));
    assert_eq!(fs::read_to_string(path).unwrap(), "stale");
    println!("amend: stale log preserved with absent and mismatched file identity");
}

fn tree(root: &Path) -> Value {
    fn read(root: &Path, dir: &Path, files: &mut Value) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                read(root, &path, files);
            } else {
                assert!(kind.is_file());
                assert_eq!(entry.metadata().unwrap().permissions().mode() & 0o111, 0);
                files[path.strip_prefix(root).unwrap().to_str().unwrap()] =
                    json!(fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut files = json!({});
    read(root, root, &mut files);
    files
}

fn head(dir: &Path) -> String {
    fs::read_to_string(dir.join("HEAD")).unwrap()
}

fn snapshot(dir: &Path, name: &str) -> Value {
    serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap()
}

fn mock(root: &Path) -> ! {
    let mut args = env::args();
    let exe = args.next().unwrap();
    let cmd = Path::new(&exe).file_name().unwrap().to_str().unwrap();
    let args: Vec<_> = args.collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let trace = root.join("calls");
    let mut calls: Vec<Value> = serde_json::from_slice(&fs::read(&trace).unwrap()).unwrap();
    calls.push(json!([cmd, args]));
    fs::write(trace, serde_json::to_vec(&calls).unwrap()).unwrap();
    assert_eq!(env::current_dir().unwrap(), root.join("work tree"));
    assert_eq!(io::stdin().read(&mut [0]).unwrap(), 0);
    let case = env::var("AMEND_CASE").unwrap();
    match (cmd, args.as_slice()) {
        ("date", ["+%T"]) => println!("13:00:00"),
        ("git", ["rev-parse", "--short", "HEAD"]) => println!("{}", &head(root)[..7]),
        ("git", ["status", "--porcelain", "--", "*.lean"]) => {
            if fs::read_to_string("subject.lean").unwrap() != LEAN {
                println!(" M subject.lean");
            }
        }
        ("git", ["status", "--short"]) => {
            let committed = snapshot(root, &head(root));
            for name in ["prose.cs", "prose.md"] {
                if committed[name] != fs::read_to_string(name).unwrap() {
                    println!(" M {name}");
                }
            }
        }
        ("make", ["emit"]) => {
            let first = calls.iter().filter(|call| call[0] == "make").count() == 1;
            remember_log(root, if first { "emit1" } else { "emit2" }, io::stdout());
            if first {
                eprintln!("describe red: fixture");
            }
            if (case == "first" && first)
                || (matches!(case.as_str(), "second" | "second-no-write") && !first)
            {
                process::exit(2);
            }
            if case != "second-no-write" {
                fs::copy("prose.cs", "prose.md").unwrap();
            }
        }
        (
            "mise",
            ["--quiet", "config", "get", "--file", "Meta/research-renderer-corpus/mise.toml", QUERY],
        ) => println!("fixture"),
        (
            "mise",
            ["--quiet", "-C", PROFILE, "exec", "http:trureturing-scribe@fixture", "--", "trureturing-scribe", "renderer-corpus"],
        ) => {
            assert_eq!(env::var("MISE_ACTIVATE_AGGRESSIVE").as_deref(), Ok("1"));
            remember_log(root, "scribe", io::stdout());
            if case == "corpus" {
                println!("Failed!");
                process::exit(8);
            }
            println!("Passed!");
        }
        (
            "dotnet",
            ["test", "tools/tests/StrataLint.Scribe.Tests/StrataLint.Scribe.Tests.csproj", "--configuration", "Release", "--filter", "FullyQualifiedName~FormulaCorpusInventoryTests"],
        ) => {
            remember_log(root, "scribe", io::stdout());
            if case == "prose" {
                process::exit(1);
            }
            println!("Passed!");
        }
        ("git", ["add", "-A"]) => {
            fs::write(root.join("index"), tree(Path::new(".")).to_string()).unwrap()
        }
        ("git", ["commit", "-q", "--amend", "--no-edit"]) => {
            let prior = head(root);
            let id = match prior.as_str() {
                BASE => AMENDED,
                AMENDED => REVISED,
                _ => panic!("unexpected HEAD {prior}"),
            };
            assert_ne!(snapshot(root, &prior), snapshot(root, "index"));
            assert!(!root.join(id).exists());
            fs::copy(root.join("index"), root.join(id)).unwrap();
            fs::write(root.join("HEAD"), id).unwrap();
        }
        ("git", ["rev-parse", "HEAD"]) => println!("{}", head(root)),
        ("git", ["show", "--stat", "--format=%h %s", "HEAD"]) => {
            println!("{} Deposit", &head(root)[..7])
        }
        ("git", ["show", "--name-only", "--format=", "HEAD"]) => println!("prose.cs\nprose.md"),
        _ => panic!("unexpected {cmd} {args:?}"),
    }
    process::exit(0)
}

fn exercise(root: &Path, case: &str, exit: i32) {
    let dir = root.join(case);
    let work = dir.join("work tree");
    fs::create_dir_all(&work).unwrap();
    let old = "First prose\n";
    fs::write(work.join("subject.lean"), LEAN).unwrap();
    fs::write(work.join("prose.cs"), old).unwrap();
    fs::write(work.join("prose.md"), old).unwrap();
    if matches!(case, "corpus" | "pinned") {
        fs::create_dir_all(work.join(PROFILE)).unwrap();
        fs::write(work.join(PROFILE).join("mise.toml"), "[tools]\n").unwrap();
    }
    let initial = tree(&work);
    fs::write(dir.join(BASE), initial.to_string()).unwrap();
    fs::write(dir.join("HEAD"), BASE).unwrap();
    if case == "lean" {
        fs::write(work.join("subject.lean"), "-- changed\n").unwrap();
    } else {
        fs::write(work.join("prose.cs"), CORRECTED).unwrap();
    }
    run(&dir, &initial, case, exit);
    let retry = match case {
        "lean" => {
            fs::write(work.join("subject.lean"), LEAN).unwrap();
            fs::write(work.join("prose.cs"), CORRECTED).unwrap();
            "retry"
        }
        "first" | "second-no-write" => "retry",
        "second" => "retry-second",
        // Corpus failure is non-blocking. The next correction starts at the amended HEAD.
        "corpus" => {
            fs::write(work.join("prose.cs"), NEXT).unwrap();
            "recovery"
        }
        _ => return,
    };
    run(&dir, &initial, retry, 0);
    println!("amend {case}: recovered in the same worktree");
}

fn run(dir: &Path, initial: &Value, case: &str, exit: i32) {
    let root = dir.parent().unwrap();
    let work = dir.join("work tree");
    let changed = case == "lean";
    let (start, end, corrected) = if case == "recovery" {
        (AMENDED, REVISED, NEXT)
    } else {
        (BASE, AMENDED, CORRECTED)
    };
    assert_eq!(head(dir), start);
    let prior = snapshot(dir, start);
    fs::write(dir.join("calls"), "[]").unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_trureturing-research-amend"))
        .arg(&work)
        .current_dir(root)
        .env_clear()
        .env("PATH", root.join("commands"))
        .env("AMEND_FIXTURE", dir)
        .env("AMEND_CASE", case)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let result = child.wait_with_output().unwrap();
    let calls: Vec<Value> = serde_json::from_slice(&fs::read(dir.join("calls")).unwrap()).unwrap();
    let mut expected = vec![
        json!(["date", ["+%T"]]),
        json!(["git", ["rev-parse", "--short", "HEAD"]]),
        json!(["git", ["status", "--porcelain", "--", "*.lean"]]),
    ];
    let mut out = format!("AMEND_START=13:00:00 HEAD0={}\n", &start[..7]);
    if changed {
        out += "AMEND_REFUSED_LEAN_CHANGED\n M subject.lean\n\
            A Lean source changed, so the declaration set may have changed and the frozen state\n\
            pin is no longer bound to this tree. Run op-land.sh instead.\n";
    } else {
        expected.extend([
            json!(["git", ["status", "--short"]]),
            json!(["make", ["emit"]]),
        ]);
        out += " M prose.cs\n";
        if case == "retry-second" {
            out += " M prose.md\n";
        }
        if case == "first" {
            out += &format!("EMIT1_EXIT=2\ndescribe red: fixture\nAMEND_ABORT_EMIT log=/tmp/op-amend-emit1-{pid}.log\n");
        } else {
            expected.push(json!(["make", ["emit"]]));
            out += "EMIT1_EXIT=0\ndescribe red: fixture\n";
            if matches!(case, "second" | "second-no-write") {
                out += "EMIT2_EXIT=2\nAMEND_ABORT_EMIT2\n";
            } else {
                out += "EMIT2_EXIT=0\n";
            }
        }
    }
    if exit == 0 {
        if matches!(case, "prose" | "retry" | "retry-second") {
            expected.push(json!([
                "dotnet",
                [
                    "test",
                    "tools/tests/StrataLint.Scribe.Tests/StrataLint.Scribe.Tests.csproj",
                    "--configuration",
                    "Release",
                    "--filter",
                    "FullyQualifiedName~FormulaCorpusInventoryTests"
                ]
            ]));
            out += if case == "prose" {
                "SCRIBE_TEST_EXIT=1\n"
            } else {
                "SCRIBE_TEST_EXIT=0\nPassed!\n"
            };
        } else {
            expected.extend([
                json!([
                    "mise",
                    [
                        "--quiet",
                        "config",
                        "get",
                        "--file",
                        "Meta/research-renderer-corpus/mise.toml",
                        QUERY
                    ]
                ]),
                json!([
                    "mise",
                    [
                        "--quiet",
                        "-C",
                        PROFILE,
                        "exec",
                        "http:trureturing-scribe@fixture",
                        "--",
                        "trureturing-scribe",
                        "renderer-corpus"
                    ]
                ]),
            ]);
            out += if case == "corpus" {
                "SCRIBE_TEST_EXIT=8\nFailed!\n"
            } else {
                "SCRIBE_TEST_EXIT=0\nPassed!\n"
            };
        }
        expected.extend([
            json!(["git", ["add", "-A"]]),
            json!(["git", ["commit", "-q", "--amend", "--no-edit"]]),
            json!(["git", ["rev-parse", "HEAD"]]),
            json!(["git", ["show", "--stat", "--format=%h %s", "HEAD"]]),
            json!(["git", ["show", "--name-only", "--format=", "HEAD"]]),
            json!(["date", ["+%T"]]),
        ]);
        out += &format!(
            "AMEND_EXIT=0 HEAD={end}\n{} Deposit\nAMEND_END=13:00:00\n",
            &end[..7]
        );
    }
    assert_eq!(calls, expected, "{case}: {result:?}");
    assert_eq!(result.status.code(), Some(exit), "{case}: {result:?}");
    assert!(result.stderr.is_empty(), "{case}: {result:?}");
    let actual = String::from_utf8(result.stdout).unwrap();
    assert_eq!(actual, out, "{case}");
    assert_eq!(snapshot(dir, start), prior);
    assert_eq!(snapshot(dir, BASE), *initial);
    let mut expected_tree = initial.clone();
    if changed {
        expected_tree["subject.lean"] = json!("-- changed\n");
    } else {
        expected_tree["prose.cs"] = json!(corrected);
        if !matches!(case, "first" | "second-no-write") {
            expected_tree["prose.md"] = json!(corrected);
        }
    }
    assert_eq!(tree(&work), expected_tree, "{case} worktree");
    if exit == 0 {
        assert_eq!(head(dir), end);
        assert_ne!(expected_tree, prior);
        assert_eq!(snapshot(dir, "index"), expected_tree);
        assert_eq!(snapshot(dir, end), expected_tree);
    } else {
        assert_eq!(head(dir), start);
        assert!(!dir.join(end).exists());
        assert!(!dir.join("index").exists());
    }
    for (marker, stage) in [
        ("EMIT1_EXIT=", "emit1"),
        ("EMIT2_EXIT=", "emit2"),
        ("SCRIBE_TEST_EXIT=", "scribe"),
    ] {
        if actual.lines().any(|line| line.starts_with(marker)) {
            let path = format!("/tmp/op-amend-{stage}-{pid}.log");
            assert!(
                remove_log(dir, stage, Path::new(&path)),
                "{stage} log ownership"
            );
        } else {
            assert!(!dir.join(stage).exists());
        }
    }
    let stages = actual
        .lines()
        .filter(|line| line.contains("_EXIT="))
        .collect::<Vec<_>>();
    println!(
        "amend {case}: exit {exit}, HEAD={}, {stages:?}, commands, streams and trees passed",
        head(dir)
    );
}

fn main() {
    if let Some(root) = env::var_os("AMEND_FIXTURE") {
        mock(Path::new(&root));
    }
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("amend {}", process::id()));
    fs::create_dir(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    stale_log(&root);
    let bin = root.join("commands");
    fs::create_dir(&bin).unwrap();
    for tool in ["date", "git", "make", "mise", "dotnet"] {
        symlink(env::current_exe().unwrap(), bin.join(tool)).unwrap();
    }
    for (case, exit) in [
        ("lean", 6),
        ("first", 5),
        ("second", 5),
        ("second-no-write", 5),
        ("prose", 0),
        ("corpus", 0),
        ("pinned", 0),
    ] {
        exercise(&root, case, exit);
    }
    fs::remove_dir_all(root).unwrap();
}
