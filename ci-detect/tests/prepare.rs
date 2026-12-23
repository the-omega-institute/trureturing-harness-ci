use serde_json::{Value, json};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, exit};

fn main() {
    let program = env::args_os().next().unwrap();
    if env::var_os("GATE_MOCK").is_some() {
        gate_mock(Path::new(&program));
        return;
    }
    match Path::new(&program).file_name().and_then(OsStr::to_str) {
        Some("chrono-ci") => {
            let args: Vec<_> = env::args().skip(1).collect();
            if args.first().map(String::as_str) == Some("run-budget") {
                assert_eq!(
                    &args[..6],
                    [
                        "run-budget",
                        "test-budget",
                        "21600",
                        "STRATALINT_CI_COMPUTE_ACTIVE",
                        "--shell-status",
                        "--"
                    ]
                );
                if let Ok(expected) = env::var("EXPECTED_UNIT_ARGV") {
                    let expected: Vec<String> = serde_json::from_str(&expected).unwrap();
                    assert_eq!(&args[6..], expected);
                } else {
                    assert_eq!(
                        &args[6..],
                        [
                            "dotnet",
                            "build",
                            "project with spaces.csproj",
                            "other",
                            "--no-restore"
                        ]
                    );
                }
                fs::write("budget-arguments", serde_json::to_vec(&args).unwrap()).unwrap();
                exit(env::var("MOCK_EXIT").unwrap().parse().unwrap());
            }
            assert_eq!(args.len(), 2);
            assert_eq!(args[0], "select-path-units");
            let changed = fs::read(&args[1]).unwrap();
            if env::var_os("EXPECTED_UNIT_ARGV").is_some() {
                assert!(changed.is_empty());
            } else {
                assert_eq!(changed, b"README.md\0");
            }
            let patterns: Vec<String> = serde_json::from_reader(io::stdin()).unwrap();
            if patterns.iter().any(|p| p == "[unit]") {
                print!("{}", json!({"current": false, "unit": false}));
                return;
            }
            let name = match patterns[0].as_str() {
                "[current]" => "current",
                "[scope]" => "scope",
                _ => panic!("unexpected patterns: {patterns:?}"),
            };
            print!("{}", json!({name: false}));
        }
        Some("dotnet") => {
            let args: Vec<_> = env::args().skip(1).collect();
            fs::write("dotnet-arguments", serde_json::to_vec(&args).unwrap()).unwrap();
            println!("restore stdout");
            eprintln!("restore stderr");
            exit(env::var("MOCK_EXIT").unwrap().parse().unwrap());
        }
        _ => {
            exercise();
            exercise_gate();
        }
    }
}

