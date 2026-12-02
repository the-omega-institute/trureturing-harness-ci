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
