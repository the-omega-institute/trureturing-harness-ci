use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const LIVE_END: &str = "2026-01-02T00:00:00Z";
const LIVE_CUTOFF: &str = "2026-01-03T00:00:00Z";
const T0: &str = "2026-01-01T00:00:00Z";
const END: &str = "2026-01-01T02:00:00Z";
const DEADLINE: &str = "2026-01-01T03:00:00Z";
const AFTER: &str = "2026-01-01T04:00:00Z";

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/issue-7.json")).unwrap()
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

fn cli(input: &str, as_of: &str) -> Output {
    let mut child = Command::new(readout_command())
        .env_clear()
        .env("PATH", "/dev/null")
        .args(["--as-of", as_of])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the readout command");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[track_caller]
fn success(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["format"], "research-readouts-v1");
    data
}

#[track_caller]
fn rejected(output: &Output, code: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        output
            .stderr
            .starts_with(format!("READOUT {code}:").as_bytes()),
        "{output:?}"
    );
}

#[track_caller]
fn read(batch: &Value, at: &str) -> Value {
    let data = success(&cli(&batch.to_string(), at));
    assert_eq!(data["as_of"], at);
    data
}

#[track_caller]
fn reject(batch: &Value, code: &str) {
    rejected(&cli(&batch.to_string(), AFTER), code);
}

#[test]
fn computes_exact_fractions_and_does_not_score_an_unsettled_answer() {
    let mut batch = fixture();
    let data = read(&batch, LIVE_CUTOFF);
    let unit = &data["units"][0];
    assert_eq!(unit["scores"][0]["brier"], "1/16");
    assert_eq!(unit["scores"][1]["brier"], "9/16");
    assert_eq!(unit["surprise"], "5/16");
    assert_eq!(unit["mode"], "p25");
    assert_eq!(data["batch"]["score_coverage"], "1");
    batch["issues"][0]["comments"].as_array_mut().unwrap().pop();
    let data = read(&batch, LIVE_CUTOFF);
    assert_eq!(data["units"][0]["mode"], "p3");
    assert_eq!(data["units"][0]["scores"], json!([]));
    assert_eq!(data["batch"]["score_coverage"], "0");
}

#[test]
fn test_cli_strict_json_and_no_partial_stdout_on_failure() {
    let data = read(&fixture(), LIVE_CUTOFF);
    assert_eq!(data["units"][0]["mode"], "p25");
    let mut invalid = fixture();
    invalid["issues"][0]["comments"][0]["updated_at"] = json!(LIVE_END);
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
        rejected(&cli(&s, LIVE_CUTOFF), code);
    }
    assert_eq!(read(&fixture(), LIVE_CUTOFF), data);
}

fn live_fixture() -> (tempfile::TempDir, Value) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let batch = fixture();
    let item = &batch["issues"][0];
    let pages = json!([[item["comments"][0]], [item["comments"][1]]]);
    for (name, value) in [
        ("issue", &item["issue"]),
        ("pages", &pages),
        ("evidence", &batch["evidence"][0]),
    ] {
        fs::write(root.join(name), value.to_string()).unwrap();
    }
    let gh = root.join("gh");
    fs::write(&gh, readouts_gh_fixture::GH).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    (temp, batch)
}

fn run_live(root: &Path, use_make_input: bool) -> Output {
    let mut cmd = Command::new(readout_command());
    cmd.current_dir(root)
        .env_clear()
        .env("PATH", std::env::join_paths([root]).unwrap())
        .args(["--as-of", LIVE_CUTOFF]);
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
    let snapshot = cli(&batch.to_string(), LIVE_CUTOFF);
    assert_eq!(success(&snapshot)["units"][0]["mode"], "p25");
    for use_make_input in [false, true] {
        let output = run_live(temp.path(), use_make_input);
        success(&output);
        assert_eq!(output.stdout, snapshot.stdout);
    }
}

#[test]
fn test_live_loader_names_missing_carrier_fields() {
    let (temp, batch) = live_fixture();
    let issue = &batch["issues"][0]["issue"];
    let mut missing = issue.clone();
    missing.as_object_mut().unwrap().remove("body");
    let path = temp.path().join("issue");
    fs::write(&path, missing.to_string()).unwrap();
    let output = run_live(temp.path(), false);
    rejected(&output, "FIELDS");
    assert_eq!(output.stderr, b"READOUT FIELDS: carrier lacks body\n");
    fs::remove_file(&path).unwrap();
    let failed = run_live(temp.path(), false);
    rejected(&failed, "FETCH");
    assert!(failed.stderr.ends_with(b"exit status: 7\n"), "{failed:?}");
    fs::write(&path, issue.to_string()).unwrap();
    assert_eq!(
        success(&run_live(temp.path(), false)),
        read(&batch, LIVE_CUTOFF)
    );
}