fn exercise() {
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path();
    fs::create_dir(cwd.join("Meta")).unwrap();
    let path = cwd.join("Meta/ci-units.json");
    let registry = json!({
        "CI_UNITS": ["[current]", "*"],
        "units": {},
        "current": {"judge_build_args": ["project with spaces.csproj", "other"],
                    "report_paths": "*", "delta_paths": "*"}
    });
    fs::write(&path, registry.to_string()).unwrap();
    fs::write(cwd.join("changed-paths"), b"README.md\0").unwrap();
    let exe = env::current_exe().unwrap();
    for name in ["chrono-ci", "dotnet"] {
        symlink(&exe, cwd.join(name)).unwrap();
    }
    let received = cwd.join("dotnet-arguments");
    let invoke = |hit: &str, code: &str| {
        Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["current", "prepare"])
            .current_dir(cwd)
            .env("PATH", cwd)
            .env("RUNNER_TEMP", cwd)
            .env_remove("CI_CHANGED_PATHS_FILE")
            .env("JUDGE_HIT", hit)
            .env("MOCK_EXIT", code)
            .output()
            .unwrap()
    };
    let hit = invoke("true", "99");
    assert!(hit.status.success() && hit.stdout.is_empty() && !received.exists());
    for (code, outcome) in [
        (0, "success"),
        (1, "failure"),
        (124, "timeout"),
        (137, "timeout"),
        (130, "cancelled"),
        (143, "cancelled"),
    ] {
        let out = invoke("false", &code.to_string());
        assert_eq!(out.status.code(), Some(code));
        let args: Value = serde_json::from_slice(&fs::read(&received).unwrap()).unwrap();
        assert_eq!(
            args,
            json!(["restore", "project with spaces.csproj", "--locked-mode"])
        );
        let text = String::from_utf8(out.stdout).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        let command: Value =
            serde_json::from_str(lines[0].strip_prefix("CI_COMMAND ").unwrap()).unwrap();
        assert_eq!(
            command,
            json!({"check":"restore:judge","argv":["dotnet","restore","project with spaces.csproj","--locked-mode"]})
        );
        assert_eq!(lines[1], "restore stdout");
        assert_eq!(out.stderr, b"restore stderr\n");
        let check: Value =
            serde_json::from_str(lines[2].strip_prefix("CI_CHECK ").unwrap()).unwrap();
        assert_eq!(
            check,
            json!({"check":"restore:judge","status":outcome,"raw_exit":code,"exit":code})
        );
    }
    for (budget, code, expected) in [
        (Some("test-budget"), "143", 143),
        (Some("test-budget"), "0", 0),
        (None, "0", 2),
    ] {
        let mut check = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"));
        check
            .args(["current", "build-judge"])
            .current_dir(cwd)
            .env("PATH", cwd)
            .env("CI_CHANGED_PATHS_FILE", cwd.join("changed-paths"))
            .env("MOCK_EXIT", code)
            .env_remove("STRATALINT_CI_COMPUTE_BUDGET");
        if let Some(path) = budget {
            check.env("STRATALINT_CI_COMPUTE_BUDGET", path);
        }
        let out = check.output().unwrap();
        assert_eq!(out.status.code(), Some(expected));
        let text = String::from_utf8(out.stdout).unwrap();
        let record: Value = serde_json::from_str(
            text.lines()
                .last()
                .unwrap()
                .strip_prefix("CI_CHECK ")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(record["check"], "build-judge");
        assert_eq!(record["exit"], expected);
        if budget.is_some() {
            fs::remove_file(cwd.join("budget-arguments")).unwrap();
        } else {
            assert!(!cwd.join("budget-arguments").exists());
        }
    }
    let output = cwd.join("gha");
    fs::write(&output, "prior=1\n").unwrap();
    for (project, command, argv, code) in [
        (
            "",
            "make filemap-conform",
            vec!["bash", "-e", "-o", "pipefail", "-c", "make filemap-conform"],
            0,
        ),
        (
            "one.csproj",
            "",
            vec!["make", "-C", "tools", "test", "TEST_PROJECT=one.csproj"],
            143,
        ),
    ] {
        let mut registered = registry.clone();
        registered["CI_UNITS"] = json!(["[current]", "*", "[unit]", "*"]);
        registered["units"]["unit"] = json!({"command":command,"project":project,"dotnet":true,"lean":"none","cache-dependency-path":"locks"});
        fs::write(&path, registered.to_string()).unwrap();
        let res = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["unit", "unit"])
            .current_dir(cwd)
            .env("PATH", cwd)
            .env("EXPECTED_UNIT_ARGV", serde_json::to_string(&argv).unwrap())
            .env("STRATALINT_CI_COMPUTE_BUDGET", "test-budget")
            .env("MOCK_EXIT", code.to_string())
            .env("GITHUB_OUTPUT", &output)
            .output()
            .unwrap();
        assert_eq!(
            res.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&res.stderr)
        );
        assert_eq!(fs::read_to_string(&output).unwrap(), "prior=1\nunit=unit\n");
    }
    fs::write(&path, registry.to_string()).unwrap();
    fs::remove_file(received).unwrap();
    fs::remove_file(cwd.join("dotnet")).unwrap();
    let unavailable = invoke("false", "0");
    assert_eq!(unavailable.status.code(), Some(2));
    assert!(
        String::from_utf8(unavailable.stderr)
            .unwrap()
            .starts_with("CI_CHECK_ERROR ")
    );
    fs::write(&path, "{}").unwrap();
    assert_eq!(invoke("true", "0").status.code(), Some(2));
    fs::write(path, registry.to_string()).unwrap();
    fs::remove_file(cwd.join("changed-paths")).unwrap();
    let missing = invoke("true", "0");
    assert_eq!(missing.status.code(), Some(2));
    assert!(missing.stdout.is_empty());
}

