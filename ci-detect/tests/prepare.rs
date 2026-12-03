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
    match Path::new(&program).file_name().and_then(OsStr::to_str) {
        Some("chrono-ci") => {
            let args: Vec<_> = env::args().skip(1).collect();
            if args == ["worktree-inventory"] {
                println!(
                    "{}",
                    json!([
                        {"path":".gitignore", "index_mode":"100644", "kind":"regular",
                            "effective_mode":"100644", "link_target":null},
                        {"path":"Generated/fixture.txt", "index_mode":null, "kind":"regular",
                            "effective_mode":"100644", "link_target":null}
                    ])
                );
                return;
            }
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
        Some("trureturing-scribe") => {
            let args: Vec<_> = env::args().skip(1).collect();
            match args
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice()
            {
                ["filemap", "--generated-artifacts"] => println!(
                    "{}",
                    json!([{"path":"Generated/fixture.txt", "producer":"reader", "artifact_id":"Fixture"}])
                ),
                ["filemap", "--actor-bindings"] => {
                    println!("{}", env::var("MOCK_SCRIBE_BINDINGS").unwrap());
                }
                ["filemap", "--sdk-actor-binding"] => {
                    if let Ok(usage) = env::var("MOCK_SDK_USAGE") {
                        eprintln!("{usage}");
                        exit(2);
                    }
                    println!("{}", env::var("MOCK_SDK_BINDING").unwrap());
                }
                ["filemap", "--release-actor-binding"] => {
                    println!("{}", env::var("MOCK_RELEASE_BINDING").unwrap());
                    if env::var_os("MOCK_RELEASE_FAILURE").is_some() {
                        eprintln!("release binding provider failed");
                        exit(17);
                    }
                }
                _ => panic!("unexpected Scribe arguments: {args:?}"),
            }
        }
        _ => {
            exercise();
            filemap_scribe_directory_bindings();
        }
    }
}