fn sample() -> Value {
    serde_json::from_str(include_str!("fixtures/consumer.json")).unwrap()
}

// Only the fixture's one-line JSON payload changes. The CLI still parses the
// fences, validates both carriers and resolves all evidence references.
fn edit(comment: &mut Value, change: impl FnOnce(&mut Value)) {
    let body = comment["body"].as_str().unwrap();
    let (label, rest) = body.split_once('\n').unwrap();
    let (payload, fence) = rest.split_once('\n').unwrap();
    let mut record: Value = serde_json::from_str(payload).unwrap();
    change(&mut record);
    comment["body"] = json!(format!("{label}\n{record}\n{fence}"));
}

fn prereg(batch: &mut Value, change: impl FnOnce(&mut Value)) {
    edit(&mut batch["issues"][0]["comments"][0], change);
}

fn terminal(batch: &mut Value, change: impl FnOnce(&mut Value)) {
    edit(&mut batch["issues"][0]["comments"][1], change);
}

fn published(comment: &mut Value, time: &str) {
    comment["created_at"] = json!(time);
    comment["updated_at"] = json!(time);
}

fn forecast(probability: Value) -> Value {
    let mut batch = sample();
    prereg(&mut batch, |r| {
        r["predictions"][0]["probability"] = probability
    });
    batch
}

fn unresolved(batch: &mut Value) {
    terminal(batch, |t| {
        t["status"] = json!("unresolved");
        t["settled_at"] = Value::Null;
        t["shape_evidence"] = Value::Null;
    });
}

#[test]
fn test_invalid_probabilities_are_named_failures() {
    for p in [
        json!(-0.01),
        json!(1.01),
        json!(true),
        json!("0.5"),
        Value::Null,
    ] {
        reject(&forecast(p), "INVALID_PROBABILITY");
    }
}

#[test]
fn test_missing_fields_and_unknown_fields_fail() {
    for field in [
        "event",
        "deadline",
        "scoring_rule",
        "surprise_threshold",
        "predictions",
    ] {
        let mut batch = sample();
        prereg(&mut batch, |r| {
            r.as_object_mut().unwrap().remove(field).unwrap();
        });
        reject(&batch, "FIELDS");
    }
    let mut batch = sample();
    prereg(&mut batch, |r| r["value_function"] = json!([0, 0, 0, 0, 0]));
    reject(&batch, "FIELDS");
}

#[test]
fn test_posthoc_prediction_is_rejected() {
    let mut batch = sample();
    published(&mut batch["issues"][0]["comments"][0], END);
    reject(&batch, "POSTHOC_PREDICTION");
}

#[test]
fn test_carrier_edits_and_payload_backdating_are_rejected() {
    let mut batch = sample();
    batch["issues"][0]["comments"][0]["updated_at"] = json!(END);
    reject(&batch, "EDITED_PREREGISTRATION");
    let mut batch = sample();
    prereg(&mut batch, |r| {
        r["registered_at"] = json!("2025-12-31T23:59:59Z")
    });
    reject(&batch, "FIELDS");
}

#[test]
fn test_event_identity_is_checked_for_forecast_and_terminal() {
    let mut batch = sample();
    let different = "For some natural number n";
    prereg(&mut batch, |r| {
        r["predictions"][0]["event"]["quantifiers"] = json!(different)
    });
    reject(&batch, "EVENT_MISMATCH");
    let mut batch = sample();
    terminal(&mut batch, |t| t["event"]["quantifiers"] = json!(different));
    reject(&batch, "EVENT_MISMATCH");
}

#[test]
fn test_inline_fence_mentions_are_not_registration_blocks() {
    let mut batch = sample();
    batch["issues"][0]["issue"]["body"] = json!("Use the inline ` ```research-prereg-v1 ` label.");
    assert_eq!(read(&batch, AFTER)["units"][0]["mode"], "p2");
}

#[test]
fn test_duplicate_seats_blocks_and_units_are_rejected() {
    let mut batch = sample();
    prereg(&mut batch, |r| {
        let seats = r["predictions"].as_array_mut().unwrap();
        seats.push(seats[0].clone());
    });
    reject(&batch, "DUPLICATE_SEAT");

    let mut batch = sample();
    let comment = &mut batch["issues"][0]["comments"][0];
    let body = comment["body"].as_str().unwrap();
    comment["body"] = json!(format!("{body}\n{body}"));
    reject(&batch, "DUPLICATE_BLOCK");

    let mut batch = sample();
    let issues = batch["issues"].as_array_mut().unwrap();
    issues.push(issues[0].clone());
    reject(&batch, "DUPLICATE_UNIT");
}

