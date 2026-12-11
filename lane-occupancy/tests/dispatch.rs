use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("dispatch-{}-{}", std::process::id(), stamp));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Seat(Child);

impl Drop for Seat {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn invoke(cwd: &Path, original: Option<&OsStr>, args: &[&OsStr]) -> Output {
    let mut command = match original {
        Some(script) => {
            let mut bash = Command::new("bash");
            bash.arg(script);
            bash
        }
        None => Command::new(env!("CARGO_BIN_EXE_trureturing-lane-occupancy")),
    };
    command.current_dir(cwd).args(args).output().unwrap()
}

fn check(cwd: &Path, original: Option<&OsStr>, args: &[&OsStr], code: i32) -> Output {
    let selected = invoke(cwd, None, args);
    assert_eq!(selected.status.code(), Some(code), "{selected:?}");
    if let Some(script) = original {
        let before = invoke(cwd, Some(script), args);
        assert_eq!(before.status.code(), selected.status.code(), "{before:?}");
        assert_eq!(selected.stdout, before.stdout);
        assert_eq!(selected.stderr, before.stderr);
    }
    selected
}

#[test]
fn free_and_invalid_paths() {
    let scratch = Scratch::new();
    assert!(check(&scratch.0, None, &[], 64)
        .stderr
        .starts_with(b"LANE_FREE_USAGE:"));
    assert_eq!(
        check(&scratch.0, None, &[OsStr::new("missing")], 65).stderr,
        b"LANE_FREE_BAD_LANE=missing\n"
    );
    let free = check(&scratch.0, None, &[scratch.0.as_os_str()], 0);
    assert!(free.stdout.starts_with(b"LANE_FREE lane=") && free.stderr.is_empty());
}

#[test]
#[ignore = "runs with the original operator and the official Codex executable"]
fn dispatch_and_release_a_real_seat() {
    let script = env::var_os("ORIGINAL_LANE_CHECK").unwrap();
    let codex = env::var_os("DISPATCH_CODEX").unwrap();
    let scratch = Scratch::new();
    let lane = scratch.0.join("qualify-lane");
    let sibling = scratch.0.join("qualify-lane-2");
    for folder in [&lane, &sibling] {
        fs::create_dir(folder).unwrap();
        assert!(Command::new("git")
            .args(["init", "-q", "-b", "observed-dispatch"])
            .arg(folder)
            .status()
            .unwrap()
            .success());
    }
    symlink(&lane, scratch.0.join("alias")).unwrap();
    check(&scratch.0, Some(&script), &[], 64);
    check(&scratch.0, Some(&script), &[OsStr::new("absent")], 65);
    let free = check(&scratch.0, Some(&script), &[lane.as_os_str()], 0);
    // Holding stdin open keeps the real seat visible without submitting an agent request.
    let mut seat = Seat(
        Command::new(codex)
            .args(["exec", "-C"])
            .arg(&lane)
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    assert!(seat.0.try_wait().unwrap().is_none());
    for arg in [
        lane.as_os_str(),
        OsStr::new("qualify-lane/"),
        OsStr::new("alias"),
    ] {
        let busy = check(&scratch.0, Some(&script), &[arg], 1);
        assert!(
            busy.stdout.starts_with(b"LANE_BUSY lane=")
                && busy.stdout.ends_with(b" branch=observed-dispatch\n")
        );
    }
    check(&scratch.0, Some(&script), &[sibling.as_os_str()], 0);
    drop(seat);
    let released = check(&scratch.0, Some(&script), &[lane.as_os_str()], 0);
    assert_eq!(released.stdout, free.stdout);
}