fn filemap_scribe_directory_bindings() {
    const LEGACY: &str = r#"{"ScribeEmitter":"StrataLint.Scribe.ScribeEmitter","ScribeCompiler":"StrataLint.Scribe.ScribeScriptHost"}"#;
    const RELEASE: &str = r#"{"ScribeReleaseCommands":"StrataLint.Scribe.ScribeReleaseCommands"}"#;
    const RULE: &str = r#"{ pattern = "Generated/scribe-release/**", kind = "generated", admission_plane = "content", produced_by = "ScribeReleaseCommands", consumed_by = ["ScribeReleaseCommands", "reader"], verified_by = ["ScribeReleaseCommands"], artifact_id = "none", runtime_disposition = "run-local" }"#;
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path();
    fs::create_dir(cwd.join("Meta")).unwrap();
    fs::create_dir(cwd.join(".git")).unwrap();
    fs::create_dir(cwd.join("Generated")).unwrap();
    fs::write(cwd.join("Generated/fixture.txt"), "fixture\n").unwrap();
    fs::write(
        cwd.join(".gitignore"),
        ".caller-review-prompt.md\n.echo-review.md\n.sshx-*\n",
    )
    .unwrap();
    fs::write(cwd.join("scope.json"), r#"{"paths":[],"actors":true}"#).unwrap();
    fs::write(
        cwd.join("Meta/domains.yaml"),
        "domains:\n  Algebra:\n    stratum: S3\n    definition: Algebra\n",
    )
    .unwrap();
    let exe = env::current_exe().unwrap();
    for name in ["chrono-ci", "trureturing-scribe"] {
        symlink(&exe, cwd.join(name)).unwrap();
    }
    let write_rule = |rule: &str| {
        fs::write(cwd.join("Meta/FILEMAP.toml"), format!(r#"schema_version = 6
files = [
  {{ pattern = ".gitignore", kind = "program", admission_plane = "judge", produced_by = "none", consumed_by = ["reader"], verified_by = ["repository-policy"], artifact_id = "none", runtime_disposition = "committed-source" }},
  {{ pattern = "Generated/fixture.txt", kind = "generated", admission_plane = "content", produced_by = "reader", consumed_by = ["reader"], verified_by = ["reader"], artifact_id = "Fixture", mode = "100644", history_requirement = "not-required", runtime_disposition = "run-local" }},
  {rule},
]
[residence_policy]
case_id = "Case"
desired = "plain source"
known_violation_count = 0
status = "closed"
[evidence.artifact_kinds.json]
profile = "structured-json"
selectors = ["content"]
path_selectors = ["formal"]
"#)).unwrap();
    };
    let command =
        |args: &[&str], setting: Option<&str>, legacy: Option<&str>, binding: Option<&str>| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"));
            command
                .arg("filemap-conform")
                .args(args)
                .current_dir(cwd)
                .env("PATH", cwd)
                .env_remove("TRURETURING_FILEMAP_SCRIBE_RELEASE_BINDING")
                .env_remove("TRURETURING_FILEMAP_SCRIBE_BINDINGS")
                .env_remove("TRURETURING_FILEMAP_SCRIBE_SDK_BINDING")
                .env_remove("MOCK_SDK_USAGE")
                .env_remove("MOCK_SDK_BINDING")
                .env_remove("MOCK_RELEASE_BINDING")
                .env_remove("MOCK_RELEASE_FAILURE")
                .env_remove("MOCK_SCRIBE_BINDINGS");
            if let Some(setting) = setting {
                command.env("TRURETURING_FILEMAP_SCRIBE_RELEASE_BINDING", setting);
            }
            if let Some(legacy) = legacy {
                command
                    .env("TRURETURING_FILEMAP_SCRIBE_BINDINGS", "1")
                    .env("MOCK_SCRIBE_BINDINGS", legacy);
            }
            if let Some(binding) = binding {
                command.env("MOCK_RELEASE_BINDING", binding);
            }
            command
        };
    let scope = ["--scope", "scope.json"];
    write_rule(RULE);
    let legacy = command(&scope, None, Some(LEGACY), None).output().unwrap();
    assert_eq!(legacy.status.code(), Some(1), "{legacy:?}");
    let baseline = String::from_utf8_lossy(&legacy.stdout);
    for field in ["produced_by", "consumed_by", "verified_by"] {
        assert!(baseline.contains(&format!("FILEMAP-ACTOR-DANGLING Generated/scribe-release/**: {field} names ScribeReleaseCommands")), "{baseline}");
    }
    for setting in [None, Some(""), Some("0"), Some("true")] {
        let off = command(&scope, setting, None, None).output().unwrap();
        assert_eq!(off.status, legacy.status, "{off:?}");
        assert_eq!(off.stdout, legacy.stdout);
        assert_eq!(off.stderr, legacy.stderr);
    }
    for (args, legacy) in [(&[][..], None), (&scope[..], Some(LEGACY))] {
        let admitted = command(args, Some("1"), legacy, Some(RELEASE))
            .output()
            .unwrap();
        assert_eq!(admitted.status.code(), Some(0), "{admitted:?}");
        assert!(admitted.stderr.is_empty());
    }

    for (rule, code, role) in [
        (RULE.replace("scribe-release/**", "scribe-release/*"), "FILEMAP-ACTOR-DANGLING", "verified_by names"),
        (RULE.replace("scribe-release/**", "scribe-release/item" ).replace("artifact_id = \"none\"", "artifact_id = \"Item\", mode = \"100644\", history_requirement = \"not-required\""), "FILEMAP-ACTOR-DANGLING", "produced_by names"),
        (RULE.replace("scribe-release/**", "scribe-fetch/**"), "FILEMAP-ACTOR-DANGLING", "produced_by names"),
        (RULE.replace("Generated/scribe-release/**", "Meta/scribe-fetch/mise.toml").replace("\"generated\"", "\"program\"").replace("\"run-local\"", "\"committed-source\""), "FILEMAP-ACTOR-DANGLING", "consumed_by names"),
        (RULE.replace("\"generated\"", "\"program\"").replace("\"run-local\"", "\"committed-source\""), "FILEMAP-ACTOR-DANGLING", "verified_by names"),
        (RULE.replace("\"run-local\"", "\"committed-source\""), "FILEMAP-ACTOR-DANGLING", "verified_by names"),
        (RULE.replace("ScribeReleaseCommands", "ScribeReleaseCommand"), "FILEMAP-ACTOR-DANGLING", "verified_by names"),
        (RULE.replace("Generated/scribe-release/**", "Meta/other.json").replace("\"generated\"", "\"data\"").replace("\"run-local\"", "\"committed-source\""), "FILEMAP-DATA-VERIFIER-DANGLING", "verified_by names"),
    ] {
        write_rule(&rule);
        let out = command(&scope, Some("1"), Some(LEGACY), Some(RELEASE)).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.lines().any(|line| line.starts_with(code) && line.contains(role)), "{stdout}");
    }

    write_rule(RULE);
    let assert_infrastructure = |out: std::process::Output, diagnostic: &str| {
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(out.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.starts_with("INFRASTRUCTURE_FAILURE filemap-conform:"));
        assert!(stderr.contains(diagnostic), "{stderr}");
    };
    for invalid in [
        "{}",
        "null",
        "{",
        "[]",
        LEGACY,
        r#"["StrataLint.Scribe.ScribeReleaseCommands"]"#,
        r#"{"ScribeReleaseCommands":null}"#,
        r#"{"ScribeReleaseCommands":"StrataLint.Scribe.FetchCommands"}"#,
        r#"{"ScribeReleaseCommands":"StrataLint.Scribe.ScribeReleaseCommands","Extra":"X"}"#,
        r#"{"ScribeReleaseCommands":"StrataLint.Scribe.ScribeReleaseCommands","ScribeReleaseCommands":"StrataLint.Scribe.ScribeReleaseCommands"}"#,
    ] {
        let out = command(&scope, Some("1"), None, Some(invalid))
            .output()
            .unwrap();
        assert_infrastructure(out, "release");
    }
    let failed = command(&scope, Some("1"), None, Some(RELEASE))
        .env("MOCK_RELEASE_FAILURE", "1")
        .output()
        .unwrap();
    assert_infrastructure(failed, "release binding provider failed");
    let extended_legacy =
        LEGACY.trim_end_matches('}').to_owned() + "," + RELEASE.trim_start_matches('{');
    let out = command(&scope, Some("1"), Some(&extended_legacy), Some(RELEASE))
        .output()
        .unwrap();
    assert_infrastructure(out, "unknown field `ScribeReleaseCommands`");

    const SDK: &str = r#"{"ScribeSdkAdmission":"StrataLint.Scribe.ScribeSdkAdmission","ScribeSdkBatch":"StrataLint.Scribe.ScribeSdkBatch"}"#;
    let sdk_rule = RULE
        .replace("Generated/scribe-release/**", "build/scribe-sdk/**")
        .replace("ScribeReleaseCommands", "ScribeSdkAdmission");
    write_rule(&sdk_rule);
    let sdk_command = |binding| {
        command(&scope, Some("1"), Some(LEGACY), Some(RELEASE))
            .env("TRURETURING_FILEMAP_SCRIBE_SDK_BINDING", "1")
            .env("MOCK_SDK_BINDING", binding)
            .output()
            .unwrap()
    };
    assert_eq!(sdk_command(SDK).status.code(), Some(0));
    let disabled = command(&scope, Some("1"), Some(LEGACY), Some(RELEASE))
        .output()
        .unwrap();
    assert_eq!(disabled.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&disabled.stdout)
            .matches("names ScribeSdkAdmission")
            .count(),
        3
    );
    for invalid in [
        RELEASE,
        "{}",
        "[]",
        r#"{"ScribeSdkAdmission":"StrataLint.Scribe.ScribeSdkAdmission","ScribeSdkBatch":"wrong"}"#,
    ] {
        assert_infrastructure(sdk_command(invalid), "SDK");
    }
    let previous_usage = "usage: dotnet run --project tools/StrataLint.Scribe -- emit-selected | filemap [--check|--generated-artifacts|--actor-bindings|--release-actor-binding] | lean-inputs";
    let previous_query = |usage: &str| {
        command(&scope, Some("1"), Some(LEGACY), Some(RELEASE))
            .env("TRURETURING_FILEMAP_SCRIBE_SDK_BINDING", "1")
            .env("MOCK_SDK_USAGE", usage)
            .output()
            .unwrap()
    };
    let profile = cwd.join("Meta/filemap-producer");
    fs::create_dir(&profile).unwrap();
    let old_pin = r#"[tools."http:trureturing-scribe-filemap"]
version = "source-57bf9e8d8eb9"
checksum = "sha256:c8d007b3a889dc9e1d6298a294990cafde8c593e0eba023d8ee1fb5a9271a40b"
"#;
    assert_infrastructure(previous_query(previous_usage), "--sdk-actor-binding");
    fs::write(profile.join("mise.toml"), old_pin).unwrap();
    let historical = previous_query(previous_usage);
    assert_eq!(historical.status, disabled.status);
    assert_eq!(historical.stdout, disabled.stdout);
    assert_infrastructure(previous_query("SDK build failed"), "--sdk-actor-binding");
    fs::write(
        profile.join("mise.toml"),
        old_pin.replace("c8d007b3", "12345678"),
    )
    .unwrap();
    assert_infrastructure(previous_query(previous_usage), "--sdk-actor-binding");

    for changed in [
        sdk_rule.replace("build/scribe-sdk/**", "Generated/scribe-release/**"),
        sdk_rule.replace("build/scribe-sdk/**", "build/scribe-sdk/*"),
        sdk_rule.replace("ScribeSdkAdmission", "ScribeSdkBatch"),
    ] {
        write_rule(&changed);
        let rejected = sdk_command(SDK);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(String::from_utf8_lossy(&rejected.stdout).contains("FILEMAP-ACTOR-DANGLING"));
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