#[test]
fn test_rule_version_and_threshold_are_validated() {
    for (field, value, code) in [
        (
            "scoring_rule",
            json!({"name":"binary-brier","version":2}),
            "SCORING_RULE",
        ),
        ("surprise_threshold", json!(-0.1), "INVALID_THRESHOLD"),
        ("surprise_threshold", json!(1.1), "INVALID_THRESHOLD"),
    ] {
        let mut batch = sample();
        prereg(&mut batch, |r| r[field] = value);
        reject(&batch, code);
    }
}

#[test]
fn test_evidence_references_are_resolved_and_excerpts_checked() {
    let mut batch = sample();
    batch["evidence"] = json!([]);
    reject(&batch, "DANGLING_EVIDENCE");
    let mut batch = sample();
    batch["evidence"][0]["body"] = json!("unrelated proof_shape: bind-only");
    reject(&batch, "EVIDENCE_MISMATCH");
}

#[test]
fn test_brier_known_example_and_probability_endpoints() {
    for (p, status, score) in [
        (json!(0.75), "proved", "1/16"),
        (json!(0.75), "refuted", "9/16"),
        (json!(0), "refuted", "0"),
        (json!(0), "proved", "1"),
        (json!(1), "refuted", "1"),
        (json!(1), "proved", "0"),
    ] {
        let mut batch = forecast(p);
        terminal(&mut batch, |t| t["status"] = json!(status));
        let unit = &read(&batch, AFTER)["units"][0];
        assert_eq!(unit["scores"][0]["brier"], score, "{unit}");
        assert_eq!(unit["score_status"], "scored");
    }
}

fn seats(probabilities: &[(&str, u8)]) -> Value {
    let mut batch = sample();
    prereg(&mut batch, |r| {
        r["predictions"] = probabilities
            .iter()
            .map(|(name, p)| {
                json!({"seat":format!("predictor-{name}"), "model_family":format!("family-{name}"),
                "event":r["event"], "probability":p})
            })
            .collect();
    });
    batch
}

#[test]
fn test_aggregate_is_equal_seat_mean_and_y_uses_mean_brier() {
    let unit = &read(&seats(&[("a", 0), ("b", 1)]), AFTER)["units"][0];
    assert_eq!(unit["aggregate_probability"], "1/2");
    assert_eq!(unit["surprise"], "1/2");
    assert_eq!(unit["y"], 1);
    assert_eq!(unit["model_families"], json!(["family-a", "family-b"]));
}

#[test]
fn test_asymmetric_three_seat_arithmetic_means() {
    let unit = &read(&seats(&[("a", 0), ("b", 0), ("c", 1)]), AFTER)["units"][0];
    assert_eq!(unit["aggregate_probability"], "1/3");
    assert_eq!(unit["surprise"], "2/3");
    assert_eq!(unit["y"], 1);
}

#[test]
fn test_registered_threshold_boundary_is_inclusive() {
    let mut batch = forecast(json!(0.5));
    let result = read(&batch, AFTER);
    assert_eq!(result["units"][0]["surprise"], "1/4");
    assert_eq!(result["units"][0]["y"], 1);
    prereg(&mut batch, |r| r["surprise_threshold"] = json!(0.25001));
    assert_eq!(read(&batch, AFTER)["units"][0]["y"], 0);
    // A binary64 round trip would collapse this threshold onto 1/4.
    prereg(&mut batch, |r| {
        r["surprise_threshold"] = serde_json::from_str("0.25000000000000000001").unwrap()
    });
    assert_eq!(read(&batch, AFTER)["units"][0]["y"], 0);
}

#[test]
fn test_unsettled_is_never_scored_as_a_negative_answer() {
    let mut batch = sample();
    unresolved(&mut batch);
    let result = read(&batch, AFTER);
    let unit = &result["units"][0];
    assert_eq!(unit["x"], 0);
    assert_eq!(unit["y"], 0);
    assert_eq!(unit["z"], 1);
    assert_eq!(unit["mode"], "p3");
    assert_eq!(unit["scores"], json!([]));
    assert_eq!(unit.get("surprise"), Some(&Value::Null));
    assert_eq!(unit["score_status"], "unsettled");
    assert_eq!(result["batch"]["score_coverage"], "0");
    assert_eq!(result["batch"]["missing_counts"]["answer_units"], 1);
}

