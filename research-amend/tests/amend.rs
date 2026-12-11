use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn git(repo: &Path, argv: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(repo)
        .args(argv)
        .output()
        .unwrap();
    assert!(result.status.success(), "{:?}", result);
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn exercise(root: &Path, command: &Path, mode: &str, original: bool) -> (i32, Vec<String>, String) {
    fs::create_dir(root).unwrap();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Research author"]);
    git(root, &["config", "user.email", "research@example.invalid"]);
    let make = match mode {
        "first" => "emit:\n\t@false\n",
        "second" => "emit:\n\t@test ! -f .git/first-emit && touch .git/first-emit\n",
        _ => "emit:\n\t@cp prose.cs prose.md\n",
    };
    for (name, data) in [
        ("Makefile", make),
        (
            "subject.lean",
            "theorem example_test : True := True.intro\n",
        ),
        ("prose.cs", "First prose\n"),
        ("prose.md", "First prose\n"),
    ] {
        fs::write(root.join(name), data).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "Deposit"]);
    let before = git(root, &["rev-parse", "HEAD"]);
    if mode == "lean" {
        fs::write(root.join("subject.lean"), "-- changed\n").unwrap();
    } else {
        fs::write(root.join("prose.cs"), "Corrected prose\n").unwrap();
    }
    let output: Output = if original {
        Command::new("bash")
            .arg(command)
            .arg(root)
            .output()
            .unwrap()
    } else {
        Command::new(command).arg(root).output().unwrap()
    };
    let code = output.status.code().unwrap();
    let body = String::from_utf8_lossy(&output.stdout);
    let head = git(root, &["rev-parse", "HEAD"]);
    if mode == "prose" {
        assert_ne!(head, before);
        assert_eq!(
            git(root, &["diff", "--name-only", &before, &head]),
            "prose.cs\nprose.md"
        );
        assert_eq!(git(root, &["show", "HEAD:prose.md"]), "Corrected prose");
        assert_eq!(git(root, &["status", "--porcelain"]), "");
    } else {
        assert_eq!(head, before);
    }
    let lines = body
        .lines()
        .filter(|s| {
            s.contains("_EXIT=")
                || s.starts_with("AMEND_ABORT_")
                || *s == "AMEND_REFUSED_LEAN_CHANGED"
        })
        .map(|s| s.split_whitespace().next().unwrap().to_owned())
        .collect::<Vec<_>>();
    (code, lines, git(root, &["rev-parse", "HEAD^{tree}"]))
}

#[test]
fn compare_original() {
    let new = Path::new(env!("CARGO_BIN_EXE_trureturing-research-amend"));
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let folder =
        std::env::temp_dir().join(format!("research amend {} {unique}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    for (mode, expected_code) in [("lean", 6), ("first", 5), ("second", 5), ("prose", 0)] {
        let selected = exercise(&folder.join(format!("{mode}-selected")), new, mode, false);
        assert_eq!(selected.0, expected_code);
        if let Some(original) = std::env::var_os("RESEARCH_AMEND_ORIGINAL") {
            let reference = exercise(
                &folder.join(format!("{mode}-original")),
                Path::new(&original),
                mode,
                true,
            );
            assert_eq!(selected, reference, "{mode}");
        }
    }
    fs::remove_dir_all(folder).unwrap();
}
