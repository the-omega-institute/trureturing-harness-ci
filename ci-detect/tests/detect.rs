use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, process::Command};

fn registry() -> Value {
    json!({
        "CI_UNITS": ["[z]", "z/*", "[current]", "*", "[*]", "shared", "[a]", "a/*"],
        "current": {"report_paths": "report/*", "delta_paths": "src/*\nreport/src/*", "judge_build_args": ["build"]},
        "units": {
            "z": {"command": "build", "project": "", "dotnet": false, "lean": "build", "cache-dependency-path": ""},
            "a": {"command": "", "project": "one", "dotnet": true, "lean": "none", "cache-dependency-path": "one\ntwo"}
        }
    })
}

fn detect(input: &str, manifest: &[u8]) -> (i32, String, String) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for args in [
        vec!["init", "--quiet"],
        vec![
            "-c",
            "user.name=CI",
            "-c",
            "user.email=ci@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
    }
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/ci-units.json"), input).unwrap();
    fs::write(root.join("paths"), manifest).unwrap();
    let out = root.join("outputs");
    fs::write(&out, "prior=kept\n").unwrap();
    let p = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-detect"))
        .arg("paths")
        .current_dir(root)
        .env("GITHUB_OUTPUT", &out)
        .env("GITHUB_EVENT_NAME", "pull_request")
        .env_remove("CI_BASE")
        .output()
        .unwrap();
    (
        p.status.code().unwrap(),
        fs::read_to_string(out).unwrap(),
        String::from_utf8(p.stdout).unwrap(),
    )
}

#[test]
fn emits_bound_selections_in_source_order() {
    let source = registry().to_string();
    let source = format!("\u{feff}{source}");
    let revision: String = Sha256::digest(source.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let (code, out, log) = detect(&source, b"report/src/x\0z/one\0");
    assert_eq!(code, 0);
    assert_eq!(
        out,
        format!(
            "prior=kept\nhits={{\"z\":true,\"current\":true,\"a\":false}}\nreport=true\ndelta=true\nsource-delta=true\nfull-report=false\ncontract_revision={revision}\n"
        )
    );
    let trace: Value =
        serde_json::from_str(log.trim().strip_prefix("CI_SELECTION ").unwrap()).unwrap();
    assert_eq!(trace["contract_revision"], revision);
    assert_eq!(trace["purpose"], "pull-request");
    assert_eq!(trace["candidate"].as_str().unwrap().len(), 40);
    assert!(trace["base"].is_null());
    for (path, expected) in [
        (
            b"src/x\0".as_slice(),
            "report=false\ndelta=false\nsource-delta=true",
        ),
        (
            b"report/x\0",
            "report=true\ndelta=false\nsource-delta=false",
        ),
    ] {
        let (code, out, _) = detect(&source, path);
        assert_eq!(code, 0);
        assert!(out.contains(expected));
    }
}

#[test]
fn rejects_invalid_registry_or_manifest_before_appending() {
    let s = registry().to_string();
    let invalid = vec![
        s.replacen("\"CI_UNITS\":", "\"CI_UNITS\":[],\"CI_UNITS\":", 1),
        s.replacen("\"units\":{", "\"units\":{\"z\":{},", 1),
        s.replacen("\"dotnet\":", "\"dotnet\":false,\"dotnet\":", 1),
        s.replace("\"dotnet\":true", "\"dotnet\":1"),
        s.replace("\"project\":\"\"", "\"project\":\"and-command\""),
        s.replace("\"command\":\"build\"", "\"command\":\"\\u001f\""),
        s.replace("\"[a]\"", "\"[missing]\""),
        s.replace("\"delta_paths\":", "\"bad\":false,\"delta_paths\":"),
        s.replace("\"report/*\"", "\"bad(syntax)\""),
        s.replace(
            "\"judge_build_args\":[\"build\"]",
            "\"judge_build_args\":[]",
        ),
        s.replace("\"lean\":\"build\"", "\"lean\":\"other\""),
        s.replace("\"lean\":\"build\"", "\"lean\":{\"build\":null}"),
        "[]".to_string(),
    ];
    for input in &invalid {
        let (code, out, _) = detect(input, b"");
        assert_eq!(code, 2, "{input}");
        assert_eq!(out, "prior=kept\n");
    }
    assert_eq!(detect(&s, b"unterminated").0, 2);
}

#[test]
fn describe_appends_one_ascii_json_line_in_declared_order() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Meta");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("ci-units.json");
    let mut data = registry();
    data["units"]["a"]["cache-dependency-path"] = json!("😀\n编译\u{7f}");
    fs::write(&path, data.to_string()).unwrap();
    let out = tmp.path().join("outputs");
    fs::write(&out, "previous=ok\n").unwrap();
    let invoke = |name: &str| {
        Command::new(env!("CARGO_BIN_EXE_trureturing-ci-detect"))
            .args(["--describe", name])
            .current_dir(tmp.path())
            .env("GITHUB_OUTPUT", &out)
            .output()
            .unwrap()
    };
    let result = invoke("a");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.stdout.is_empty());
    let record = concat!(
        "previous=ok\ndefinition=",
        r#"{"command":"","project":"one","dotnet":true,"lean":"none","cache-dependency-path":"\ud83d\ude00\n\u7f16\u8bd1\u007f"}"#,
        "\n"
    );
    assert_eq!(fs::read_to_string(&out).unwrap(), record);
    for name in ["absent", "current"] {
        assert_eq!(invoke(name).status.code(), Some(2));
    }
    data["units"]["z"]["project"] = json!("also a command");
    fs::write(&path, data.to_string()).unwrap();
    assert_eq!(invoke("a").status.code(), Some(2));
    assert_eq!(fs::read_to_string(out).unwrap(), record);
}