#[test]
fn test_missing_prediction_never_creates_y_or_a_mode() {
    let mut batch = sample();
    prereg(&mut batch, |r| r["predictions"] = json!([]));
    let result = read(&batch, AFTER);
    let unit = &result["units"][0];
    assert_eq!(unit.get("y"), Some(&Value::Null));
    assert_eq!(unit.get("mode"), Some(&Value::Null));
    assert_eq!(unit["score_status"], "missing-predictions");
    assert_eq!(result["batch"]["missing_counts"]["prediction_units"], 1);
    assert_eq!(result["batch"]["mode_denominator"], 0);
    assert_eq!(result["batch"].get("X"), Some(&Value::Null));
}

#[test]
fn test_missing_preregistration_and_missing_shape_remain_unmeasured() {
    let mut batch = sample();
    batch["issues"][0]["comments"][0]["body"] = json!("Historical record without predictions.");
    let unit = &read(&batch, AFTER)["units"][0];
    assert_eq!(unit.get("y"), Some(&Value::Null));
    assert_eq!(unit.get("mode"), Some(&Value::Null));
    assert_eq!(unit["evidence_status"], "missing-preregistration");

    let mut batch = sample();
    terminal(&mut batch, |t| t["shape_evidence"] = Value::Null);
    let result = read(&batch, AFTER);
    assert_eq!(result["units"][0].get("x"), Some(&Value::Null));
    assert_eq!(result["units"][0].get("mode"), Some(&Value::Null));
    assert_eq!(result["batch"]["missing_counts"]["shape_units"], 1);
}

#[test]
fn test_terminal_contract_is_checked_without_a_scored_answer() {
    let mut batch = sample();
    batch["issues"][0]["comments"][0]["body"] = json!("Historical record without predictions.");
    terminal(&mut batch, |t| *t = json!({}));
    reject(&batch, "FIELDS");

    let mut batch = sample();
    published(&mut batch["issues"][0]["comments"][1], AFTER);
    terminal(&mut batch, |t| {
        t["settled_at"] = json!(AFTER);
        t["shape_evidence"]["excerpt"] = json!("not an existing proof_shape line");
    });
    reject(&batch, "EVIDENCE_MISMATCH");
}

// Produce distinct carrier URLs while keeping each terminal's references
// paired with its own evidence. Each row describes a unit in input order.
fn combine(rows: &[(u64, Value, &str, &str)]) -> Value {
    let mut issues = Vec::new();
    let mut evidence = Vec::new();
    for (number, p, shape, status) in rows {
        let mut batch = forecast(p.clone());
        let issue = format!("https://github.com/the-omega-institute/trureturing/issues/{number}");
        let pull = format!(
            "https://github.com/the-omega-institute/trureturing/pull/{}",
            number + 100
        );
        let line = format!("proof_shape: {shape}");
        let item = &mut batch["issues"][0];
        item["issue"]["html_url"] = json!(issue);
        item["comments"][0]["html_url"] = json!(format!("{issue}#issuecomment-2"));
        item["comments"][1]["html_url"] = json!(format!("{issue}#issuecomment-1"));
        terminal(&mut batch, |t| {
            t["status"] = json!(status);
            t["evidence"]["url"] = json!(pull);
            t["shape_evidence"] = json!({"url":pull, "excerpt":line});
        });
        if *status == "unresolved" {
            unresolved(&mut batch);
        }
        batch["evidence"][0]["html_url"] = json!(pull);
        batch["evidence"][0]["body"] = json!(format!(
            "{line}\nExisting mathematical settlement evidence."
        ));
        issues.push(batch["issues"][0].take());
        evidence.push(batch["evidence"][0].take());
    }
    json!({"issues":issues, "evidence":evidence})
}

const MODES: [&str; 5] = ["p0", "p2", "p5", "p25", "p3"];

