use std::fs;
use std::process::{Command, Output};

fn command(tmp: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_trureturing-operator-await"))
        .env("TMPDIR", tmp)
        .env("AWAIT_DEADLINE", "0")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn ready_records_can_describe_a_failed_job_and_another_attempt_must_stay_pending() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let log = root.join("old Make log");
    fs::write(&log, "unrelated EXIT=0\nEXIT=2\n").unwrap();
    let make = command(root, &["make", log.to_str().unwrap()]);
    assert_eq!(make.status.code(), Some(0));
    assert!(make.stdout.ends_with(b"\nEXIT=2\n"));
    let seat = root.join("consensus-rnd/sshx/flight/attempt-2");
    fs::create_dir_all(&seat).unwrap();
    fs::write(seat.join("result.json"), "{}").unwrap();
    fs::write(
        seat.join("status.json"),
        r#"{"reason_code":"SENTINEL_MISSING"}"#,
    )
    .unwrap();
    let done = command(root, &["seat", "flight", "2"]);
    assert_eq!(done.status.code(), Some(0));
    assert!(
        done.stdout
            .ends_with(b"\"reason_code\":\"SENTINEL_MISSING\"\n")
    );
    assert_eq!(command(root, &["seat", "flight"]).status.code(), Some(124));
    assert_eq!(command(root, &["make"]).status.code(), Some(1));
    assert_eq!(command(root, &["seat"]).status.code(), Some(1));
    assert_eq!(command(root, &["unknown"]).status.code(), Some(2));
}
