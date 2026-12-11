use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

const REPO: &str = "https://github.com/the-omega-institute/trureturing";
const START: &str = "2026-01-01T00:00:00Z";
const END: &str = "2026-01-02T00:00:00Z";
const AFTER: &str = "2026-01-03T00:00:00Z";
fn carrier(url: String, body: String, at: &str) -> Value {
    json!({"html_url":url,"body":body,"created_at":at,"updated_at":at})
}
fn fixture() -> Value {
    let issue = format!("{REPO}/issues/7");
    let evidence = format!("{REPO}/pull/9");
    let event = json!({"statement":"P(n)","quantifiers":"all n"});
    let prereg = json!({"event":event,"deadline":END,"surprise_threshold":0.25,
        "scoring_rule":{"name":"binary-brier","version":1},"predictions":[
            {"seat":"a","model_family":"first","event":event,"probability":0.75},
            {"seat":"b","model_family":"second","event":event,"probability":0.25}]});
    let terminal = json!({"event":event,"execution_started_at":START,"settled_at":END,
        "status":"proved","evidence":{"url":evidence,"excerpt":"evidence"},
        "shape_evidence":{"url":evidence,"excerpt":"proof_shape: content"}});
    let fence = |name: &str, v: Value| format!("\x60\x60\x60research-{name}-v1\n{v}\n\x60\x60\x60");
    json!({"issues":[{"issue":carrier(issue.clone(),String::new(),START),"comments":[
        carrier(format!("{issue}#issuecomment-1"),fence("prereg",prereg),START),
        carrier(format!("{issue}#issuecomment-2"),fence("terminal",terminal),END)]}],
        "evidence":[carrier(evidence,"evidence\nproof_shape: content".into(),END)]})
}
// Exercise the same verified classifier that the product uses. The CLI never
// constructs the forbidden combinations from a well-formed reading.
#[allow(dead_code)]
#[path = "../src/policy.rs"]
mod policy;

#[test]
fn test_illegal_xz_and_yz_are_rejected() {
    for (content_shape, surprise) in [(true, false), (false, true), (true, true)] {
        assert_eq!(policy::mode(Some(content_shape), surprise, true), None);
    }
}

fn readout_command() -> std::path::PathBuf {
    let test = std::env::current_exe().unwrap();
    if test.file_name() == Some(std::ffi::OsStr::new("trureturing-research-readouts-test")) {
        test.with_file_name("trureturing-research-readouts")
    } else {
        env!("CARGO_BIN_EXE_trureturing-research-readouts").into()
    }
}

fn cli(input: &str) -> std::process::Output {
    let mut child = Command::new(readout_command())
        .args(["--as-of", AFTER])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}
#[test]
fn computes_exact_fractions_and_does_not_score_an_unsettled_answer() {
    let batch = fixture();
    let output = cli(&batch.to_string());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    let unit = &data["units"][0];
    assert_eq!(unit["scores"][0]["brier"], "1/16");
    assert_eq!(unit["scores"][1]["brier"], "9/16");
    assert_eq!(unit["surprise"], "5/16");
    assert_eq!(unit["mode"], "p25");
    assert_eq!(data["batch"]["score_coverage"], "1");
    let mut batch = batch;
    batch["issues"][0]["comments"].as_array_mut().unwrap().pop();
    let output = cli(&batch.to_string());
    assert!(output.status.success());
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["units"][0]["mode"], "p3");
    assert_eq!(data["units"][0]["scores"], json!([]));
    assert_eq!(data["batch"]["score_coverage"], "0");
}
#[test]
fn test_cli_strict_json_and_no_partial_stdout_on_failure() {
    let good = cli(&fixture().to_string());
    assert!(good.status.success());
    let data: Value = serde_json::from_slice(&good.stdout).unwrap();
    assert_eq!(data["units"][0]["mode"], "p25");
    let mut invalid = fixture();
    invalid["issues"][0]["comments"][0]["updated_at"] = json!(END);
    let mut missing = fixture();
    missing["evidence"] = json!([]);
    let mut duplicate = fixture();
    let comment = duplicate["issues"][0]["comments"][0].clone();
    duplicate["issues"][0]["comments"]
        .as_array_mut()
        .unwrap()
        .push(comment);
    for (s, code) in [
        (r#"{"issues":[],"issues":[]}"#.to_owned(), "DUPLICATE_KEY"),
        (r#"{"issues":NaN}"#.to_owned(), "JSON_NUMBER"),
        (invalid.to_string(), "EDITED_PREREGISTRATION"),
        (missing.to_string(), "DANGLING_EVIDENCE"),
        (duplicate.to_string(), "DUPLICATE_BLOCK"),
    ] {
        let output = cli(&s);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with(&format!("READOUT {code}:")),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn live_fixture() -> (tempfile::TempDir, Value) {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let batch = fixture();
    for (name, value) in [
        ("issue", &batch["issues"][0]["issue"]),
        (
            "pages",
            &json!([
                [batch["issues"][0]["comments"][0]],
                [batch["issues"][0]["comments"][1]]
            ]),
        ),
        ("evidence", &batch["evidence"][0]),
    ] {
        fs::write(root.join(name), value.to_string()).unwrap();
    }
    let gh = root.join("gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
set -eu
test "$1" = api
case "$2" in
  repos/the-omega-institute/trureturing/issues/7) cat "$READOUT_FIXTURE/issue" ;;
  repos/the-omega-institute/trureturing/issues/7/comments)
      test "$3" = --paginate && test "$4" = --slurp && cat "$READOUT_FIXTURE/pages" ;;
  repos/the-omega-institute/trureturing/issues/9) cat "$READOUT_FIXTURE/evidence" ;;
  *) exit 3 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    (temp, batch)
}

fn run_live(root: &std::path::Path, use_make_input: bool) -> std::process::Output {
    let mut paths = vec![root.to_owned()];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut cmd = Command::new(readout_command());
    cmd.args(["--as-of", AFTER])
        .env("READOUT_FIXTURE", root)
        .env("PATH", std::env::join_paths(&paths).unwrap())
        .env_remove("READOUT_ISSUES");
    if use_make_input {
        cmd.env("READOUT_ISSUES", "  7  ");
    } else {
        cmd.args(["--issue", "7"]);
    }
    cmd.output().unwrap()
}

#[test]
fn test_live_issue_loader_paginates_comments_and_resolves_citations() {
    let (temp, batch) = live_fixture();
    for use_make_input in [false, true] {
        let output = run_live(temp.path(), use_make_input);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, cli(&batch.to_string()).stdout);
    }
}

#[test]
fn test_live_loader_names_missing_carrier_fields() {
    let (temp, batch) = live_fixture();
    let mut missing_body = batch["issues"][0]["issue"].clone();
    missing_body.as_object_mut().unwrap().remove("body");
    std::fs::write(temp.path().join("issue"), missing_body.to_string()).unwrap();
    let output = run_live(temp.path(), false);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("READOUT FIELDS:"));
}

#[test]
fn consumer_reading_scenarios_run_through_the_command() {
    let status = Command::new("python3")
        .args(["-I", "-B", "-c", include_str!("consumer_contract.py")])
        .env("READOUT_TEST_COMMAND", readout_command())
        .status()
        .expect("run Python consumer fixtures");
    assert!(
        status.success(),
        "consumer contract fixtures returned {status}"
    );
}