const BASE: &str = "1111111111111111111111111111111111111111";
const TREE: &str = "2222222222222222222222222222222222222222";
const LOCK_PATTERN: &str = "src/**/packages.lock.json";
const PROJECT: &str = "src/m/m.csproj";
const ACTIVE: &str = "STRATALINT_CI_COMPUTE_ACTIVE";
const BUDGET: &str = "STRATALINT_CI_COMPUTE_BUDGET";
const CHANGED: &str = "CI_CHANGED_PATHS_FILE";

fn gate_mock(program: &Path) {
    use std::io::Write;

    let program = program.file_name().unwrap().to_str().unwrap();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut trace = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("trace")
        .unwrap();
    let observation = json!({
        "program": program, "argv": args,
        "base": env::var("CI_BASE").ok(), "changed": env::var(CHANGED).ok(),
        "active": env::var(ACTIVE).ok(), "budget": env::var(BUDGET).ok(),
        "prepared": env::var("CI_DOTNET_PREPARED").ok(), "path": env::var("PATH").unwrap(),
    });
    writeln!(trace, "{observation}").unwrap();

    let outcome = |stage| {
        let code = env::var(stage).map_or(0, |value| value.parse().unwrap());
        if code == -15 {
            unsafe extern "C" {
                fn raise(signal: std::ffi::c_int) -> std::ffi::c_int;
            }
            // Exercise ExitStatus::signal at the real Unix process boundary.
            unsafe { raise(15) };
            panic!("SIGTERM did not terminate the mock");
        }
        if code != 0 {
            eprintln!("mock {stage} exited {code}");
            exit(code);
        }
    };
    match program {
        "git" => {
            assert_eq!(
                args,
                ["rev-parse", "--verify", "--end-of-options", "HEAD^{commit}"]
            );
            assert_eq!(env::var("GIT_OPTIONAL_LOCKS").unwrap(), "0");
            println!("{BASE}");
        }
        "chrono-ci" => match args[0].as_str() {
            "worktree-paths" => {
                assert_eq!(args, ["worktree-paths", BASE, "/dev/stdout"]);
                print!("{}\0", env::var("GATE_PATHS").unwrap().replace('|', "\0"));
            }
            "worktree-tree" => {
                assert_eq!(args, ["worktree-tree", "sha1"]);
                println!("{TREE}");
            }
            "select-path-units" => {
                assert_eq!(args.len(), 2);
                let paths = fs::read_to_string(&args[1]).unwrap();
                let rules: Vec<String> = serde_json::from_reader(io::stdin()).unwrap();
                if rules[0] == "[scope]" {
                    assert_eq!(rules.len(), 2);
                    print!("{}", json!({"scope": paths.contains("reach.lean\0")}));
                } else {
                    assert_eq!(
                        rules,
                        [
                            "[a]",
                            "change",
                            "[current]",
                            "*.lean",
                            "[z]",
                            "change",
                            "[m]",
                            "change"
                        ]
                    );
                    let selected = paths.contains("change\0");
                    print!(
                        "{}",
                        json!({"a":selected, "current":paths.contains("reach.lean\0"), "z":selected, "m":selected})
                    );
                }
            }
            "budget-seconds" => {
                assert_eq!(args[1], "restore");
                assert_eq!(args[3..], ["21600", "7200"]);
                let budget = Path::new(&args[2]);
                match budget.file_name().unwrap().to_str().unwrap() {
                    "m-budget" | "budget" => outcome("ALLOWANCE_EXIT"),
                    "current-budget" => outcome("CURRENT_ALLOWANCE_EXIT"),
                    "z-budget" | "a-budget" => {}
                    _ => panic!("unexpected budget: {budget:?}"),
                }
                fs::write(budget, "7200").unwrap();
                println!("mock allowance stdout");
            }
            "sibling-files" => {
                assert_eq!(args, ["sibling-files", ".csproj"]);
                assert!(Path::new("src/m/packages.lock.json").is_file());
                let patterns: Vec<String> = serde_json::from_reader(io::stdin()).unwrap();
                assert_eq!(patterns, [LOCK_PATTERN]);
                outcome("SELECTOR_EXIT");
                let projects =
                    env::var("SELECTOR_PROJECTS").unwrap_or_else(|_| json!([PROJECT]).to_string());
                print!("{projects}");
            }
            "run-budget" => {
                assert_eq!(args[2..6], ["21600", ACTIVE, "--shell-status", "--"]);
                assert_eq!(fs::read_to_string(&args[1]).unwrap(), "7200");
                assert_eq!(env::var(BUDGET).unwrap(), args[1]);
                if args[6] == "bash" {
                    assert_eq!(args[7..11], ["-e", "-o", "pipefail", "-c"]);
                    if let Ok(manifest) = env::var(CHANGED) {
                        assert_eq!(
                            fs::read_to_string(manifest).unwrap(),
                            format!("{}\0", env::var("GATE_PATHS").unwrap().replace('|', "\0"))
                        );
                    }
                    outcome(match args[11].as_str() {
                        "unit z" => "FIRST_EXIT",
                        "unit m" => "MIDDLE_EXIT",
                        "unit a" => "LAST_EXIT",
                        command => panic!("unexpected unit: {command}"),
                    });
                } else {
                    let status = Command::new(&args[6])
                        .args(&args[7..])
                        .env(ACTIVE, "1")
                        .status()
                        .unwrap();
                    exit(status.code().unwrap());
                }
            }
            _ => panic!("unexpected Chrono command: {args:?}"),
        },
        "dotnet" => {
            if args[0] == "restore" {
                assert_eq!(args[2..], ["--locked-mode"]);
                match args[1].as_str() {
                    PROJECT => outcome("RESTORE_EXIT"),
                    "judge.csproj" => outcome("JUDGE_RESTORE_EXIT"),
                    project => panic!("unexpected project: {project}"),
                }
                println!("mock restore stdout");
            } else if args[0] == "build" {
                assert_eq!(args, ["build", "judge.csproj", "--no-restore"]);
                outcome("JUDGE_BUILD_EXIT");
            } else if args.get(1).is_some_and(|s| s == "content-check") {
                assert_eq!(fs::read(&args[6]).unwrap(), b"A.lean\0");
                assert_eq!(fs::read(&args[8]).unwrap(), b"reach.lean\0");
            } else {
                assert_eq!(
                    args,
                    [
                        "tools/StrataLint.Cli/bin/Release/net10.0/StrataLint.dll",
                        "check-source",
                        "--current",
                        "--protected-base",
                        BASE
                    ]
                );
                outcome("SOURCE_EXIT");
            }
        }
        "installed content" => {
            assert_eq!(args[..3], ["content-check", "--scoped", "--report"]);
            assert!(Path::new(&args[3]).is_file());
            assert_eq!(args[4], "--targets-from");
            assert_eq!(fs::read(&args[5]).unwrap(), b"A.lean\0");
            assert_eq!(args[6], "--paths-from");
            assert_eq!(fs::read(&args[7]).unwrap(), b"reach.lean\0");
            assert_eq!(args.len(), 8);
            outcome("SCOPED_CONTENT_EXIT");
        }
        "installed current" => {
            assert_eq!(args[0..2], ["check-current", "--changed-paths-from"]);
            assert_eq!(
                fs::read_to_string(&args[2]).unwrap(),
                "reach.lean\0change\0"
            );
            assert_eq!(args[3], "--scoped-reports-from");
            let paths = fs::read_to_string(&args[4]).unwrap();
            assert!(Path::new(paths.strip_suffix('\0').unwrap()).is_file());
            assert_eq!(args.len(), 5);
        }
        "installed delta" => {
            assert_eq!(
                args[..4],
                [
                    "check-delta",
                    "--protected-base",
                    BASE,
                    "--changed-paths-from"
                ]
            );
            assert_eq!(
                fs::read_to_string(&args[4]).unwrap(),
                "reach.lean\0change\0"
            );
            assert_eq!(args[5], "--scoped-reports-from");
            let paths = fs::read_to_string(&args[6]).unwrap();
            assert!(Path::new(paths.strip_suffix('\0').unwrap()).is_file());
            assert_eq!(args.len(), 7);
            outcome("PROTECTED_DELTA_EXIT");
        }
        "installed admission" => {
            assert_eq!(
                args,
                ["check-source", "--current", "--protected-base", BASE]
            );
            outcome("SOURCE_EXIT");
        }
        "elan" => {
            assert_eq!(args, ["run", "fixture-pin", "lake", "--version"]);
            outcome("ELAN_EXIT");
        }
        "trureturing-scribe" => {
            assert_eq!(args[..3], ["lean-inputs", "--affected", "--paths-from"]);
            assert!(
                fs::read_to_string(&args[3])
                    .unwrap()
                    .contains("reach.lean\0")
            );
            assert_eq!(args[4..], ["--base", BASE]);
            outcome("SCRIBE_EXIT");
            print!(
                "{}",
                json!({"targets":["A"], "programs":[], "paths":["reach.lean"]})
            );
        }
        "python3" => {
            assert_eq!(
                args,
                [
                    "-I",
                    "-B",
                    ".github/scripts/install-tools.py",
                    "--cache-revision",
                    BASE
                ]
            );
            outcome("INSTALL_EXIT");
        }
        "make" => {
            assert!(matches!(
                args[0].as_str(),
                "lean-report-prepare" | "lean-report-scoped"
            ));
            assert_eq!(args[1], "LEAN_TARGETS=A");
            if args[0] == "lean-report-prepare" {
                outcome("REPORT_EXIT");
            } else {
                fs::write(env::var_os("LEAN_REPORT").unwrap(), b"{}").unwrap();
            }
        }
        _ => panic!("unexpected program: {program} {args:?}"),
    }
}

