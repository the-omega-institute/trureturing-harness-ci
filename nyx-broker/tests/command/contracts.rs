//! Tools #226 NyxContracts and the four byte-level comparisons, by original test name.
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BRIEF: &str = "Prove the lemma.\nUse ∑ and \u{2028} safely.\n";
const REQUEST: &str = concat!(
    r#"{"model": "oracle/big-pool", "stream": true, "messages": [{"role": "user", "content": "Prove the lemma.\nUse ∑ and "#,
    "\u{2028}",
    r#" safely.\n"}]}"#
);
const LISTING: &str = r#"{"pools": [
    {"slug": "small-pool", "is_active": true, "online_workers": 2},
    {"slug": "big-pool", "is_active": true, "online_workers": 9},
    {"slug": "idle-pool", "is_active": false, "online_workers": 50}]}"#;
const X: &str = r#"{"choices": [{"delta": {"content": "x"}, "finish_reason": null}]}"#;
const STOP: &str = r#"{"choices": [{"delta": {}, "finish_reason": "stop"}], "oracle": {"task_id": "task-0001", "model_label": "chatgpt-pro", "observed_model_switcher": "gpt", "observed_model_effort": "pro"}}"#;
const NO_TASK: &str = r#"{"choices": [{"delta": {}, "finish_reason": "stop"}]}"#;
const ERROR: &str = r#"{"error": {"code": "model_unavailable"}}"#;
const DONE: &str = "[DONE]";
const LIST: &str = "pools\n";
const ONCE: &str = "pools\nchat\n";
const TWICE: &str = "pools\nchat\nchat\n";

fn sse(events: &[&str]) -> String {
    events
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect()
}

