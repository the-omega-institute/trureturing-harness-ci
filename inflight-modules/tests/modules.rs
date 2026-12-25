use std::env;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("inflight-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let mock = Path::new(BIN).with_file_name("examples").join("lane-mock");
        for name in ["git", "sort"] {
            symlink(&mock, path.join(name)).unwrap();
        }
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const BIN: &str = env!("CARGO_BIN_EXE_trureturing-inflight-modules");

fn reader(repo: &Path, case: &str, dest: Option<&str>) -> Output {
    Command::new(BIN)
        .env_clear()
        .env("PATH", repo)
        .env("LANE_CASE", case)
        .arg(repo)
        .args(dest)
        .output()
        .unwrap()
}

fn check(repo: &Path, case: &str, expected: &[u8]) {
    for dest in [None, Some("module-list")] {
        let result = reader(repo, case, dest);
        assert!(
            result.status.success(),
            "{case}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(result.stderr.is_empty());
        if let Some(file) = dest {
            assert!(result.stdout.is_empty());
            assert_eq!(fs::read(repo.join(file)).unwrap(), expected);
        } else {
            assert_eq!(result.stdout, expected);
        }
    }
}

#[test]
fn withdrawn_lane_clears_an_existing_destination() {
    let scratch = Scratch::new();
    check(&scratch.0, "empty", b"");
    check(
        &scratch.0,
        "active",
        b"TrinomialOddDiagonalRationalSeries\n",
    );
    check(&scratch.0, "empty", b"");
}

#[test]
fn filters_paths_and_combines_overlapping_lanes() {
    let scratch = Scratch::new();
    check(&scratch.0, "overlap", b"A\nB\n");
}

#[test]
fn rejects_bad_paths_before_querying_git() {
    let scratch = Scratch::new();
    for result in [
        reader(&scratch.0.join("absent"), "unexpected", None),
        reader(&scratch.0, "unexpected", Some("absent/module-list")),
    ] {
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("No such file or directory"));
    }
}

#[test]
fn command_failures_keep_the_first_error_and_do_not_publish_partial_results() {
    let scratch = Scratch::new();
    for (case, command) in [
        ("refs-fail", "git for-each-ref"),
        ("diff-fail", "git diff"),
        ("sort-fail", "sort"),
    ] {
        fs::write(scratch.0.join("module-list"), b"stale").unwrap();
        let result = reader(&scratch.0, case, Some("module-list"));
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert_eq!(String::from_utf8(result.stderr).unwrap(), format!("command failed\ntrureturing-inflight-modules: {command} exited with exit status: 7\n"));
        assert!(fs::read(scratch.0.join("module-list")).unwrap().is_empty());
    }
}
