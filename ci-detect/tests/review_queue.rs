use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const ENTRY: &str = "lane quality 01 123";
fn put(p: &Path, text: &str, exec: bool) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
    if exec {
        fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
    }
}
struct Fixture {
    root: tempfile::TempDir,
    repo: PathBuf,
    scratch: PathBuf,
    queue: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let top = root.path().canonicalize().unwrap();
        let repo = top.join("research tree");
        let scratch = top.join("scratch");
        let queue = scratch.join("reviews.txt");
        fs::create_dir(&repo).unwrap();
        for args in [
            vec!["init", "-q", "-b", "dev"],
            vec![
                "-c",
                "user.name=Test",
                "-c",
                "user.email=a@invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "-qm",
                "fixture",
                "--allow-empty",
            ],
        ] {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&repo)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
        put(
            &repo.join(".config/mise/conf.d/nyx-broker.toml"),
            "# installed broker\n",
            false,
        );
        put(
            &scratch.join("briefs/review-lane-quality.md"),
            "quality review",
            false,
        );
        put(
            &scratch.join("briefs/review-lane-tests.md"),
            "tests review",
            false,
        );
        let bin = top.join("bin");
        put(&bin.join("ps"), "#!/bin/sh\necho '1 0 init'\n", true);
        put(
            &bin.join("mise"),
            r#"#!/bin/sh
set -e
test "$1" = --quiet && test "$3" = "$TEST_REPO" && test "$4" = install-into && test "$5" = http:trureturing-nyx-broker
mkdir "$6"
cp -p "$TEST_BIN/broker" "$6/trureturing-nyx-broker"
"#,
            true,
        );
        put(
            &bin.join("broker"),
            r#"#!/bin/sh
set -e
test "$1" = ask && test -d "$OP_STATE/gptpro.lock" && test -d "$OP_SCRATCH/gptpro-queue.lock"
echo "$3" >> "$OP_SCRATCH/requests"
case "$TEST_MODE" in
hold) python3 -c 'import socket,sys;s=socket.socket(socket.AF_UNIX);s.connect(sys.argv[1]);s.sendall(b"H");s.recv(1)' "$TEST_SOCKET" ;;
fail) echo 'review failed'; exit 1 ;;
append) if test ! -f "$OP_SCRATCH/added"; then echo 'lane tests 2 456' >> "$OP_GPTPRO_QUEUE"; touch "$OP_SCRATCH/added"; fi ;;
replace) echo 'lane tests 2 456' > "$OP_GPTPRO_QUEUE" ;;
esac
cp "$2" "$3"
echo 'review finished'
"#,
            true,
        );
        Self {
            root,
            repo,
            scratch,
            queue,
        }
    }
    fn command(&self, mode: &str) -> Command {
        let bin = self.repo.parent().unwrap().join("bin");
        let mut paths = vec![bin.clone()];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        let binary = std::env::var_os("REVIEW_QUEUE_UNDER_TEST")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_trureturing-review-queue").into());
        let mut cmd = Command::new(binary);
        cmd.current_dir(self.root.path())
            .arg("--repo")
            .arg(&self.repo)
            .env("OP_SCRATCH", &self.scratch)
            .env("OP_STATE", self.scratch.join("state"))
            .env("OP_GPTPRO_QUEUE", &self.queue)
            .env_remove("OP_REVIEW_PREPARE")
            .env_remove("OP_NAME_PREFIX")
            .env("OP_LOCK_ROUNDS", "1")
            .env("OP_POLL_SECONDS", "0")
            .env("TEST_MODE", mode)
            .env("TEST_BIN", bin)
            .env("TEST_REPO", &self.repo)
            .env("PATH", std::env::join_paths(paths).unwrap());
        cmd
    }
    fn run(&self, mode: &str) -> Output {
        self.command(mode).output().unwrap()
    }
}
#[test]
fn acknowledge_only_the_successful_record_and_keep_appended_rows() {
    let f = Fixture::new();
    put(&f.queue, &format!("{ENTRY}\n"), false);
    let failed = f.run("fail");
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&f.queue).unwrap(), format!("{ENTRY}\n"));
    let resumed = f.run("append");
    assert!(resumed.status.success(), "{resumed:?}");
    assert_eq!(fs::read(&f.queue).unwrap(), b"");
    assert_eq!(
        fs::read(f.scratch.join("results/review-lane-quality-r01.out")).unwrap(),
        b"quality review"
    );
    assert_eq!(
        fs::read(f.scratch.join("results/review-lane-tests-r2.out")).unwrap(),
        b"tests review"
    );
    let text = String::from_utf8(resumed.stdout).unwrap();
    assert_eq!(text.matches("NYX_SEAT_OK").count(), 2);
    assert!(text.ends_with("QUEUE_EMPTY\n"));
}
#[test]
fn a_replaced_head_after_delivery_is_preserved() {
    let f = Fixture::new();
    put(&f.queue, ENTRY, false);
    let result = f.run("replace");
    assert_eq!(result.status.code(), Some(16));
    assert_eq!(fs::read(&f.queue).unwrap(), b"lane tests 2 456\n");
    assert!(!f.scratch.join("gptpro-queue.lock").exists());
    assert!(!f.scratch.join("state/gptpro.lock").exists());
}
#[test]
fn both_queue_and_broker_contention_preserve_the_head() {
    let f = Fixture::new();
    put(&f.queue, ENTRY, false);
    for lock in [
        f.scratch.join("gptpro-queue.lock"),
        f.scratch.join("state/gptpro.lock"),
    ] {
        fs::create_dir_all(&lock).unwrap();
        let result = f.run("ok");
        assert_eq!(result.status.code(), Some(15));
        assert_eq!(fs::read(&f.queue).unwrap(), ENTRY.as_bytes());
        assert!(lock.exists());
        assert!(!f.scratch.join("requests").exists());
        fs::remove_dir(lock).unwrap();
    }
}

#[test]
fn concurrent_queue_consumers_deliver_the_same_row_once() {
    let f = Fixture::new();
    put(&f.queue, ENTRY, false);
    let socket = f.repo.parent().unwrap().join("owner.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let owner = f
        .command("hold")
        .env("TEST_SOCKET", &socket)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut held, _) = listener.accept().unwrap();
    held.read_exact(&mut [0]).unwrap();
    let second = f
        .command("ok")
        .env("OP_LOCK_ROUNDS", "2")
        .env("OP_POLL_SECONDS", "3")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    held.write_all(b"G").unwrap();
    assert!(owner.wait_with_output().unwrap().status.success());
    let out = second.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, b"QUEUE_EMPTY\n");
    assert_eq!(
        fs::read_to_string(f.scratch.join("requests"))
            .unwrap()
            .lines()
            .count(),
        1
    );
}