fn content(text: &str) -> String {
    X.replace(r#""x""#, &json!(text).to_string())
}

fn good() -> String {
    sse(&[&content("Hello, ")]) + ": keep-alive\n\n" + &sse(&[&content("world."), STOP, DONE])
}

struct Nyx {
    root: tempfile::TempDir,
    fake: PathBuf,
    work: PathBuf,
    brief: PathBuf,
    out: PathBuf,
}

impl Nyx {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("nyx contract ")
            .tempdir()
            .unwrap();
        let path = root.path().canonicalize().unwrap();
        let fake = path.join("fake dir");
        let work = path.join("work dir");
        fs::create_dir(&fake).unwrap();
        fs::create_dir(&work).unwrap();
        super::install_carrier(&fake);
        let brief = work.join("brief.md");
        let out = work.join("answer.txt");
        fs::write(&brief, BRIEF).unwrap();
        let f = Self {
            root,
            fake,
            work,
            brief,
            out,
        };
        f.listing(LISTING);
        f.attempt(1, &good(), 0, "");
        f
    }

    fn listing(&self, text: &str) {
        fs::write(self.fake.join("listing"), text).unwrap();
    }

    fn attempt(&self, number: usize, stream: &str, code: u8, stderr: &str) {
        let dir = self.fake.join(format!("chat.{number}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("stream"), stream).unwrap();
        fs::write(dir.join("stderr"), stderr).unwrap();
        fs::write(dir.join("exit"), code.to_string()).unwrap();
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_trureturing-nyx-broker"));
        cmd.current_dir(self.root.path())
            .env_clear()
            .env("PATH", &self.work)
            .env("EXPECTED_CWD", &self.work)
            .env("NYX_CLI", self.fake.join("nyxid"))
            .env("NYX_RECONNECT_ATTEMPTS", "0");
        cmd
    }

    fn ask(&self) -> Command {
        let mut cmd = self.command();
        cmd.arg("ask").arg(&self.brief).arg(&self.out);
        cmd
    }

    fn pools(&self) -> Command {
        let mut cmd = self.command();
        cmd.env("EXPECTED_CWD", self.root.path()).arg("pools");
        cmd
    }

    fn run(&self, cmd: &mut Command, code: i32, calls: &str) -> Output {
        let trace = self.fake.join("calls");
        fs::write(&trace, []).unwrap();
        let result = cmd.output().unwrap();
        if let Ok(detail) = fs::read_to_string(self.fake.join("unexpected")) {
            panic!("wrong carrier cwd or arguments: {detail}");
        }
        assert_eq!(result.status.code(), Some(code), "{cmd:?}: {result:?}");
        assert_eq!(fs::read_to_string(trace).unwrap(), calls, "{cmd:?}");
        result
    }

    fn artifact(&self, suffix: &str) -> Vec<u8> {
        fs::read(self.work.join(format!("answer.txt{suffix}"))).unwrap()
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.work)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn check(&self, cmd: &mut Command, reason: &str, calls: &str) -> (Value, Output) {
        let complete = reason == "COMPLETE";
        let result = self.run(cmd, i32::from(!complete), calls);
        let status: Value = serde_json::from_slice(&self.artifact(".status.json")).unwrap();
        let state = if complete { "COMPLETE" } else { "NOT_COMPLETE" };
        assert_eq!(status["status"], state);
        assert_eq!(status["reason_code"], reason);
        assert_eq!(self.out.try_exists().unwrap(), complete);
        assert!(
            result
                .stdout
                .starts_with(format!("NYX_RESULT status={state} reason={reason} ").as_bytes())
        );
        (status, result)
    }

    fn reason(&self, stream: &str, code: u8, reason: &str) {
        self.attempt(1, stream, code, "");
        self.check(&mut self.ask(), reason, ONCE);
    }
}

#[test]
fn test_usage_errors_exit_two_without_any_call() {
    let f = Nyx::new();
    let brief = f.brief.to_str().unwrap();
    let out = f.out.to_str().unwrap();
    let missing = f.work.join("missing.md");
    for args in [
        &[][..],
        &["bogus"],
        &["ask"],
        &["ask", brief],
        &["ask", brief, out, "extra"],
        &["ask", missing.to_str().unwrap(), out],
        &["ask", brief, brief],
        &["ask", brief, f.work.to_str().unwrap()],
        &["pools", "extra"],
    ] {
        let result = f.run(f.command().args(args), 2, "");
        assert!(String::from_utf8(result.stderr).unwrap().contains("usage"));
    }
}

#[test]
fn test_artifact_name_colliding_with_brief_is_rejected() {
    let f = Nyx::new();
    let brief = f.work.join("x.stream");
    fs::write(&brief, "brief\n").unwrap();
    f.run(
        f.command().arg("ask").arg(&brief).arg(f.work.join("x")),
        2,
        "",
    );
    assert_eq!(fs::read(brief).unwrap(), b"brief\n");
}

#[test]
fn test_non_utf8_brief_is_not_sent() {
    let f = Nyx::new();
    fs::write(&f.brief, b"\xff\xfe broken").unwrap();
    f.check(&mut f.ask(), "BRIEF_INVALID", "");
}

#[test]
fn test_no_active_pool_with_workers_is_broker_unavailable() {
    let f = Nyx::new();
    for (listing, rc) in [
        (
            r#"{"pools":[{"slug":"a","is_active":false,"online_workers":9},{"slug":"b","is_active":true,"online_workers":0}]}"#,
            "0",
        ),
        ("not json", "0"),
        (r#"{"pools":"x"}"#, "0"),
        (
            r#"{"pools":[{"slug":"a","is_active":true,"online_workers":3}]}"#,
            "1",
        ),
    ] {
        f.listing(listing);
        f.check(f.ask().env("LISTING_EXIT", rc), "BROKER_UNAVAILABLE", LIST);
    }
}

#[test]
fn test_missing_cli_is_broker_unavailable() {
    let f = Nyx::new();
    f.check(
        f.ask().env("NYX_CLI", f.root.path().join("absent-nyxid")),
        "BROKER_UNAVAILABLE",
        "",
    );
}

#[test]
fn test_pool_with_most_online_workers_wins_and_ties_keep_listing_order() {
    let f = Nyx::new();
    f.listing(r#"{"pools":[{"slug":"first","is_active":true,"online_workers":4},{"slug":"second","is_active":true,"online_workers":4},{"slug":"third","is_active":true,"online_workers":3}]}"#);
    assert_eq!(f.check(&mut f.ask(), "COMPLETE", ONCE).0["pool"], "first");
}

#[test]
fn test_explicit_pool_must_be_listed_active_with_workers() {
    let f = Nyx::new();
    let (status, _) = f.check(f.ask().env("NYX_POOL", "small-pool"), "COMPLETE", ONCE);
    assert_eq!(status["pool"], "small-pool");
    for pool in ["idle-pool", "unknown-pool"] {
        f.check(f.ask().env("NYX_POOL", pool), "BROKER_UNAVAILABLE", LIST);
    }
}

#[test]
fn test_pools_verb_lists_pools_and_marks_the_chosen_one() {
    let f = Nyx::new();
    let result = f.run(&mut f.pools(), 0, LIST);
    assert_eq!(
        result.stdout,
        concat!(
            "pool                             active  online chosen\n",
            "small-pool                       True         2 no\n",
            "big-pool                         True         9 yes\n",
            "idle-pool                        False       50 no\n",
            "NYX_POOLS chosen=big-pool\n",
        )
        .as_bytes()
    );
    f.listing("not json");
    f.run(&mut f.pools(), 1, LIST);
    f.listing(r#"{"pools":[{"slug":"a","is_active":false,"online_workers":1}]}"#);
    let result = f.run(&mut f.pools(), 1, LIST);
    assert!(result.stdout.ends_with(b"NYX_POOLS chosen=<none>\n"));
}

#[test]
fn test_complete_answer_request_and_status() {
    let f = Nyx::new();
    let (status, result) = f.check(f.ask().current_dir(&f.fake), "COMPLETE", ONCE);
    assert_eq!(f.artifact(""), b"Hello, world.");
    assert_eq!(
        fs::read(f.fake.join("request.1")).unwrap(),
        REQUEST.as_bytes()
    );
    assert_eq!(status["carrier_exit"], 0);
    assert_eq!(status["task_id"], "task-0001");
    assert_eq!(
        status["model"],
        json!({
            "model_label": "chatgpt-pro", "observed_model_switcher": "gpt", "observed_model_effort": "pro"
        })
    );
    assert_eq!(status["answer_ref"], json!(f.out));
    assert_eq!(
        fs::read(status["stream_ref"].as_str().unwrap()).unwrap(),
        good().as_bytes()
    );
    assert!(
        result.stdout.starts_with(
            b"NYX_RESULT status=COMPLETE reason=COMPLETE pool=big-pool task=task-0001 "
        )
    );
}

#[test]
fn test_stream_flag_preserves_partial_sse_after_carrier_failure() {
    let f = Nyx::new();
    let partial = sse(&[&content("partial response")]);
    f.attempt(1, &partial, 1, "");
    let (status, _) = f.check(&mut f.ask(), "CARRIER_EXIT_NONZERO", ONCE);
    assert_eq!(
        fs::read(status["stream_ref"].as_str().unwrap()).unwrap(),
        partial.as_bytes()
    );
}

#[test]
fn test_disconnect_reconnects_and_keeps_only_the_completed_answer() {
    let f = Nyx::new();
    f.attempt(1, &sse(&[&content("partial response")]), 1, "");
    f.attempt(2, &good(), 0, "");
    let (s, _) = f.check(
        f.ask().env("NYX_RECONNECT_ATTEMPTS", "2"),
        "COMPLETE",
        TWICE,
    );
    assert_eq!(f.artifact(""), b"Hello, world.");
    assert_eq!(
        json!([s["attempts"], s["reconnects"], s["reconnect_limit"]]),
        json!([2, 1, 2])
    );
    assert_eq!(
        fs::read(s["stream_ref"].as_str().unwrap()).unwrap(),
        good().as_bytes()
    );
}

#[test]
fn test_reconnect_limit_leaves_final_failed_attempt_without_an_answer() {
    let f = Nyx::new();
    let partial = sse(&[&content("partial response")]);
    for n in 1..=3 {
        f.attempt(n, &partial, 1, "");
    }
    let (s, _) = f.check(
        f.ask().env("NYX_RECONNECT_ATTEMPTS", "2"),
        "CARRIER_EXIT_NONZERO",
        "pools\nchat\nchat\nchat\n",
    );
    assert_eq!(
        json!([s["attempts"], s["reconnects"], s["reconnect_limit"]]),
        json!([3, 2, 2])
    );
    assert_eq!(f.artifact(".stream"), partial.as_bytes());
}

#[test]
fn test_crlf_lines_and_unicode_separators_are_preserved() {
    let f = Nyx::new();
    let text = "a\u{2028}b ∑";
    let stream = sse(&[&content(text), STOP, DONE]).replace('\n', "\r\n");
    f.reason(&stream, 0, "COMPLETE");
    assert_eq!(f.artifact(""), text.as_bytes());
    assert_eq!(f.artifact(".stream"), stream.as_bytes());
}

#[test]
fn test_every_incomplete_shape_is_not_complete_and_leaves_no_answer() {
    let f = Nyx::new();
    let empty_task = r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"oracle":{"task_id":""}}"#;
    for (reason, stream, code) in [
        ("CARRIER_EXIT_NONZERO", good(), 1),
        ("STREAM_MALFORMED", sse(&[X, "{not json", STOP, DONE]), 0),
        ("BROKER_ERROR", sse(&[X, ERROR, DONE]), 0),
        ("STREAM_NOT_TERMINAL", sse(&[X, STOP]), 0),
        ("TASK_ID_MISSING", sse(&[X, empty_task, DONE]), 0),
    ] {
        fs::write(&f.out, "stale answer from an earlier run").unwrap();
        f.reason(&stream, code, reason);
    }
    f.reason(&good(), 0, "COMPLETE");
    assert_eq!(f.artifact(""), b"Hello, world.");
}

#[test]
fn test_finish_reason_other_than_stop_and_quoted_done_are_not_terminal() {
    let f = Nyx::new();
    for stream in [
        sse(&[X, &STOP.replace("stop", "length"), DONE]),
        sse(&[&content("data: [DONE]\n[DONE]"), STOP]),
    ] {
        f.reason(&stream, 0, "STREAM_NOT_TERMINAL");
    }
}

#[test]
fn test_broker_error_detail_is_reported() {
    let f = Nyx::new();
    let error = json!({"code":"prompt_delivery_uncertain","message":"unknown"});
    f.attempt(1, &sse(&[&json!({"error":error}).to_string(), DONE]), 0, "");
    let (s, result) = f.check(&mut f.ask(), "BROKER_ERROR", ONCE);
    assert_eq!(s["broker_error"], error);
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("prompt_delivery_uncertain")
    );
}

#[test]
fn test_carrier_stderr_is_kept() {
    let f = Nyx::new();
    let error = "{\"status\": 429, \"error\": \"queue full\"}\n";
    f.attempt(1, "", 1, error);
    let (s, _) = f.check(&mut f.ask(), "CARRIER_EXIT_NONZERO", ONCE);
    assert_eq!(
        fs::read(s["stderr_ref"].as_str().unwrap()).unwrap(),
        error.as_bytes()
    );
}

const COMPLETE_FILES: [&str; 6] = [
    "answer.txt",
    "answer.txt.request.json",
    "answer.txt.status.json",
    "answer.txt.stderr",
    "answer.txt.stream",
    "brief.md",
];

#[test]
fn test_rerun_replaces_previous_artifacts() {
    let f = Nyx::new();
    f.check(&mut f.ask(), "COMPLETE", ONCE);
    f.reason(&sse(&[&content("second"), STOP, DONE]), 0, "COMPLETE");
    assert_eq!(f.artifact(""), b"second");
    assert_eq!(f.files(), COMPLETE_FILES);
}

#[test]
fn test_the_last_reported_finish_reason_decides() {
    let f = Nyx::new();
    let first = X.replace("null", r#""stop""#);
    f.reason(
        &sse(&[&first, &STOP.replace("stop", "length"), DONE]),
        0,
        "STREAM_NOT_TERMINAL",
    );
    f.reason(
        &sse(&[&first.replace("stop", "length"), STOP, DONE]),
        0,
        "COMPLETE",
    );
    assert_eq!(f.artifact(""), b"x");
}

#[test]
fn test_only_the_final_chunk_oracle_carries_the_task_id() {
    let f = Nyx::new();
    let first = STOP
        .replace(r#""stop""#, "null")
        .replace(r#""delta": {}"#, r#""delta": {"content": "x"}"#);
    for last in [
        NO_TASK,
        r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"oracle":{"task_id":123}}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"oracle":{"task_id":null}}"#,
    ] {
        f.reason(&sse(&[&first, last, DONE]), 0, "TASK_ID_MISSING");
    }
}

#[test]
fn test_an_error_key_fails_even_when_its_value_is_null() {
    let f = Nyx::new();
    for value in ["null", r#""""#, "{}", "false"] {
        let last = format!(r#"{}, "error": {value}}}"#, STOP.strip_suffix('}').unwrap());
        f.reason(&sse(&[X, &last, DONE]), 0, "BROKER_ERROR");
    }
}

#[test]
fn test_non_object_and_mistyped_chunks_are_malformed() {
    let f = Nyx::new();
    for bad in [
        "[1, 2]",
        r#""text""#,
        "7",
        "null",
        r#"{"choices": {"delta": {}}}"#,
        r#"{"choices": ["x"]}"#,
        r#"{"choices": [{"delta": "x"}]}"#,
        r#"{"choices": [{"delta": {"content": 5}}]}"#,
        r#"{"choices": [{"delta": {}, "finish_reason": 1}]}"#,
        r#"{"choices": [], "oracle": "task"}"#,
    ] {
        f.reason(&sse(&[X, bad, STOP, DONE]), 0, "STREAM_MALFORMED");
    }
}

#[test]
fn test_reason_precedence_follows_the_condition_order() {
    let f = Nyx::new();
    for (reason, stream, rc) in [
        ("CARRIER_EXIT_NONZERO", sse(&["{not json", ERROR]), 1),
        ("STREAM_MALFORMED", sse(&["{not json", ERROR, NO_TASK]), 0),
        ("BROKER_ERROR", sse(&[ERROR, NO_TASK]), 0),
        ("STREAM_NOT_TERMINAL", sse(&[X, NO_TASK]), 0),
        ("TASK_ID_MISSING", sse(&[X, NO_TASK, DONE]), 0),
    ] {
        f.reason(&stream, rc, reason);
    }
}

#[test]
fn test_a_pre_dispatch_failure_removes_every_earlier_artifact() {
    let f = Nyx::new();
    for reason in ["BRIEF_INVALID", "BROKER_UNAVAILABLE"] {
        fs::write(&f.brief, "Prove the lemma.\n").unwrap();
        f.check(&mut f.ask(), "COMPLETE", ONCE);
        assert_eq!(f.files(), COMPLETE_FILES);
        let mut cmd = f.ask();
        if reason == "BRIEF_INVALID" {
            fs::write(&f.brief, [0xff]).unwrap();
        } else {
            cmd.env("NYX_CLI", f.root.path().join("absent-nyxid"));
        }
        f.check(&mut cmd, reason, "");
        assert_eq!(f.files(), ["answer.txt.status.json", "brief.md"]);
    }
    f.check(&mut f.ask(), "COMPLETE", ONCE);
    assert_eq!(f.artifact(""), b"Hello, world.");
}

#[test]
fn test_relative_cli_path_is_anchored_at_the_invocation_directory() {
    let f = Nyx::new();
    f.check(f.ask().env("NYX_CLI", "fake dir/nyxid"), "COMPLETE", ONCE);
    assert_eq!(f.artifact(""), b"Hello, world.");
}

#[test]
fn test_brief_named_like_a_temporary_file_survives() {
    let f = Nyx::new();
    for name in ["answer.txt.tmp", "answer.txt.status.json.tmp"] {
        let brief = f.work.join(name);
        fs::write(&brief, "Prove the lemma.\n").unwrap();
        f.check(
            f.command().arg("ask").arg(&brief).arg(&f.out),
            "COMPLETE",
            ONCE,
        );
        assert_eq!(fs::read(&brief).unwrap(), b"Prove the lemma.\n");
        fs::remove_file(brief).unwrap();
    }
}

// Tools #226 nyx.py:243–323. The four comparisons include stdout, stderr,
// exact artifact bytes (including absent vs empty) and every proxy invocation.
mod captures {
    use super::*;
    use std::path::Path;

    const START: &str = "nyx: broker call starting: pool big-pool\n";

    fn artifacts(f: &Nyx, expected: Value, stream: &str, stderr: &str, answer: Option<&str>) {
        let names = if answer.is_some() {
            &COMPLETE_FILES[..]
        } else {
            &COMPLETE_FILES[1..]
        };
        assert_eq!(f.files(), names);
        if let Some(text) = answer {
            assert_eq!(f.artifact(""), text.as_bytes());
        }
        for i in 1..=expected["attempts"].as_u64().unwrap() {
            assert_eq!(
                fs::read(f.fake.join(format!("request.{i}"))).unwrap(),
                REQUEST.as_bytes()
            );
        }
        assert_eq!(f.artifact(".request.json"), REQUEST.as_bytes());
        assert_eq!(f.artifact(".stream"), stream.as_bytes());
        assert_eq!(f.artifact(".stderr"), stderr.as_bytes());
        assert_eq!(
            f.artifact(".status.json"),
            format!("{expected:#}\n").as_bytes()
        );
    }

    fn complete(dir: &Path, attempts: u8, reconnects: u8) -> Value {
        json!({
            "schema_version": 1, "status": "COMPLETE", "reason_code": "COMPLETE",
            "pool": "big-pool", "carrier_exit": 0, "task_id": "task-0001",
            "model": {"model_label": "chatgpt-pro", "observed_model_switcher": "gpt", "observed_model_effort": "pro"},
            "broker_error": null, "brief_ref": dir.join("brief.md"),
            "request_ref": dir.join("answer.txt.request.json"), "stream_ref": dir.join("answer.txt.stream"),
            "stderr_ref": dir.join("answer.txt.stderr"), "reconnect_limit": reconnects,
            "attempts": attempts, "reconnects": reconnects, "answer_ref": dir.join("answer.txt")
        })
    }

    #[test]
    fn test_relative_ask_artifacts_and_carrier_invocation() {
        let f = Nyx::new();
        f.attempt(1, &sse(&[&content("partial")]), 1, "disconnected\n");
        f.attempt(2, &good(), 0, "kept on final attempt\n");
        let result = f.run(
            f.command()
                .current_dir(&f.work)
                .args(["ask", "./brief.md", "./answer.txt"])
                .env("NYX_RECONNECT_ATTEMPTS", "+٠_١"),
            0,
            TWICE,
        );
        assert_eq!(result.stdout, b"NYX_RESULT status=COMPLETE reason=COMPLETE pool=big-pool task=task-0001 model=chatgpt-pro attempts=2 reconnects=1 broker_error=- status_file=answer.txt.status.json\n");
        assert_eq!(
            result.stderr,
            format!("{START}nyx: broker reconnect 1/1: pool big-pool\n").as_bytes()
        );
        artifacts(
            &f,
            complete(Path::new(""), 2, 1),
            &good(),
            "kept on final attempt\n",
            Some("Hello, world."),
        );
    }

    #[test]
    fn test_pools_output_and_tie() {
        let f = Nyx::new();
        f.listing(
            r#"{"pools":[
            {"slug":"one","is_active":true,"online_workers":1180591620717411303424},
            {"slug":"two","is_active":true,"online_workers":1180591620717411303424},
            {"slug":"idle","is_active":false,"online_workers":0}]}"#,
        );
        let result = f.run(f.command().current_dir(&f.work).arg("pools"), 0, LIST);
        assert_eq!(
            result.stdout,
            concat!(
                "pool                             active  online chosen\n",
                "one                              True    1180591620717411303424 yes\n",
                "two                              True    1180591620717411303424 no\n",
                "idle                             False        0 no\n",
                "NYX_POOLS chosen=one\n",
            )
            .as_bytes()
        );
        assert!(result.stderr.is_empty());
        assert_eq!(f.files(), ["brief.md"]);
    }

    #[test]
    fn test_failed_ask_artifacts_and_footer() {
        let f = Nyx::new();
        let stream = sse(&[
            r#"{"error": {"message": "worker busy", "code": {"type": "queue", "fallback": [null, false]}}}"#,
        ]);
        f.attempt(1, &stream, 0, "carrier stderr\n");
        let result = f.run(f.ask().current_dir(&f.work), 1, ONCE);
        let expected = json!({
            "schema_version": 1, "status": "NOT_COMPLETE", "reason_code": "BROKER_ERROR",
            "pool": "big-pool", "carrier_exit": 0, "task_id": null, "model": null,
            "broker_error": {"message":"worker busy","code":{"type":"queue","fallback":[null,false]}},
            "brief_ref": f.brief, "request_ref": f.work.join("answer.txt.request.json"),
            "stream_ref": f.work.join("answer.txt.stream"), "stderr_ref": f.work.join("answer.txt.stderr"),
            "reconnect_limit": 0, "attempts": 1, "reconnects": 0
        });
        let footer = format!(
            "NYX_RESULT status=NOT_COMPLETE reason=BROKER_ERROR pool=big-pool task=- model=- attempts=1 reconnects=0 broker_error={{\"type\": \"queue\", \"fallback\": [null, false]}} status_file={}.status.json\n",
            f.out.display()
        );
        assert_eq!(result.stdout, footer.as_bytes());
        assert_eq!(result.stderr, START.as_bytes());
        artifacts(&f, expected, &stream, "carrier stderr\n", None);
    }

    #[test]
    fn test_empty_complete_answer_has_a_file() {
        let f = Nyx::new();
        let stream = sse(&[STOP, DONE]);
        f.attempt(1, &stream, 0, "");
        let result = f.run(f.ask().current_dir(&f.work), 0, ONCE);
        let footer = format!(
            "NYX_RESULT status=COMPLETE reason=COMPLETE pool=big-pool task=task-0001 model=chatgpt-pro attempts=1 reconnects=0 broker_error=- status_file={}.status.json\n",
            f.out.display()
        );
        assert_eq!(result.stdout, footer.as_bytes());
        assert_eq!(result.stderr, START.as_bytes());
        artifacts(&f, complete(&f.work, 1, 0), &stream, "", Some(""));
    }
}