#[test]
fn judge_recipe_preserves_cache_input_and_rejects_invalid_registries() {
    let temp = tempfile::tempdir().unwrap();
    let meta = temp.path().join("Meta");
    fs::create_dir(&meta).unwrap();
    let path = meta.join("ci-units.json");
    let mut input = registry();
    let invoke = || {
        Command::new(env!("CARGO_BIN_EXE_trureturing-ci-detect"))
            .args(["--current", "judge-recipe"])
            .current_dir(temp.path())
            .env_remove("GITHUB_OUTPUT")
            .output()
            .unwrap()
    };
    input["current"]["judge_build_args"] = json!([
        "safe_AZaz09@%+=:,./-",
        "two words",
        "a'b",
        "目录\n😀",
        "$cache"
    ]);
    fs::write(&path, input.to_string()).unwrap();
    let out = invoke();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "safe_AZaz09@%+=:,./- 'two words' 'a'\"'\"'b' '目录\n😀' '$cache'\n"
    );
    input["units"]["a"]["project"] = json!("");
    fs::write(&path, input.to_string()).unwrap();
    let rejected = invoke();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(rejected.stdout.is_empty());
}

#[test]
fn source_prerequisite_publishes_the_stage_specific_continuation() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/ci-units.json"), registry().to_string()).unwrap();
    let dotnet = root.join("dotnet");
    fs::write(&dotnet, "#!/bin/sh\ncase \"$1\" in restore|build) exit \"$JUDGE_EXIT\";; *) exit \"$SOURCE_EXIT\";; esac\n").unwrap();
    fs::set_permissions(dotnet, fs::Permissions::from_mode(0o755)).unwrap();
    let mut paths = vec![root.to_owned()];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let path = std::env::join_paths(paths).unwrap();
    for (manifest, hit, judge, source, expected, output) in [
        (
            "",
            "false",
            "1",
            "1",
            0,
            "source_status=not-applicable\ncontinuation=true\n",
        ),
        (
            "src/x\0",
            "true",
            "1",
            "0",
            0,
            "source_status=accepted\ncontinuation=true\n",
        ),
        (
            "src/x\0",
            "false",
            "1",
            "0",
            1,
            "source_status=judge-failed\ncontinuation=true\n",
        ),
        (
            "src/x\0",
            "false",
            "0",
            "1",
            1,
            "source_status=rejected\ncontinuation=false\n",
        ),
        (
            "src/x\0",
            "true",
            "1",
            "2",
            2,
            "source_status=infrastructure\ncontinuation=true\n",
        ),
        (
            "src/x\0",
            "false",
            "143",
            "0",
            143,
            "source_status=cancelled\ncontinuation=false\n",
        ),
        (
            "src/x\0",
            "true",
            "0",
            "124",
            124,
            "source_status=timeout\ncontinuation=false\n",
        ),
    ] {
        fs::write(root.join("manifest"), manifest).unwrap();
        fs::write(root.join("output"), "prior=yes\n").unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["current", "prerequisite"])
            .current_dir(root)
            .env("PATH", &path)
            .env("CI_CHANGED_PATHS_FILE", "manifest")
            .env("CI_BASE", "protected-base")
            .env("GITHUB_OUTPUT", "output")
            .env("JUDGE_HIT", hit)
            .env("JUDGE_EXIT", judge)
            .env("SOURCE_EXIT", source)
            .env("STRATALINT_CI_COMPUTE_BUDGET", "shared-budget")
            .env("STRATALINT_CI_COMPUTE_ACTIVE", "1")
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(expected),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            fs::read_to_string(root.join("output")).unwrap(),
            format!("prior=yes\n{output}")
        );
    }
}

