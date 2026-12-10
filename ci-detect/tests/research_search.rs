//! Run the same public-command contracts against the Cargo binary and the extracted archive.
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MISE: &str = r#"#!/bin/bash
set -eu
if [[ $1 = --quiet ]]; then
    [[ $3 = "$TEST_MAIN" && $4 = install-into && $5 = http:trureturing-nyx-broker ]]
    mkdir "$6"
    cp -p "$TEST_BIN/broker" "$6/trureturing-nyx-broker"
elif [[ $4 = http:trureturing-search-brief ]]; then
    [[ $2 = "$TEST_TREE" && $3 = exec && $5 = -- && $6 = trureturing-search-brief ]]
    printf '%s %s %s' "$7" "$9" "${10:-}" > "$8"
elif [[ $4 = http:trureturing-scribe-search-sections ]]; then
    [[ $2 = "$TEST_TREE/Meta/search-sections" && $6 = trureturing-scribe && $7 = search-sections ]]
    printf '\n'; cat "$8"; printf '\n'; cat "$9"; printf '\n'
else
    exit 21
fi
"#;
const BROKER: &str = r#"#!/bin/bash
set -eu
[[ $1 = ask && -d "$OP_STATE/gptpro.lock" && $PWD = "$TEST_OUTSIDE" ]]
if [[ -n "${TEST_HOLD:-}" ]]; then
    exec python3 -c 'import socket,sys;s=socket.socket(socket.AF_UNIX);s.connect(sys.argv[1]);s.sendall(b"ready");s.recv(1)' "$TEST_HOLD"
fi
input=$2; result=$3
count=0
if [[ -f "$OP_SCRATCH/count" ]]; then read -r count < "$OP_SCRATCH/count"; fi
echo "$((count+1))" > "$OP_SCRATCH/count"
: > "$result.stream"
if [[ "$TEST_RESULT" = eof-quota && $count = 0 ]]; then
    echo 'unexpected EOF during chunk size line' > "$result.stderr"; echo 'empty EOF'; exit 1
fi
if [[ "$TEST_RESULT" = eof-quota && $count = 1 || "$TEST_RESULT" = quota ]]; then
    echo oracle_quota_exceeded > "$result.stderr"; echo quota; exit 1
fi
cp "$input" "$result"
echo delivered
"#;

