use super::*;
use std::fs::OpenOptions;
use tempfile::tempdir;

#[test]
fn kernel_reports_appends_replacements_and_late_attempt_directories() {
    let scratch = tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap();
    let log = root.join("make output");
    fs::write(&log, b"EXIT=0\nworking\n").unwrap();
    let input = Input::Make { log: log.clone() };
    for replace in [false, true] {
        let (_watcher, events, _) = subscribe(&log).unwrap();
        if replace {
            let new = root.join("publish");
            fs::write(&new, b"message EXIT=8\nEXIT=old\nEXIT=2").unwrap();
            fs::rename(new, &log).unwrap();
        } else {
            OpenOptions::new()
                .append(true)
                .open(&log)
                .unwrap()
                .write_all(b"EXIT=2\n")
                .unwrap();
        }
        assert!(next_change(&events, &log, Instant::now(), Duration::from_secs(8)).unwrap());
        assert_eq!(input.receipt().unwrap().as_deref(), Some(&b"EXIT=2"[..]));
    }
    let attempt = root.join("flight/attempt-2");
    let result = attempt.join("result.json");
    let (_watcher, events, _) = subscribe(&result).unwrap();
    fs::create_dir_all(&attempt).unwrap();
    fs::write(&result, b"{}").unwrap();
    assert!(next_change(&events, &result, Instant::now(), Duration::from_secs(8)).unwrap());
    let seat = Input::Seat {
        flight: "flight".into(),
        attempt: "2".into(),
        result,
    };
    assert_eq!(seat.receipt().unwrap(), Some(Vec::new()));
    fs::write(
        attempt.join("status.json"),
        br#"{"reason_code": "SENTINEL_MISSING"}"#,
    )
    .unwrap();
    assert_eq!(
        seat.receipt().unwrap().unwrap(),
        br#""reason_code": "SENTINEL_MISSING""#
    );
}
