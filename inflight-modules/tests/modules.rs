use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("inflight-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn git(repo: &Path, args: &[&str]) -> String {
    let r = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8(r.stdout).unwrap().trim().to_owned()
}
fn reader(repo: &Path, archive: Option<&Path>, dest: Option<&str>) -> Output {
    let mut cmd = match archive {
        Some(script) => {
            let mut cmd = Command::new("bash");
            cmd.arg(script);
            cmd
        }
        None => Command::new(env!("CARGO_BIN_EXE_trureturing-inflight-modules")),
    };
    cmd.arg(repo).args(dest).output().unwrap()
}
fn check(repo: &Path, script: Option<&Path>, expected: &[u8]) {
    let result = reader(repo, script, None);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout, expected);
    let as_file = reader(repo, script, Some("module-list"));
    assert!(
        as_file.status.success(),
        "{}",
        String::from_utf8_lossy(&as_file.stderr)
    );
    assert!(as_file.stdout.is_empty());
    assert_eq!(fs::read(repo.join("module-list")).unwrap(), expected);
}
#[test]
fn filters_paths_and_combines_overlapping_lanes() {
    let scratch = Scratch::new();
    let repo = &scratch.0;
    git(repo, &["init", "-q"]);
    git(repo, &["config", "user.name", "Test"]);
    git(repo, &["config", "user.email", "test@example.invalid"]);
    git(repo, &["commit", "--allow-empty", "-qm", "root"]);
    git(repo, &["update-ref", "refs/remotes/origin/dev", "HEAD"]);
    check(repo, None, b"");
    for path in [
        "D5/one/A.lean",
        "D5/two/A.lean",
        "D5/two/B.lean",
        "D5/two/C.olean",
        "D5/two/F.lean.txt",
        "Reg/Z.lean",
    ] {
        let full = repo.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, b"-- source").unwrap();
    }
    git(repo, &["add", "D5", "Reg"]);
    git(repo, &["commit", "-qm", "two modules"]);
    git(
        repo,
        &["update-ref", "refs/remotes/origin/lane/math/one", "HEAD"],
    );
    git(
        repo,
        &["update-ref", "refs/remotes/origin/lane/math/two", "HEAD"],
    );
    check(repo, None, b"A\nB\n");
    assert!(!reader(&repo.join("absent"), None, None).status.success());
    assert!(!reader(repo, None, Some("absent/module-list"))
        .status
        .success());
}

#[test]
#[ignore = "requires the original mathematical PR checkout and the released Tools script"]
fn dispatch_original_math_lane() {
    let graph = PathBuf::from(env::var_os("RESEARCH_GRAPH").unwrap());
    let script = PathBuf::from(env::var_os("ORIGINAL_INFLIGHT").unwrap());
    let scratch = Scratch::new();
    git(&scratch.0, &["init", "--bare", "-q"]);
    let objects = git(
        &graph,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ],
    );
    fs::write(
        scratch.0.join("objects/info/alternates"),
        format!("{objects}\n"),
    )
    .unwrap();
    let shallow = PathBuf::from(git(
        &graph,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "shallow",
        ],
    ));
    if shallow.is_file() {
        fs::copy(shallow, scratch.0.join("shallow")).unwrap();
    }
    let head = "bbc9021cef590f52d24cd4577c331d0a69e5c760";
    let base = "3959a5bf91edbef455504ca6710cb38a3d9f478b";
    assert_eq!(git(&scratch.0, &["rev-parse", &format!("{head}^")]), base);
    git(&scratch.0, &["update-ref", "refs/remotes/origin/dev", base]);
    let branch = "refs/remotes/origin/lane/math/op-a077864-v2";
    for (state, expected) in [
        ("before", b"".as_slice()),
        (
            "in-flight",
            b"TrinomialOddDiagonalRationalSeries\n".as_slice(),
        ),
        ("after", b"".as_slice()),
    ] {
        match state {
            "in-flight" => {
                git(&scratch.0, &["update-ref", branch, head]);
            }
            "after" => {
                git(&scratch.0, &["update-ref", "-d", branch, head]);
            }
            _ => {}
        }
        check(&scratch.0, Some(&script), expected);
        check(&scratch.0, None, expected);
    }
}
