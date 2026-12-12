use serde_json::json;
use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::tempdir;

const FLIGHT: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";

fn run(
    scratch: &Path,
    rows: &str,
    name: &str,
    tree: &Path,
    cap: &str,
    since: &str,
) -> (i32, String, String) {
    let program = std::env::var_os("SEAT_GATE_UNDER_TEST")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_trureturing-seat-gate").into());
    let mut proc = Command::new(program)
        .args([name, tree.to_str().unwrap(), cap, since])
        .env("OP_SCRATCH", scratch)
        .env("OP_NAME_PREFIX", "test-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    proc.stdin
        .take()
        .unwrap()
        .write_all(rows.as_bytes())
        .unwrap();
    let result = proc.wait_with_output().unwrap();
    (
        result.status.code().unwrap(),
        String::from_utf8(result.stdout).unwrap(),
        String::from_utf8(result.stderr).unwrap(),
    )
}

#[test]
fn process_snapshot_and_resource_limits() {
    let tmp = tempdir().unwrap();
    let tree = tmp.path().join("project lane");
    let link = tmp.path().join("alias");
    fs::create_dir(&tree).unwrap();
    symlink(&tree, &link).unwrap();
    let runner = format!(
        "20 1 /bin/bash /repo/run-codex-worker.sh --flight-id {FLIGHT} --work-target '{}' --stage review\n",
        tree.display()
    );
    let duplicate = format!("{runner}{}", runner.replacen("20 ", "21 ", 1));
    let probe = |rows: &str, target: &Path, cap: &str| {
        run(tmp.path(), rows, "test-review-one", target, cap, "0")
    };
    assert_eq!(
        probe(&duplicate, &link, "1"),
        (1, "worktree-busy\n".into(), String::new())
    );
    assert_eq!(
        probe(&duplicate, tmp.path(), "1"),
        (1, "seat-cap\n".into(), String::new())
    );
    assert_eq!(
        probe(&duplicate, tmp.path(), "184467440737095516160"),
        (0, "seats=1 prio=0\n".into(), String::new())
    );
    assert_eq!(
        probe("bad ps row\n", tmp.path(), "2"),
        (
            16,
            String::new(),
            "PIPELINE_DATA_ERROR no readable process rows\n".into()
        )
    );
    assert_eq!(
        probe(&format!("30 1 bash -c {runner}"), &link, "1"),
        (0, "seats=0 prio=0\n".into(), String::new())
    );
}

#[test]
fn running_registered_and_unregistered_waiters() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().join("waiters");
    fs::create_dir(&dir).unwrap();
    let file = dir.join("waiting.json");
    fs::write(
        &file,
        json!({"name":"test-review-next","flight":FLIGHT,"worktree":"/other","pid":45}).to_string(),
    )
    .unwrap();
    let pending = "45 1 bash /repo/seat-wait.sh test-review-next /brief /other review 0\n";
    let future = "184467440737095516160";
    let probe =
        |rows: &str, since: &str| run(tmp.path(), rows, "test-probe", tmp.path(), "4", since);
    let refused = (
        1,
        "higher-priority=test-review-next\n".into(),
        String::new(),
    );
    assert_eq!(probe(pending, future), refused);
    assert_eq!(
        probe(pending, "0"),
        (0, "seats=0 prio=2\n".into(), String::new())
    );
    assert_eq!(
        probe("1 0 init\n", future),
        (0, "seats=0 prio=2\n".into(), String::new())
    );
    fs::remove_file(&file).unwrap();
    fs::write(
        tmp.path().join("flights.txt"),
        format!("test-review-next {FLIGHT}\n"),
    )
    .unwrap();
    assert_eq!(probe(pending, future), refused);
    let active = format!(
        "{pending}60 1 /bin/bash run-codex-worker.sh --flight-id {FLIGHT} --work-target /active\n"
    );
    assert_eq!(
        probe(&active, future),
        (0, "seats=1 prio=2\n".into(), String::new())
    );
    fs::write(file.clone(), "broken").unwrap();
    assert_eq!(
        probe(pending, future),
        (
            16,
            String::new(),
            format!(
                "PIPELINE_DATA_ERROR invalid waiter record {}\n",
                file.display()
            )
        )
    );
}