#[test]
fn prepare_filemap_restores_only_declared_project_sets() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Meta")).unwrap();
    for project in ["alpha", "beta", "unselected"] {
        fs::create_dir(root.join(project)).unwrap();
        fs::write(root.join(project).join("project.csproj"), "").unwrap();
        fs::write(root.join(project).join("lock"), "").unwrap();
    }
    let dotnet = root.join("dotnet");
    fs::write(&dotnet, "#!/bin/sh\n[ \"$1\" = restore ] && [ \"$3\" = --locked-mode ] || exit 9\nprintf '%s\\n' \"$2\" >> restored\nexit \"$RESTORE_EXIT\"\n").unwrap();
    fs::set_permissions(dotnet, fs::Permissions::from_mode(0o755)).unwrap();
    let mut dirs = vec![root.to_owned()];
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let path = std::env::join_paths(dirs).unwrap();
    let mut data = registry();
    data["units"]["z"]["dotnet"] = json!(true);
    data["units"]["z"]["cache-dependency-path"] = json!("beta/lock\nalpha/lock\nalpha/lock");
    fs::write(root.join("Meta/ci-units.json"), data.to_string()).unwrap();
    for (code, expected) in [
        (0, "alpha/project.csproj\nbeta/project.csproj\n"),
        (7, "alpha/project.csproj\n"),
    ] {
        fs::write(root.join("restored"), "").unwrap();
        let run = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["unit", "z", "--prepare"])
            .current_dir(root)
            .env("PATH", &path)
            .env("RESTORE_EXIT", code.to_string())
            .env_remove("STRATALINT_CI_COMPUTE_BUDGET")
            .env("GITHUB_OUTPUT", "receipt")
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(fs::read_to_string(root.join("restored")).unwrap(), expected);
        assert!(!root.join("receipt").exists());
    }
}

#[test]
fn check_delta_validates_the_local_report_scope() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/ci-units.json"), registry().to_string()).unwrap();
    for (manifest, expected) in [("src/x\0", 0), ("", 0), ("report/x\0", 2), ("malformed", 2)] {
        fs::write(root.join("manifest"), manifest).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["current", "check-delta"])
            .current_dir(root)
            .env("CI_CHANGED_PATHS_FILE", "manifest")
            .env_remove("CI_BASE")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected));
        if expected == 0 {
            let text = String::from_utf8(output.stdout).unwrap();
            let row: Value =
                serde_json::from_str(text.trim().strip_prefix("CI_CHECK ").unwrap()).unwrap();
            assert_eq!(
                row,
                json!({"check":"check-delta","status":"not-applicable","raw_exit":null,"exit":null})
            );
        } else {
            assert!(output.stdout.is_empty());
        }
    }
}

