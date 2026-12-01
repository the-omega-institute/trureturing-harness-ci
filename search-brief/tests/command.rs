use std::{env, ffi::OsString, fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn executable(path: &Path, script: &str) {
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn renders_both_tracks_and_preserves_output_when_an_issue_read_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let mut paths = vec![bin.clone()];
    paths.extend(env::split_paths(&env::var_os("PATH").unwrap()));
    let path: OsString = env::join_paths(paths).unwrap();
    executable(
        &bin.join("git"),
        r#"#!/bin/sh
case "$*" in
  "fetch -q origin dev") exit 0 ;;
  "rev-parse origin/dev") echo 0123456789abcdef0123456789abcdef01234567 ;;
  *) exit 70 ;;
esac
"#,
    );
    executable(
        &bin.join("gh"),
        r#"#!/bin/sh
test "$1 $2 $3 $4 $5" = 'issue list --state open --search' || exit 70
case "$6" in
  'Preregister in:title') printf '%s\n' '#17 A234567 title' '#9 first title' ;;
  'preregistration in:title')
    if test -n "$FAIL_SECOND"; then exit 7; fi
    printf '%s\n' '#9 duplicate' '#3 2501.01234 title' ;;
  *) exit 70 ;;
esac
"#,
    );
    let output = tmp.path().join("brief.md");
    let command = |seat: &str, track: &str, window: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_trureturing-search-brief"));
        c.current_dir(tmp.path())
            .env("PATH", &path)
            .arg(seat)
            .arg(&output)
            .arg(track)
            .arg(window);
        c
    };
    assert!(
        command("seat", "deep", "")
            .output()
            .unwrap()
            .status
            .success()
    );
    let full = fs::read_to_string(&output).unwrap();
    assert!(full.contains("#17 A234567 title\n#9 first title\n#3 2501.01234 title"));
    assert!(full.contains("0123456789abcdef0123456789abcdef01234567"));
    assert!(
        command("nyxid-oracle:x", "quick", "2601")
            .output()
            .unwrap()
            .status
            .success()
    );
    let quick = fs::read_to_string(&output).unwrap();
    assert!(quick.contains("#17 A234567\n#9 first title\n#3 2501.01234"));
    assert!(quick.contains("January 2026 (arXiv identifiers 2601.*)"));
    assert_eq!(
        command("seat", "deep", "")
            .env("FAIL_SECOND", "1")
            .output()
            .unwrap()
            .status
            .code(),
        Some(7)
    );
    assert_eq!(fs::read_to_string(&output).unwrap(), quick);
}