fn check_receipts(stdout: &[u8], expected: &[(&str, &str, Option<u8>)]) {
    let actual: Vec<Value> = std::str::from_utf8(stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("CI_CHECK "))
        .map(|record| serde_json::from_str(record).unwrap())
        .collect();
    let expected: Vec<_> = expected
        .iter()
        .map(|(check, status, code)| json!({"check": check, "status": status, "raw_exit": code, "exit": code}))
        .collect();
    assert_eq!(actual, expected);
}

fn exercise_gate() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("Meta")).unwrap();
    fs::create_dir_all(root.join("src/m")).unwrap();
    fs::write(root.join("src/m/packages.lock.json"), "{}").unwrap();
    fs::write(root.join(PROJECT), "<Project/>").unwrap();
    fs::write(root.join("lean-toolchain"), "fixture-pin\n").unwrap();
    let unit = |name, dotnet, lean, locks| {
        json!({
            "command": format!("unit {name}"), "project": "", "dotnet": dotnet,
            "lean": lean, "cache-dependency-path": locks,
        })
    };
    let registry = json!({
        "CI_UNITS": ["[a]", "change", "[current]", "*.lean", "[z]", "change", "[m]", "change"],
        "units": {
            "z": unit("z", false, "none", ""),
            "m": unit("m", true, "none", LOCK_PATTERN),
            "a": unit("a", false, "none", ""),
        },
        "current": {"report_paths": "*.lean", "delta_paths": "*.lean", "judge_build_args": ["judge.csproj"]},
    });
    fs::write(root.join("Meta/ci-units.json"), registry.to_string()).unwrap();
    let exe = env::current_exe().unwrap();
    let bin = root.join("bin");
    let elan_bin = root.join(".elan/bin");
    fs::create_dir(&bin).unwrap();
    fs::create_dir_all(&elan_bin).unwrap();
    for name in [
        "git",
        "chrono-ci",
        "dotnet",
        "python3",
        "make",
        "trureturing-scribe",
        "installed admission",
        "installed content",
        "installed current",
        "installed delta",
    ] {
        symlink(&exe, bin.join(name)).unwrap();
    }
    symlink(&exe, elan_bin.join("elan")).unwrap();
    let actions = root.join("actions");
    fs::write(&actions, "prior=1\n").unwrap();
    let invoke = |argv: &[&str], changed, inputs: &[(&str, &str)], expected: u8| {
        fs::write(root.join("trace"), "").unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(argv)
            .current_dir(root)
            .env_clear()
            .env("PATH", &bin)
            .env("HOME", root)
            .env("TMPDIR", root)
            .env("GITHUB_OUTPUT", &actions)
            .env("GATE_PATHS", changed)
            .env("GATE_MOCK", "1")
            .env("TRURETURING_ADMISSION", bin.join("installed current"))
            .env("TRURETURING_DELTA_ADMISSION", bin.join("installed delta"))
            .env("CI_DOTNET_PREPARED", "inherited")
            .env(BUDGET, root.join("inherited-budget"))
            .envs(inputs.iter().copied())
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(i32::from(expected)),
            "{argv:?} {inputs:?}\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(fs::read_to_string(&actions).unwrap(), "prior=1\n");
        assert!(!root.join("inherited-budget").exists());
        let trace: Vec<Value> = fs::read_to_string(root.join("trace"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (out, trace)
    };

    let gate = ["local-gate", "HEAD", "pull-request"];
    let first_failed = ("z", "failure", Some(7));
    let final_failed = ("local-gate", "failure", Some(7));
    let restore_ok = ("restore:src/m/m.csproj", "success", Some(0));
    let last_ok = ("a", "success", Some(0));
    let middle_blocked = ("m", "blocked", None);
    let last_blocked = ("a", "blocked", None);

    let (out, _) = invoke(&gate, "change", &[("FIRST_EXIT", "7")], 7);
    check_receipts(
        &out.stdout,
        &[
            first_failed,
            restore_ok,
            ("m", "success", Some(0)),
            last_ok,
            final_failed,
        ],
    );
    for (projects, diagnostic) in [
        ("[]", "no projects selected for dependency restoration"),
        ("{}", "invalid type: map, expected a sequence"),
    ] {
        for first in [7, 0] {
            let expected = if first == 0 { 2 } else { first };
            let (out, _) = invoke(
                &gate,
                "change",
                &[
                    ("FIRST_EXIT", &first.to_string()),
                    ("SELECTOR_PROJECTS", projects),
                ],
                expected,
            );
            assert!(String::from_utf8_lossy(&out.stderr).contains(diagnostic));
            check_receipts(
                &out.stdout,
                &[
                    if first == 0 {
                        ("z", "success", Some(0))
                    } else {
                        first_failed
                    },
                    middle_blocked,
                    last_ok,
                    ("local-gate", "failure", Some(expected)),
                ],
            );
        }
    }
    let (out, _) = invoke(
        &gate,
        "change",
        &[("FIRST_EXIT", "7"), ("MIDDLE_EXIT", "143")],
        7,
    );
    check_receipts(
        &out.stdout,
        &[
            first_failed,
            restore_ok,
            ("m", "cancelled", Some(143)),
            last_blocked,
            final_failed,
        ],
    );
    for (stage, before_budget) in [
        ("ALLOWANCE_EXIT", true),
        ("SELECTOR_EXIT", false),
        ("RESTORE_EXIT", false),
    ] {
        for (exit_value, raw, last) in [("-15", 143, last_blocked), ("9", 9, last_ok)] {
            for first in [0, 7] {
                let expected = if first == 0 { raw } else { first };
                let (out, _) = invoke(
                    &gate,
                    "change",
                    &[("FIRST_EXIT", &first.to_string()), (stage, exit_value)],
                    expected,
                );
                let mut receipts = vec![if first == 0 {
                    ("z", "success", Some(0))
                } else {
                    first_failed
                }];
                if before_budget {
                    receipts.push(restore_ok);
                } else if stage == "RESTORE_EXIT" {
                    receipts.push((
                        "restore:src/m/m.csproj",
                        if raw == 143 { "cancelled" } else { "failure" },
                        Some(raw),
                    ));
                }
                receipts.extend([
                    middle_blocked,
                    last,
                    ("local-gate", "failure", Some(expected)),
                ]);
                check_receipts(&out.stdout, &receipts);
            }
        }
    }
    for (argv, stage) in [
        (&["unit", "m", "--prepare"][..], "SELECTOR_EXIT"),
        (&["local-unit", "m"][..], "SELECTOR_EXIT"),
        (&["local-unit", "m"][..], "ALLOWANCE_EXIT"),
    ] {
        for code in ["-15", "9"] {
            let (out, _) = invoke(argv, "change", &[(stage, code)], 2);
            assert!(String::from_utf8_lossy(&out.stderr).contains("CI_CHECK_ERROR"));
            let expected = if stage == "ALLOWANCE_EXIT" {
                &[restore_ok][..]
            } else {
                &[]
            };
            check_receipts(&out.stdout, expected);
        }
    }

    fs::write(root.join("Meta/tools-release.json"), "{}").unwrap();
    let selected = "reach.lean|change";
    let (out, _) = invoke(&gate, selected, &[("INSTALL_EXIT", "17")], 17);
    check_receipts(&out.stdout, &[("cache-base-tools", "failure", Some(17))]);

    let cache_ok = ("cache-base-tools", "success", Some(0));
    let build_ok = ("build-judge", "success", Some(0));
    let judge_ok = ("restore:judge", "success", Some(0));
    let plan_ok = ("lean-plan", "success", Some(0));
    let elan_ok = ("prepare:lean-toolchain", "success", Some(0));
    let current_ok = ("current", "success", Some(0));
    let later_units = [
        ("z", "success", Some(0)),
        restore_ok,
        ("m", "success", Some(0)),
        last_ok,
    ];
    let blocked_units = [("z", "blocked", None), middle_blocked, last_blocked];
    let installed = bin.join("installed admission");
    let (source, trace) = invoke(
        &gate,
        selected,
        &[
            ("TRURETURING_SOURCE_ADMISSION", installed.to_str().unwrap()),
            ("JUDGE_RESTORE_EXIT", "9"),
            ("SOURCE_EXIT", "1"),
        ],
        1,
    );
    let output = String::from_utf8(source.stdout).unwrap();
    assert!(
        output.contains(r#""check":"source""#)
            && output.contains(r#""check":"pr-lean","status":"blocked""#)
    );
    assert!(
        trace
            .iter()
            .any(|entry| entry["program"] == "installed admission")
    );
    assert!(
        !trace
            .iter()
            .any(|entry| entry["program"] == "dotnet" && entry["argv"][1] == "judge.csproj")
    );
    let content = bin.join("installed content");
    let delta = bin.join("installed delta");
    for (binding, path, child, status, expected) in [
        (
            "TRURETURING_SCRIBE_CONTENT",
            &content,
            "SCOPED_CONTENT_EXIT",
            "0",
            0,
        ),
        (
            "TRURETURING_SCRIBE_CONTENT",
            &content,
            "SCOPED_CONTENT_EXIT",
            "19",
            19,
        ),
        (
            "TRURETURING_DELTA_ADMISSION",
            &delta,
            "PROTECTED_DELTA_EXIT",
            "3",
            0,
        ),
        (
            "TRURETURING_DELTA_ADMISSION",
            &delta,
            "PROTECTED_DELTA_EXIT",
            "17",
            17,
        ),
    ] {
        let (_, trace) = invoke(
            &gate,
            selected,
            &[(binding, path.to_str().unwrap()), (child, status)],
            expected,
        );
        assert!(
            trace
                .iter()
                .any(|entry| entry["program"] == path.file_name().unwrap().to_str().unwrap())
        );
    }
    for input in [vec![], vec![(ACTIVE, "1")]] {
        let (out, trace) = invoke(&gate, selected, &input, 0);
        let mut receipts = vec![
            cache_ok,
            judge_ok,
            build_ok,
            ("source", "success", Some(0)),
            plan_ok,
            elan_ok,
            ("pr-lean", "success", Some(0)),
            current_ok,
        ];
        receipts.extend(later_units);
        receipts.push(("local-gate", "success", Some(0)));
        check_receipts(&out.stdout, &receipts);
        assert!(!String::from_utf8_lossy(&out.stdout).contains("mock allowance stdout"));

        let expected_path = env::join_paths([&elan_bin, &bin]).unwrap();
        for child in &trace {
            let program = child["program"].as_str().unwrap();
            let argv = child["argv"].as_array().unwrap();
            let first = argv[0].as_str().unwrap();
            let wrapper = program == "chrono-ci" && first == "run-budget";
            let unit = wrapper && argv[6] == "bash";
            let planner =
                program == "trureturing-scribe" || wrapper && argv[7] == "write-lean-plan";
            assert_eq!(
                child["base"],
                if planner { json!(BASE) } else { Value::Null },
                "{child}"
            );
            assert_eq!(child["changed"].is_string(), unit, "{child}");
            let prepared = if unit {
                if argv[11] == "unit m" { "1" } else { "0" }
            } else {
                "inherited"
            };
            assert_eq!(child["prepared"], prepared, "{child}");
            let local_prep = program == "elan"
                || program == "chrono-ci" && first == "sibling-files"
                || program == "dotnet" && first == "restore" && argv[1] == PROJECT;
            if local_prep {
                assert_eq!(child["path"], expected_path.to_str().unwrap(), "{child}");
                let budget = child["budget"].as_str().unwrap();
                if program == "elan" {
                    assert!(budget.ends_with("/current-budget"), "{child}");
                } else {
                    assert!(budget.is_empty(), "{child}");
                }
            }
            if local_prep
                || wrapper
                || first == "budget-seconds"
                || first == "-I"
                || program == "dotnet" && first == "restore"
            {
                assert_eq!(child["active"], "0", "{child}");
            }
        }
    }

    for (variable, value, expected, mut receipts, continue_units) in [
        (
            "SOURCE_EXIT",
            "1",
            1,
            vec![
                cache_ok,
                judge_ok,
                build_ok,
                ("source", "failure", Some(1)),
                ("pr-lean", "blocked", None),
            ],
            false,
        ),
        (
            "JUDGE_RESTORE_EXIT",
            "9",
            9,
            vec![
                cache_ok,
                ("restore:judge", "failure", Some(9)),
                ("source", "blocked", None),
                plan_ok,
                elan_ok,
                ("pr-lean", "success", Some(0)),
            ],
            true,
        ),
        (
            "CURRENT_ALLOWANCE_EXIT",
            "-15",
            143,
            vec![
                cache_ok,
                ("source", "blocked", None),
                ("pr-lean", "blocked", None),
            ],
            false,
        ),
        (
            "CURRENT_ALLOWANCE_EXIT",
            "1",
            1,
            vec![
                cache_ok,
                ("source", "blocked", None),
                ("pr-lean", "blocked", None),
            ],
            true,
        ),
        (
            "SCRIBE_EXIT",
            "17",
            17,
            vec![
                cache_ok,
                judge_ok,
                build_ok,
                ("source", "success", Some(0)),
                ("lean-plan", "failure", Some(17)),
                ("pr-lean", "blocked", None),
            ],
            true,
        ),
    ] {
        let (out, _) = invoke(&gate, selected, &[(variable, value)], expected);
        receipts.push(("current", "failure", Some(expected)));
        receipts.extend(if continue_units {
            later_units.as_slice()
        } else {
            blocked_units.as_slice()
        });
        receipts.push(("local-gate", "failure", Some(expected)));
        check_receipts(&out.stdout, &receipts);
    }
    let (out, _) = invoke(
        &gate,
        selected,
        &[("SOURCE_EXIT", "2"), ("REPORT_EXIT", "143")],
        2,
    );
    let mut receipts = vec![
        cache_ok,
        judge_ok,
        build_ok,
        ("source", "failure", Some(2)),
        plan_ok,
        elan_ok,
        ("pr-lean", "cancelled", Some(143)),
        ("current", "failure", Some(2)),
    ];
    receipts.extend(later_units);
    receipts.push(("local-gate", "failure", Some(2)));
    check_receipts(&out.stdout, &receipts);

    fs::write(root.join("lean-toolchain"), "").unwrap();
    let (out, _) = invoke(&gate, selected, &[("SOURCE_EXIT", "9")], 9);
    assert!(String::from_utf8_lossy(&out.stderr).contains("empty Lean toolchain pin"));
    let mut receipts = vec![
        cache_ok,
        judge_ok,
        build_ok,
        ("source", "failure", Some(9)),
        plan_ok,
        ("pr-lean", "blocked", None),
        ("current", "failure", Some(9)),
    ];
    receipts.extend(later_units);
    receipts.push(("local-gate", "failure", Some(9)));
    check_receipts(&out.stdout, &receipts);

    for invalid in ["", "{"] {
        fs::write(root.join("Meta/ci-units.json"), invalid).unwrap();
        let (out, _) = invoke(&gate, selected, &[], 2);
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("CI_CHECK_ERROR"));
    }
}