#[test]
fn lean_plan_commits_valid_scope_and_only_signals_successful_planning() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/ci-units.json"), registry().to_string()).unwrap();
    fs::write(root.join("manifest"), "src/x\0").unwrap();
    let scribe = root.join("trureturing-scribe");
    fs::write(&scribe, r#"#!/bin/sh
set -eu
test "$#" = 6 && test "$1/$2/$3/$4/$5/$6" = "lean-inputs/--affected/--paths-from/manifest/--base/base with space" || exit 99
cat reply
exit "$SCRIBE_EXIT"
"#).unwrap();
    fs::set_permissions(scribe, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(root.to_owned())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let invoke = |reply: &str, scribe_exit: u8, budget: &str| {
        fs::write(root.join("reply"), reply).unwrap();
        fs::write(root.join("budget"), budget).unwrap();
        fs::write(root.join("actions"), "prior=1\n").unwrap();
        fs::write(root.join("plan"), b"previous").unwrap();
        Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["current", "lean-plan", "--scope-file", "plan"])
            .current_dir(root)
            .env("PATH", &path)
            .env("CI_BASE", "base with space")
            .env("CI_CHANGED_PATHS_FILE", "manifest")
            .env("GITHUB_OUTPUT", "actions")
            .env("STRATALINT_CI_COMPUTE_BUDGET", "budget")
            .env_remove("STRATALINT_CI_COMPUTE_ACTIVE")
            .env("SCRIBE_EXIT", scribe_exit.to_string())
            .output()
            .unwrap()
    };
    for (targets, programs, builds) in [
        (json!([]), json!([]), false),
        (json!(["A"]), json!([]), true),
        (json!([]), json!(["P"]), true),
        (json!(["A"]), json!(["P"]), true),
    ] {
        let mut scope = json!({"targets":targets, "programs":programs, "paths":["bp"], "definitions":{"bp":["A"]}, "extra":1});
        let run = invoke(&scope.to_string(), 0, "60");
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        scope["cache_suites"] = json!([]);
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(root.join("plan")).unwrap()).unwrap(),
            scope
        );
        assert_eq!(
            fs::read_to_string(root.join("actions")).unwrap(),
            format!("prior=1\nbuilds_lean={builds}\nneeds_lean={builds}\n")
        );
    }
    for (reply, code, budget, expected) in [
        ("{", 0, "60", 2),
        ("{}", 0, "60", 2),
        ("", 17, "60", 17),
        ("", 1, "0", 124),
    ] {
        assert_eq!(invoke(reply, code, budget).status.code(), Some(expected));
        assert_eq!(fs::read(root.join("actions")).unwrap(), b"prior=1\n");
        assert_eq!(fs::read(root.join("plan")).unwrap(), b"previous");
    }
}

#[test]
fn scoped_check_selects_the_base_and_normalizes_the_protected_exit() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/ci-units.json"), registry().to_string()).unwrap();
    use std::os::unix::fs::PermissionsExt;
    let judge = root.join("bound check");
    fs::write(
        &judge,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> received\nexit \"$SCOPED_EXIT\"\n",
    )
    .unwrap();
    fs::set_permissions(&judge, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        root.join("selected plan"),
        r#"{"targets":[],"programs":[]}"#,
    )
    .unwrap();
    let mut path_entries = vec![root.to_path_buf()];
    path_entries.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let command_path = std::env::join_paths(path_entries).unwrap();
    for (path, base, raw, result, base_flag) in [
        ("report/src/x", "review base", 3, 0, "--protected-base"),
        ("report/x", "ordinary base", 3, 3, "--base"),
        ("report/src/x", "review base", 143, 143, "--protected-base"),
        ("report/x", "", 0, 0, ""),
        ("report/src/x", "", 0, 2, ""),
    ] {
        fs::write(root.join("paths"), format!("{path}\0")).unwrap();
        fs::write(root.join("budget"), "90").unwrap();
        let received = root.join("received");
        let _ = fs::remove_file(&received);
        let run = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["current", "pr-lean", "--scope-file", "selected plan"])
            .current_dir(root)
            .env("CI_CHANGED_PATHS_FILE", "paths")
            .env("CI_BASE", base)
            .env("STRATALINT_CI_COMPUTE_BUDGET", "budget")
            .env_remove("STRATALINT_CI_COMPUTE_ACTIVE")
            .env("TRURETURING_ADMISSION", &judge)
            .env("TRURETURING_DELTA_ADMISSION", &judge)
            .env("SCOPED_EXIT", raw.to_string())
            .env("PATH", &command_path)
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(result),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        if result == 2 {
            assert!(!received.exists());
            continue;
        }
        let called = fs::read_to_string(received).unwrap();
        assert!(called.contains("check-current\n--changed-paths-from\npaths\n"));
        assert_eq!(
            called.contains("check-delta\n--protected-base\n"),
            base_flag == "--protected-base"
        );
        if base_flag == "--protected-base" {
            assert!(called.contains(&format!("--protected-base\n{base}\n")));
        }
        let stdout = String::from_utf8(run.stdout).unwrap();
        let check: Value = serde_json::from_str(
            stdout
                .lines()
                .find_map(|line| line.strip_prefix("CI_CHECK "))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(check["exit"], result);
        assert_eq!(check["raw_exit"], raw);
        assert_eq!(
            check["status"] == "protected-only",
            raw == 3 && base_flag == "--protected-base"
        );
    }
}

