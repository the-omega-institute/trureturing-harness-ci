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
            assert_eq!(args.len(), 2);
            assert_eq!(args[0], "select-path-units");
            assert_eq!(fs::read(&args[1]).unwrap(), b"README.md\0");
            let patterns: Vec<String> = serde_json::from_reader(io::stdin()).unwrap();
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
        _ => exercise(),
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