fn put(path: &Path, contents: &str, executable: bool) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    if executable {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}
fn git(dir: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    );
}
struct Host {
    _temp: tempfile::TempDir,
    main: PathBuf,
    tree: PathBuf,
    bins: PathBuf,
    outside: PathBuf,
}
impl Host {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let main = root.join("main");
        let tree = root.join("linked checkout");
        let bins = root.join("bin");
        let outside = root.join("outside");
        fs::create_dir(&main).unwrap();
        fs::create_dir(&outside).unwrap();
        git(&main, &["init", "-q", "-b", "dev"]);
        git(
            &main,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=f@invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "fixture",
            ],
        );
        git(
            &main,
            &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()],
        );
        put(
            &main.join(".config/mise/conf.d/nyx-broker.toml"),
            "# frozen broker\n",
            false,
        );
        put(
            &tree.join(".config/mise/conf.d/search-brief.toml"),
            "# frozen renderer\n",
            false,
        );
        put(
            &tree.join("Meta/search-sections/mise.toml"),
            "# frozen sections\n",
            false,
        );
        put(&bins.join("mise"), MISE, true);
        put(&bins.join("broker"), BROKER, true);
        put(&bins.join("gh"), "#!/bin/sh\nexit 79\n", true);
        put(
            &bins.join("ps"),
            "#!/bin/sh\nprintf '%s\\n' \"${TEST_PS:-1 0 init}\"\n",
            true,
        );
        put(
            &bins.join("sleep"),
            "#!/bin/sh\ntest \"$1\" = 600 && test ! -d \"$OP_STATE/gptpro.lock\"\n",
            true,
        );
        Self {
            _temp: temp,
            tree,
            main,
            bins,
            outside,
        }
    }
    fn cmd(&self, id: &str, outcome: &str) -> Command {
        let scratch = self.outside.join(id);
        put(
            &scratch.join("briefs/search-selection-block.md"),
            "selected Ω",
            false,
        );
        put(
            &scratch.join("briefs/search-exclusions-compact.md"),
            "excluded 🦉",
            false,
        );
        let binary = std::env::var_os("SEARCH_OPERATOR_UNDER_TEST")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_trureturing-research-search").into());
        let mut cmd = Command::new(binary);
        let mut paths = vec![self.bins.clone()];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        cmd.current_dir(&self.outside)
            .arg("--repo")
            .arg(&self.tree)
            .args([id, "quick", "2612"])
            .env("OP_SCRATCH", scratch)
            .env("OP_STATE", self.outside.join("state"))
            .env("OP_NAME_PREFIX", "sample-")
            .env("OP_LOCK_ROUNDS", "2")
            .env("OP_POLL_SECONDS", "2")
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("TEST_RESULT", outcome)
            .env("TEST_TREE", &self.tree)
            .env("TEST_MAIN", &self.main)
            .env("TEST_BIN", &self.bins)
            .env("TEST_OUTSIDE", &self.outside)
            .env_remove("OP_SEARCH_SELECTION")
            .env_remove("OP_SEARCH_EXCLUSIONS")
            .env_remove("TEST_HOLD")
            .env_remove("TEST_PS");
        cmd
    }
}
#[test]
fn retries_preserve_each_attempt_and_release_the_lock_before_backoff() {
    let h = Host::new();
    for (id, attempts, code) in [("eof-quota", 3, 0), ("quota", 7, 1)] {
        let out = h.cmd(id, id).output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{:?}", out);
        let scratch = h.outside.join(id);
        assert_eq!(
            fs::read_to_string(scratch.join("count")).unwrap().trim(),
            attempts.to_string()
        );
        let base = format!("gptpro-search-{id}.out");
        let failed = scratch.join("results/failed");
        assert!(failed.join(format!("{base}.stderr.quota1")).is_file());
        if code == 0 {
            assert!(failed.join(format!("{base}.stderr.try1")).is_file());
            assert_eq!(
                fs::read_to_string(scratch.join("results").join(base)).unwrap(),
                format!(
                    "nyxid-oracle:sample-gptpro-search-{id} quick 2612\nselected Ω\nexcluded 🦉\n"
                )
            );
            assert!(out.stdout.ends_with(b"delivered\nNYX_OK\n"));
        } else {
            assert!(failed.join(format!("{base}.stderr.quota6")).is_file());
            assert!(out.stdout.ends_with(b"quota\nNYX_FAIL\n"));
        }
        assert!(!h.outside.join("state/gptpro.lock").exists());
    }
}
#[test]
fn external_busy_request_refuses_without_delivery() {
    let h = Host::new();
    let out = h
        .cmd("busy", "ok")
        .env("TEST_PS", "22 1 python3 /tmp/nyx.py ask brief out")
        .env("OP_LOCK_ROUNDS", "1")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(15));
    assert!(
        out.stdout
            .ends_with(b"PIPELINE_BROKER_BUSY active GPT Pro request\nNYX_FAIL\n")
    );
    assert!(!h.outside.join("busy/count").exists());
}
#[test]
fn a_waiting_operator_observes_release_after_the_owner_is_cancelled() {
    let h = Host::new();
    let sock = h.outside.join("broker.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let mut owner = h
        .cmd("owner", "ok")
        .env("TEST_HOLD", &sock)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let (mut entered, _) = listener.accept().unwrap();
    let mut ready = [0u8; 5];
    entered.read_exact(&mut ready).unwrap();
    assert_eq!(&ready, b"ready");
    let mut queued = h
        .cmd("queued", "ok")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = BufReader::new(queued.stdout.take().unwrap());
    let mut line = String::new();
    pipe.read_line(&mut line).unwrap();
    assert!(line.starts_with("BRIEF_BYTES "));
    assert_eq!(unsafe { libc::kill(owner.id() as i32, libc::SIGTERM) }, 0);
    assert_eq!(owner.wait().unwrap().code(), Some(143));
    assert_eq!(entered.read(&mut [0]).unwrap(), 0);
    let mut tail = String::new();
    pipe.read_to_string(&mut tail).unwrap();
    assert!(queued.wait().unwrap().success(), "{tail}");
    assert!(tail.ends_with("NYX_OK\n"));
    assert!(!h.outside.join("state/gptpro.lock").exists());
}

#[test]
fn drain_resumes_on_a_real_process_exit() {
    let h = Host::new();
    let mut other = Command::new("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = other.id();
    // The real ps slot used by the request classifier points to a process we can finish.
    put(
        &h.bins.join("ps"),
        &format!(
            "#!/bin/sh\nif test ! -e \"$OP_SCRATCH/drained\"; then echo '{pid} 1 python3 /tmp/nyx.py ask brief out'; touch \"$OP_SCRATCH/drained\"; else echo '1 0 init'; fi\n"
        ),
        true,
    );
    let mut job = h.cmd("drain", "ok").stdout(Stdio::piped()).spawn().unwrap();
    let mut stream = BufReader::new(job.stdout.take().unwrap());
    let mut line = String::new();
    stream.read_line(&mut line).unwrap();
    assert!(line.starts_with("BRIEF_BYTES "));
    other.stdin.take().unwrap().flush().unwrap();
    other.wait().unwrap();
    let mut end = String::new();
    stream.read_to_string(&mut end).unwrap();
    assert!(job.wait().unwrap().success(), "{end}");
    assert!(end.ends_with("NYX_OK\n"));
}