#[test]
fn local_unit_owns_its_allowance_and_keeps_actions_output() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("Meta")).unwrap();
    let mut contract = registry();
    contract["units"]["z"]["lean"] = json!("none");
    contract["units"]["z"]["command"] = json!(
        "test -f \"$STRATALINT_CI_COMPUTE_BUDGET\" && test \"$CI_DOTNET_PREPARED\" = 0 && printf ran > marker"
    );
    fs::write(root.join("Meta/ci-units.json"), contract.to_string()).unwrap();
    let output = root.join("actions-output");
    fs::write(&output, "prior=kept\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
        .args(["local-unit", "z"])
        .current_dir(root)
        .env("GITHUB_OUTPUT", &output)
        .env("STRATALINT_CI_COMPUTE_BUDGET", root.join("absent"))
        .env_remove("STRATALINT_CI_COMPUTE_ACTIVE")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read_to_string(root.join("marker")).unwrap(), "ran");
    assert_eq!(fs::read_to_string(output).unwrap(), "prior=kept\n");
    assert!(!root.join("absent").exists());
}

#[test]
fn failed_local_toolchain_blocks_dependency_preparation_and_unit() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("Meta")).unwrap();
    let mut contract = registry();
    contract["units"]["a"]["lean"] = json!("build");
    fs::write(root.join("Meta/ci-units.json"), contract.to_string()).unwrap();
    fs::write(root.join("lean-toolchain"), "local-pin\n").unwrap();
    fs::create_dir_all(root.join(".elan/bin")).unwrap();
    let elan = root.join(".elan/bin/elan");
    fs::write(
        &elan,
        "#!/bin/sh\ntest \"$*\" = 'run local-pin lake --version' || exit 78\nexit 77\n",
    )
    .unwrap();
    fs::set_permissions(&elan, fs::Permissions::from_mode(0o755)).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
        .args(["local-unit", "a"])
        .current_dir(root)
        .env("HOME", root)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(77));
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout.contains("\"status\":\"blocked\""));
    assert!(!stdout.contains("restore:"));
}

