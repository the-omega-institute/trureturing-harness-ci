//! Run the extracted release against the independent Admission Engine.
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const CLEAN: &str = "# clean\n";
const FINDING: &str =
    "name: check\njobs:\n  read:\n    steps:\n      - run: git show HEAD~1:README.md\n";
const SUMMARY: &str = "REAL_SURFACE_RESULT files=2 findings=0\n";

fn scan(code: i32) -> Output {
    let output = Command::new("package/trureturing-judge-surface")
        .args([
            "candidate tree",
            "--engine",
            "managed/StrataLint.Engine.dll",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    output
}

fn clean() {
    let output = scan(0);
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, SUMMARY.as_bytes());
}

fn main() {
    assert_eq!(fs::read_dir("package").unwrap().count(), 2);
    assert_eq!(fs::read_dir("package/bridge").unwrap().count(), 3);
    for member in ["Scan.dll", "Scan.deps.json", "Scan.runtimeconfig.json"] {
        assert!(
            Path::new("package/bridge").join(member).is_file(),
            "{member}"
        );
    }
    let workflows = Path::new("candidate tree/.github/workflows");
    fs::create_dir_all(workflows).unwrap();
    let first = workflows.join("a.yml");
    let last = workflows.join("b.yml");
    fs::write(&first, CLEAN).unwrap();
    fs::write(&last, CLEAN).unwrap();
    for args in [&["init", "-q"][..], &["add", "--", ".github/workflows"]] {
        let status = Command::new("git")
            .current_dir("candidate tree")
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}: {status}");
    }
    fs::write(workflows.join("untracked.yml"), FINDING).unwrap();
    clean();

    // Leave the clean version in the index and edit only the working file.
    fs::write(&first, FINDING).unwrap();
    let rejected = scan(1);
    assert!(rejected.stderr.is_empty(), "{rejected:?}");
    let text = String::from_utf8(rejected.stdout).unwrap();
    let (diagnostic, summary) = text.split_once('\n').expect("missing scan summary");
    assert!(
        diagnostic.starts_with(
            "SL-030 .github/workflows/a.yml: line 5: git show operand 'HEAD~1:README.md'"
        ),
        "{text}"
    );
    assert_eq!(summary, "REAL_SURFACE_RESULT files=2 findings=1\n");
    fs::write(&first, CLEAN).unwrap();
    clean();

    // An interrupted bridge may emit a finding but must never complete the report.
    fs::write(&first, FINDING).unwrap();
    fs::remove_file(&last).unwrap();
    let failed = scan(1);
    assert_eq!(failed.stdout, format!("{diagnostic}\n").as_bytes());
    assert!(
        String::from_utf8_lossy(&failed.stderr).contains("candidate Engine scan failed"),
        "{failed:?}"
    );
    fs::write(&last, CLEAN).unwrap();
    fs::write(&first, CLEAN).unwrap();
    clean();
    println!(
        "Packaged SL-030 scan passed: clean, finding, recovery, interrupted scan and recovery"
    );
}