#[test]
fn test_all_five_modes_and_complete_counts() {
    let batch = combine(&[
        (1, json!(1), "bind-only", "proved"),
        (2, json!(1), "content", "proved"),
        (3, json!(0), "bind-only", "proved"),
        (4, json!(0), "content", "proved"),
        (5, json!(0), "bind-only", "unresolved"),
    ]);
    let result = read(&batch, AFTER);
    let modes: Vec<_> = result["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|unit| unit["mode"].as_str().unwrap())
        .collect();
    assert_eq!(modes, MODES);
    let totals = &result["batch"];
    assert_eq!(
        totals["five_counts"],
        json!({"p0":1,"p2":1,"p5":1,"p25":1,"p3":1})
    );
    assert_eq!(totals["X"], "2/5");
    assert_eq!(totals["Y"], "2/5");
    assert_eq!(totals["Z"], "1/5");
    assert_eq!(totals["score_coverage"], "4/5");
    assert_eq!(totals["mode_coverage"], "1");
    assert!(totals.get("expected_value").is_none());
    assert!(totals.get("ranking").is_none());
}

#[test]
fn test_same_three_rates_different_five_cells_are_distinguished() {
    let totals = |first, second| {
        let batch = combine(&[
            (1, json!(1), first, "proved"),
            (2, json!(0), second, "proved"),
        ]);
        read(&batch, AFTER)["batch"].take()
    };
    let a = totals("content", "bind-only");
    let b = totals("bind-only", "content");
    for (rate, expected) in [("X", "1/2"), ("Y", "1/2"), ("Z", "0")] {
        assert_eq!(a[rate], expected);
        assert_eq!(a[rate], b[rate]);
    }
    let diff = MODES.map(|mode| {
        b["five_counts"][mode].as_i64().unwrap() - a["five_counts"][mode].as_i64().unwrap()
    });
    assert_eq!(diff, [1, -1, -1, 1, 0]);
    assert_ne!(a["five_counts"], b["five_counts"]);
}

#[test]
fn test_early_settlement_can_be_scored_before_deadline() {
    let unit = &read(&sample(), END)["units"][0];
    assert_eq!(unit["mode"], "p2");
    assert_eq!(unit["score_status"], "scored");
}

#[test]
fn test_deadline_is_required_for_unresolved_readings() {
    let mut batch = sample();
    unresolved(&mut batch);
    rejected(&cli(&batch.to_string(), END), "BEFORE_DEADLINE");
    assert_eq!(read(&batch, DEADLINE)["units"][0]["mode"], "p3");
}

#[test]
fn test_settlement_after_deadline_is_unsettled_at_cutoff() {
    let mut batch = sample();
    published(&mut batch["issues"][0]["comments"][1], AFTER);
    terminal(&mut batch, |t| t["settled_at"] = json!(AFTER));
    let unit = &read(&batch, AFTER)["units"][0];
    assert_eq!(unit["mode"], "p3");
    assert_eq!(unit["scores"], json!([]));
    terminal(&mut batch, |t| t["settled_at"] = json!(DEADLINE));
    assert_eq!(read(&batch, AFTER)["units"][0]["mode"], "p2");
}

#[test]
fn test_future_and_incoherent_times_are_rejected() {
    let mut batch = sample();
    terminal(&mut batch, |t| t["settled_at"] = json!(T0));
    reject(&batch, "SETTLEMENT_TIME");
    let mut batch = sample();
    batch["issues"][0]["comments"][0]["created_at"] = json!("2026-01-01");
    reject(&batch, "TIMESTAMP");
    let mut batch = sample();
    published(
        &mut batch["issues"][0]["comments"][1],
        "2026-01-01T04:00:01Z",
    );
    reject(&batch, "CARRIER_TIME");
}

#[test]
fn test_edited_terminal_and_issue_body_registration_are_rejected() {
    let mut batch = sample();
    batch["issues"][0]["comments"][1]["updated_at"] = json!(AFTER);
    reject(&batch, "EDITED_TERMINAL");
    let mut batch = sample();
    let item = &mut batch["issues"][0];
    let mut registration = item["comments"].as_array_mut().unwrap().remove(0);
    item["issue"]["body"] = registration["body"].take();
    reject(&batch, "PREREG_CARRIER");
}

#[test]
fn test_late_terminal_can_report_a_timely_existing_settlement() {
    let mut batch = sample();
    published(&mut batch["issues"][0]["comments"][1], AFTER);
    let unit = &read(&batch, AFTER)["units"][0];
    assert_eq!(unit["mode"], "p2");
    assert_eq!(unit["scores"][0]["brier"], "1/16");
}

#[test]
fn test_registration_time_comes_from_unchanged_carrier() {
    assert_eq!(read(&sample(), AFTER)["units"][0]["registered_at"], T0);
}

#[test]
fn test_input_order_does_not_change_output() {
    let mut batch = combine(&[
        (2, json!(0.75), "content", "proved"),
        (1, json!(0.75), "content", "proved"),
    ]);
    let first = read(&batch, AFTER);
    assert_eq!(first["batch"]["unit_count"], 2);
    assert_eq!(
        first["units"][0]["issue"],
        batch["issues"][1]["issue"]["html_url"]
    );
    assert_eq!(
        first["units"][1]["issue"],
        batch["issues"][0]["issue"]["html_url"]
    );
    for key in ["issues", "evidence"] {
        batch[key].as_array_mut().unwrap().reverse();
    }
    assert_eq!(first, read(&batch, AFTER));
}
