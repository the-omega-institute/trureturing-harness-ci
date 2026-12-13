use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

#[test]
fn direct_ids_and_search_return_the_registration_scanners_json() {
    let work = std::env::temp_dir().join(format!("oeis-scan-{}", std::process::id()));
    fs::create_dir_all(&work).unwrap();
    let curl = work.join("curl");
    fs::write(
        &curl,
        r#"#!/bin/sh
case "$*" in
  *q=id:A034448*) cat "$OEIS_RESPONSE";;
  *q=id:A000000*) exit 22;;
  *start=0*) printf '%s\n' '%I A034448' '%I A034448';;
  *) exit 0;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/A034448.txt");
    let path = format!("{}:{}", work.display(), std::env::var("PATH").unwrap());
    let run = |args: &[&str]| -> Output {
        Command::new(env!("CARGO_BIN_EXE_trureturing-prereg-readings"))
            .arg("scan")
            .args(args)
            .env("PATH", &path)
            .env("OEIS_RESPONSE", &sample)
            .output()
            .unwrap()
    };
    let direct = run(&["--ids", "A034448"]);
    assert!(direct.status.success());
    let records: serde_json::Value = serde_json::from_slice(&direct.stdout).unwrap();
    let rows = records.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["a"], "A034448");
    assert!(!rows[0]["conjectures"].as_array().unwrap().is_empty());
    let searched = run(&["conjecture", "2"]);
    assert!(searched.status.success());
    assert_eq!(searched.stdout, direct.stdout);
    let empty = run(&["--ids", ""]);
    assert!(empty.status.success());
    assert_eq!(empty.stdout, b"[]\n");
    let failure = run(&["--ids", "A034448,A000000"]);
    assert_eq!(failure.status.code(), Some(1));
    assert!(failure.stdout.is_empty());
    assert!(
        String::from_utf8(failure.stderr)
            .unwrap()
            .contains("FETCH_FAILED")
    );
    let selftest = run(&["--selftest"]);
    assert!(selftest.status.success());
    assert!(
        String::from_utf8(selftest.stdout)
            .unwrap()
            .contains("SELFTEST cases=4 failed=0")
    );
    fs::remove_dir_all(work).unwrap();
}