#[test]
fn local_plan_binds_the_dirty_candidate_and_observed_registry_before_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=CI",
                "-c",
                "user.email=ci@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    };
    git(&["init", "-q"]);
    fs::create_dir(root.join("Meta")).unwrap();
    let path = root.join("Meta/ci-units.json");
    let registry = registry().to_string();
    fs::write(&path, &registry).unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    let plan = |base: &str, purpose: &str| {
        Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .args(["local-plan", base, purpose])
            .env("TMPDIR", root)
            .current_dir(root)
            .output()
            .unwrap()
    };
    let base = git(&["rev-parse", "HEAD"]);
    let empty = plan("HEAD", "push");
    assert!(
        empty.status.success(),
        "{}",
        String::from_utf8_lossy(&empty.stderr)
    );
    let record = |output: &[u8]| -> Value {
        serde_json::from_str(
            std::str::from_utf8(output)
                .unwrap()
                .strip_prefix("CI_LOCAL ")
                .unwrap(),
        )
        .unwrap()
    };
    let empty = record(&empty.stdout);
    assert_eq!(empty["base"], base);
    assert_eq!(empty["candidate"], git(&["rev-parse", "HEAD^{tree}"]));
    assert_eq!(empty["purpose"], "push");
    assert_eq!(empty["hits"], json!({"z":false,"current":false,"a":false}));
    fs::create_dir_all(root.join("report/src")).unwrap();
    fs::write(root.join("report/src/new"), "new").unwrap();
    fs::write(&path, format!("{registry}\n")).unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();
    let dirty = plan("HEAD", "pull-request");
    assert!(
        dirty.status.success(),
        "{}",
        String::from_utf8_lossy(&dirty.stderr)
    );
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    let dirty = record(&dirty.stdout);
    assert_ne!(dirty["contract_revision"], empty["contract_revision"]);
    assert_eq!(
        dirty["contract_revision"],
        Sha256::digest(fs::read(&path).unwrap())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    assert_eq!(dirty["hits"], json!({"z":false,"current":true,"a":false}));
    assert_eq!(dirty["purpose"], "pull-request");
    for flag in ["report", "delta", "source-delta"] {
        assert_eq!(dirty[flag], true);
    }
    assert_eq!(dirty["full-report"], false);
    git(&["add", "-A"]);
    assert_eq!(dirty["candidate"], git(&["write-tree"]));
    for (base, purpose) in [("missing", "push"), ("HEAD", "other")] {
        let output = plan(base, purpose);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
    fs::write(path, "{}").unwrap();
    assert_eq!(plan("HEAD", "push").status.code(), Some(2));
}

#[test]
fn bound_current_admission_preserves_the_delta_command_and_first_failure() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(root.join("plan"), r#"{"targets":[],"programs":[]}"#).unwrap();
    let judge = root.join("bound delta");
    let current = root.join("bound admission");
    fs::write(
        &judge,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > delta.args\nexit 3\n",
    )
    .unwrap();
    fs::write(
        &current,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > current.args\nexit 17\n",
    )
    .unwrap();
    for command in [&judge, &current] {
        fs::set_permissions(command, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let invoke = |binding: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .current_dir(root)
            .args([
                "read-lean-plan",
                "changed list",
                "--read-plan",
                "plan",
                "--protected-base",
                "base commit",
            ])
            .env("TRURETURING_ADMISSION", binding)
            .env("TRURETURING_DELTA_ADMISSION", &judge)
            .env("PATH", root)
            .output()
            .unwrap()
    };
    for (path, needs_base) in [
        ("Meta/tools-release.json", true),
        (
            "Golden/Frozen/state/D5/S3/Quantum/FiniteDimensional.lean.json",
            true,
        ),
        ("D5/S3/Quantum/NewResult.lean", false),
    ] {
        fs::write(root.join("changed list"), format!("{path}\0")).unwrap();
        assert_eq!(invoke(&current).status.code(), Some(17));
        let observed = fs::read_to_string(root.join("current.args")).unwrap();
        assert!(observed.starts_with(
            "check-current\n--changed-paths-from\nchanged list\n--scoped-reports-from\n"
        ));
        assert_eq!(
            observed.ends_with("\n--scope-base\nbase commit\n"),
            needs_base,
            "unexpected Current scope-base forwarding for {path}"
        );
        let delta = fs::read_to_string(root.join("delta.args")).unwrap();
        assert!(delta.starts_with("check-delta\n--protected-base\nbase commit\n"));
    }
    fs::remove_file(root.join("delta.args")).unwrap();
    assert_eq!(
        invoke(&root.join("absent admission")).status.code(),
        Some(2)
    );
    assert!(!root.join("delta.args").exists());
}

#[test]
fn planned_programs_use_the_bound_workspace_or_the_cached_lake_commands() {
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir_all(root.join("src/Local")).unwrap();
    for name in ["Zed'", "Alpha"] {
        fs::write(root.join(format!("src/Local/{name}.lean")), "").unwrap();
    }
    fs::write(root.join("changed"), "").unwrap();
    let all = ["Local.Zed'", "Outside.Only", "Local.Alpha"];
    let driver = root.join("lakefile.toml");
    #[cfg(not(target_os = "linux"))]
    let workspace_name = OsStr::new("installed workspace");
    #[cfg(target_os = "linux")]
    let workspace_name = {
        use std::os::unix::ffi::OsStrExt;
        OsStr::from_bytes(b"installed workspace\xff")
    };
    let workspace = root.join(workspace_name);
    let cache = root.join("tools/scripts/worktree/lean-cache-run.sh");
    fs::create_dir_all(cache.parent().unwrap()).unwrap();
    let recorder = r#"#!/bin/sh
{
    printf '%s|' "$FULL_BUILD" "$STRATALINT_LEAN_PRODUCER_DLL" "$@"
    printf '\n'
} >> calls
case "$3" in build-programs) exit "$BUILD_EXIT" ;; test-programs) exit "$TEST_EXIT" ;; esac
"#;
    fs::write(&workspace, recorder).unwrap();
    fs::set_permissions(&workspace, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(cache, recorder).unwrap();
    let admission = root.join("admission");
    fs::write(&admission, "#!/bin/sh\nprintf '%s\\n' \"$1\" >> calls\n").unwrap();
    fs::set_permissions(&admission, fs::Permissions::from_mode(0o755)).unwrap();
    let invoke = |binding: Option<&OsStr>, programs: &[&str], build: u8, test: u8| {
        fs::write(
            root.join("plan"),
            json!({"targets": [], "programs": programs}).to_string(),
        )
        .unwrap();
        fs::write(root.join("calls"), "").unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"));
        command
            .current_dir(root)
            .args([
                "read-lean-plan",
                "changed",
                "--read-plan",
                "plan",
                "--protected-base",
                "base",
            ])
            .env_remove("TRURETURING_PROGRAM_WORKSPACE")
            .env("TRURETURING_ADMISSION", &admission)
            .env("TRURETURING_DELTA_ADMISSION", &admission)
            .env("FULL_BUILD", "1")
            .env("STRATALINT_LEAN_PRODUCER_DLL", "producer path")
            .env("BUILD_EXIT", build.to_string())
            .env("TEST_EXIT", test.to_string());
        if let Some(binding) = binding {
            command.env("TRURETURING_PROGRAM_WORKSPACE", binding);
        }
        let output = command.output().unwrap();
        (
            output.status.code().unwrap(),
            fs::read_to_string(root.join("calls")).unwrap(),
        )
    };
    let bound = Some(workspace.as_os_str());
    let build =
        "0|producer path|--host-root|.|build-programs|Local.Zed'|Outside.Only|Local.Alpha|\n";
    let test = "0|producer path|--host-root|.|test-programs|Local.Zed'|Local.Alpha|\n";
    let checks = "check-current\ncheck-delta\n";
    fs::write(&driver, "testDriver = 'runTests'").unwrap();
    assert_eq!(
        invoke(bound, &all, 0, 0),
        (0, format!("{build}{test}{checks}"))
    );
    assert_eq!(invoke(bound, &all, 73, 0), (73, build.into()));
    assert_eq!(invoke(bound, &all, 0, 77), (77, format!("{build}{test}")));
    for binding in [None, Some(OsStr::new(""))] {
        let legacy_build = "0|producer path|lake|-d|tools/lean-inspector-reg|build|+Local.Zed'|+Outside.Only|+Local.Alpha|\n";
        let legacy_test = "0|producer path|lake|test|--|Local.Zed'|Local.Alpha|\n";
        assert_eq!(
            invoke(binding, &all, 0, 0),
            (0, format!("{legacy_build}{legacy_test}{checks}"))
        );
    }
    fs::write(&driver, "testDriver = false").unwrap();
    assert_eq!(invoke(bound, &all, 0, 0), (0, format!("{build}{checks}")));
    fs::remove_file(driver).unwrap();
    assert_eq!(
        invoke(bound, &["Outside.Only"], 0, 0),
        (
            0,
            format!("0|producer path|--host-root|.|build-programs|Outside.Only|\n{checks}")
        )
    );
    assert_eq!(invoke(bound, &[], 0, 0), (0, checks.into()));
}

#[test]
fn configured_report_batches_receive_the_complete_plan_and_drive_scribe() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let installer = root.join("Meta/scoped-report-batches/mise.toml");
    fs::create_dir_all(installer.parent().unwrap()).unwrap();
    let write_command = |name: &str, body: &str| {
        let path = root.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    write_command(
        "mise",
        r#"
        printf '%s\n' "$MISE_ACTIVATE_AGGRESSIVE" "$@" > invoked
        cat > received
        cat batches
        echo 'batch diagnostics' >&2
        exit "$BATCH_STATUS"
    "#,
    );
    write_command("make", "printf '%s\\n' \"$1 $2\" >> calls");
    write_command(
        "content",
        r#"
        printf '%s\n' "$1" >> calls
        cat "$6" >> roots
        cat "$8" >> documents
    "#,
    );
    write_command("admit", "printf '%s\\n' \"$1\" >> calls");
    let plan = br#"{ "targets": ["X","Y"], "programs": [], "paths": ["x","y"], "definitions": {"x":["X"],"y":["Y"]}, "extra":true }"#;
    fs::write(root.join("changed"), b"file\0").unwrap();
    fs::write(root.join("batches"), r#"[[["Y"],["y"]],[["X"],["x"]]]"#).unwrap();
    let invoke = |plan: &[u8], status: &str| {
        fs::write(root.join("plan"), plan).unwrap();
        for name in ["invoked", "received", "calls", "roots", "documents"] {
            fs::write(root.join(name), []).unwrap();
        }
        Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"))
            .current_dir(root)
            .args(["read-lean-plan", "changed", "--read-plan", "plan"])
            .env(
                "PATH",
                std::env::join_paths([
                    root,
                    std::path::Path::new("/usr/bin"),
                    std::path::Path::new("/bin"),
                ])
                .unwrap(),
            )
            .env_remove("GITHUB_EVENT_NAME")
            .env("TRURETURING_ADMISSION", root.join("admit"))
            .env("TRURETURING_SCRIBE_CONTENT", root.join("content"))
            .env("BATCH_STATUS", status)
            .output()
            .unwrap()
    };
    let file = |name| fs::read(root.join(name)).unwrap();
    fs::write(&installer, []).unwrap();
    let selected = invoke(plan, "0");
    assert!(
        selected.status.success(),
        "{}",
        String::from_utf8_lossy(&selected.stderr)
    );
    assert_eq!(file("received"), plan);
    assert_eq!(file("invoked"), b"1\n-C\nMeta/scoped-report-batches\nexec\nhttp:trureturing-scoped-report\n--\ntrureturing-scoped-report\n--report-batches\n");
    assert_eq!(file("roots"), b"Y.lean\0X.lean\0");
    assert_eq!(file("documents"), b"y\0x\0");
    assert_eq!(file("calls"), b"lean-report-prepare LEAN_TARGETS=Y\nlean-report-scoped LEAN_TARGETS=Y\ncontent-check\nlean-report-prepare LEAN_TARGETS=X\nlean-report-scoped LEAN_TARGETS=X\ncontent-check\ncheck-current\n");
    let rejected = invoke(plan, "73");
    assert_eq!(rejected.status.code(), Some(73));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("batch diagnostics"));
    assert!(file("calls").is_empty());
    fs::write(root.join("batches"), b"[[]]").unwrap();
    assert_eq!(invoke(plan, "0").status.code(), Some(2));
    assert!(file("calls").is_empty());
    assert!(
        invoke(br#"{"targets":[],"programs":[]}"#, "73")
            .status
            .success()
    );
    assert!(file("invoked").is_empty());
    fs::remove_file(installer).unwrap();
    assert!(invoke(plan, "73").status.success());
    assert!(file("invoked").is_empty());
    assert_eq!(file("roots"), b"X.lean\0Y.lean\0");
    assert_eq!(file("documents"), b"x\0y\0");
}

#[test]
fn plan_requires_each_admission_binding_only_when_invoked() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(root.join("paths"), "").unwrap();
    fs::write(root.join("plan"), r#"{"targets":[],"programs":[]}"#).unwrap();
    let runner = root.join("bound check");
    let dotnet = root.join("dotnet");
    fs::write(
        &runner,
        "#!/bin/sh\necho \"$1\" >> calls\nexit \"$MOCK_CODE\"\n",
    )
    .unwrap();
    fs::write(&dotnet, "#!/bin/sh\necho checkout >> calls\n").unwrap();
    for program in [&runner, &dotnet] {
        fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let invoke = |current: Option<&std::path::Path>,
                  delta: Option<&std::path::Path>,
                  protected,
                  code: i32| {
        fs::write(root.join("calls"), "").unwrap();
        let mut check = Command::new(env!("CARGO_BIN_EXE_trureturing-ci-check"));
        check
            .current_dir(root)
            .args(["read-lean-plan", "paths", "--read-plan", "plan"])
            .env("PATH", root)
            .env("MOCK_CODE", code.to_string());
        if protected {
            check.args(["--protected-base", "abc"]);
        }
        for (name, binding) in [
            ("TRURETURING_ADMISSION", current),
            ("TRURETURING_DELTA_ADMISSION", delta),
        ] {
            check.env_remove(name);
            if let Some(path) = binding {
                check.env(name, path);
            }
        }
        let out = check.output().unwrap();
        (
            out.status.code(),
            fs::read_to_string(root.join("calls")).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };
    let installed = Some(runner.as_path());
    for missing in [None, Some(std::path::Path::new(""))] {
        let (code, calls, error) = invoke(missing, installed, true, 0);
        assert_eq!((code, calls.as_str()), (Some(2), ""));
        assert!(error.contains("TRURETURING_ADMISSION"));
        for (current, expected) in [(0, 2), (17, 17), (143, 143), (124, 124), (1, 1), (3, 2)] {
            let (code, calls, error) = invoke(installed, missing, true, current);
            assert_eq!((code, calls.as_str()), (Some(expected), "check-current\n"));
            assert!(error.contains("TRURETURING_DELTA_ADMISSION"));
        }
        assert_eq!(
            invoke(installed, missing, false, 0),
            (Some(0), "check-current\n".into(), String::new())
        );
        assert_eq!(
            invoke(installed, installed, true, 0),
            (
                Some(0),
                "check-current\ncheck-delta\n".into(),
                String::new()
            )
        );
    }
}
