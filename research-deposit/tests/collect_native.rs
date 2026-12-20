use std::{fs, process::Command};

#[test]
fn collect_with_unavailable_tools() {
    let dir = std::env::temp_dir().join(format!("collect-native-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let attempt = dir.join("consensus-rnd/sshx/flight/attempt-1");
    let collect = |args: &[&str], expected| {
        let result = Command::new(env!("CARGO_BIN_EXE_trureturing-research-deposit"))
            .arg("--collect-lane")
            .args(args)
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .env("PATH", dir.join("no-tools"))
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(expected));
        (
            String::from_utf8(result.stdout).unwrap(),
            String::from_utf8(result.stderr).unwrap(),
        )
    };
    assert!(collect(&[], 64).1.contains("COLLECT_USAGE"));
    let args = ["flight", "."];
    assert!(collect(&args, 65).1.contains("COLLECT_NO_STATUS"));
    fs::create_dir_all(&attempt).unwrap();
    fs::write(attempt.join("status.json"), "{}").unwrap();
    assert!(collect(&args, 66).1.contains("COLLECT_BAD_WORKTREE"));
    fs::write(dir.join(".git"), "gitdir: unavailable").unwrap();
    assert!(collect(&args, 0).0.contains("=== envelope ABSENT"));
    let path = attempt.join("result.json");
    fs::write(
        &path,
        r#"{"conclusion":{"lane":"sample","pr":{"z":"文😀","a":1}}}"#,
    )
    .unwrap();
    let (output, _) = collect(&args, 0);
    assert!(
        output.contains(
            r#"lane sample branch None base None pr {"z": "\u6587\ud83d\ude00", "a": 1}"#
        ),
        "{output}"
    );
    for invalid in ["{", "{}", r#"{"conclusion":{"atoms":null}}"#] {
        fs::write(&path, invalid).unwrap();
        let (output, error) = collect(&args, 0);
        assert!(error.contains("result.json"), "{error}");
        assert!(!output.contains("ksd:"));
        assert!(output.contains("=== tree"));
        assert!(output.ends_with("=== PR\nCOLLECT_OK\n"));
    }
    fs::remove_dir_all(dir).unwrap();
}
