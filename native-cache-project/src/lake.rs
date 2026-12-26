//! The external facts are the two actual Lake runs and freshly read files.
use crate::policy;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read},
    os::unix::process::{CommandExt, ExitStatusExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

const GUARD: Duration = Duration::from_secs(180);
const LIMIT: usize = 1024 * 1024;
#[derive(Debug)]
pub enum Failure {
    Failed(String),
    Guard(String),
}
impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Self::Failed(e.to_string())
    }
}

// Compare physical locations only for containment and ancestor cycles.
// Sibling aliases contribute independent logical paths to the assertion.
fn inside(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let physical = path.canonicalize()?;
    if !physical.starts_with(root) {
        return Err(io::Error::other("Lake output leaves the fixture"));
    }
    Ok(physical)
}

fn files(root: &Path, dir: &str, suffix: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![(root.join(dir), Vec::new())];
    while let Some((directory, mut ancestors)) = pending.pop() {
        let physical = inside(root, &directory)?;
        if ancestors.contains(&physical) {
            return Err(io::Error::other("cycle in Lake output directories"));
        }
        ancestors.push(physical);
        for item in fs::read_dir(directory)? {
            let file = item?;
            let kind = file.file_type()?;
            let path = file.path();
            let nested = if kind.is_symlink() {
                match fs::metadata(&path) {
                    Ok(target) => target.is_dir(),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => false,
                    Err(e) => return Err(e),
                }
            } else {
                kind.is_dir()
            };
            if nested {
                pending.push((path, ancestors.clone()));
            } else if (kind.is_file() || kind.is_symlink())
                && file
                    .file_name()
                    .as_encoded_bytes()
                    .ends_with(suffix.as_bytes())
            {
                // Include dangling links. Keep the entry path so each read
                // follows it anew and setup removal unlinks only the entry.
                found.push(path);
            }
        }
    }
    Ok(found)
}

fn digest(root: &Path, path: &Path) -> io::Result<[u8; 32]> {
    let current = inside(root, path)?;
    Ok(Sha256::digest(fs::read(current)?).into())
}

pub fn run(checkout: &Path) -> Result<(), Failure> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let pin = checkout.join("lean-toolchain");
    let text =
        fs::read_to_string(&pin).map_err(|e| Failure::Failed(format!("{}: {e}", pin.display())))?;
    let toolchain = text.trim_start_matches('\u{feff}').trim();
    fs::write(root.join("lean-toolchain"), format!("{toolchain}\n"))?;
    fs::write(
        root.join("lakefile.toml"),
        "name = \"cacheFixture\"\ndefaultTargets = [\"Fixture\"]\n[[lean_lib]]\nname = \"Fixture\"",
    )?;
    fs::create_dir(root.join("Fixture"))?;
    fs::write(
        root.join("Fixture/Dependency.lean"),
        "def fixtureValue : Nat := 3\n",
    )?;
    fs::write(
        root.join("Fixture.lean"),
        "import Fixture.Dependency\ntheorem fixture_result : fixtureValue = 3 := rfl\n",
    )?;
    build(root, toolchain, false)?;
    let fixture = root.canonicalize()?;
    let modules = files(&fixture, ".lake/build/lib", ".olean")?;
    if modules.len() != 2 {
        return Err(Failure::Failed(format!(
            "expected 2 compiled modules, found {}",
            modules.len()
        )));
    }
    let a = digest(&fixture, &modules[0])?;
    let b = digest(&fixture, &modules[1])?;
    let setup = files(&fixture, ".lake/build/ir", ".setup.json")?;
    if !policy::can_remove(modules.len(), setup.len()) {
        return Err(Failure::Failed(format!(
            "expected 2 setup files, found {}",
            setup.len()
        )));
    }
    for path in setup {
        // File.Delete also succeeds if a sibling alias already removed it.
        if let Err(e) = fs::remove_file(path)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
    }
    build(root, toolchain, true)?;
    let now_a = digest(&fixture, &modules[0])?;
    let now_b = digest(&fixture, &modules[1])?;
    if !policy::reused(&a, &now_a, &b, &now_b) {
        return Err(Failure::Failed(
            "compiled module changed during lake build --no-build".into(),
        ));
    }
    dir.close()?;
    Ok(())
}

fn build(root: &Path, pin: &str, reuse: bool) -> Result<(), Failure> {
    let mut args = vec!["run", pin, "lake", "build"];
    if reuse {
        args.push("--no-build");
    }
    let mut command = Command::new("elan");
    command
        .current_dir(root)
        .args(&args)
        .env("GITHUB_EVENT_NAME", "")
        .env("CANDIDATE_SHA", "")
        .env("CI_WORKFLOW_INPUTS", "null")
        .env_remove("STRATALINT_CACHE_WRITES");
    let mut streams = [Vec::new(), Vec::new()];
    let Capture {
        pid,
        status,
        result,
        drained_after_exit,
    } = capture(&mut command, GUARD, &mut streams)?;
    let expired = result
        .as_ref()
        .is_err_and(|e| e.kind() == io::ErrorKind::TimedOut);
    let phase = if result.is_ok() || drained_after_exit {
        "output-drain"
    } else {
        "child-exit"
    };
    let [out, err] = streams.map(|b| {
        String::from_utf8_lossy(&b)
            .trim_start_matches('\u{feff}')
            .to_owned()
    });
    if let Some(dir) = env::var_os("JUDGE_SEED_EVIDENCE").filter(|p| !p.is_empty()) {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir)?;
        let stem = format!("process-{pid}-{}", uuid::Uuid::new_v4().simple());
        let code = status.code().or_else(|| status.signal().map(|s| s + 128));
        let record = serde_json::json!({
            "executable": "elan",
            "arguments": args,
            "working_directory": root,
            "phase": phase,
            "guard_expired": expired,
            "child_exit": code
        });
        fs::write(dir.join(format!("{stem}.json")), record.to_string())?;
        fs::write(dir.join(format!("{stem}.stdout.log")), &out)?;
        fs::write(dir.join(format!("{stem}.stderr.log")), &err)?;
    }
    if expired {
        return Err(Failure::Guard(format!(
            "infrastructure-hang-guard expired for shared build fixture: elan {}; phase={phase}\nstdout:\n{out}\nstderr:\n{err}",
            args.join(" ")
        )));
    }
    result?;
    if !status.success() {
        return Err(Failure::Failed(out + &err));
    }
    Ok(())
}

struct Capture {
    pid: u32,
    status: ExitStatus,
    result: io::Result<()>,
    drained_after_exit: bool,
}

// Ownership of the group lasts until both pipes settle. Avoid reaping its
// leader while a descendant may still hold a writer on either pipe.
fn capture(
    command: &mut Command,
    budget: Duration,
    streams: &mut [Vec<u8>; 2],
) -> io::Result<Capture> {
    let mut child = command
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + budget;
    let result = drain(&mut child, deadline, streams);
    // Do not reap on timeout until after group cleanup.
    let drained_after_exit = result.is_err()
        && waitid(
            WaitId::Pid(Pid::from_child(&child)),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG,
        )
        .is_ok_and(|s| s.is_some());
    if result.is_err() {
        let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
        let _ = child.kill();
    }
    Ok(Capture {
        pid: child.id(),
        status: child.wait()?,
        result,
        drained_after_exit,
    })
}

fn drain(child: &mut Child, deadline: Instant, streams: &mut [Vec<u8>; 2]) -> io::Result<()> {
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let mut open = [true, true];
    let mut buf = [0u8; 8192];
    while open[0] || open[1] {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::ErrorKind::TimedOut.into());
        };
        let mut fds = Vec::with_capacity(2);
        if open[0] {
            fds.push(PollFd::new(&stdout, PollFlags::IN));
        }
        if open[1] {
            fds.push(PollFd::new(&stderr, PollFlags::IN));
        }
        let timeout = Timespec {
            tv_sec: left.as_secs() as _,
            tv_nsec: left.subsec_nanos().into(),
        };
        match poll(&mut fds, Some(&timeout)) {
            Err(rustix::io::Errno::INTR) | Ok(0) => continue,
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        let ready = [
            open[0] && !fds[0].revents().is_empty(),
            open[1] && !fds[usize::from(open[0])].revents().is_empty(),
        ];
        for i in 0..2 {
            if !ready[i] {
                continue;
            }
            let read = if i == 0 {
                stdout.read(&mut buf)
            } else {
                stderr.read(&mut buf)
            };
            let n = match read {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => other?,
            };
            if streams[i].len() + n > LIMIT {
                return Err(io::Error::other(format!(
                    "process output exceeded {LIMIT} bytes"
                )));
            }
            streams[i].extend_from_slice(&buf[..n]);
            open[i] = n != 0;
        }
    }
    while child.try_wait()?.is_none() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::ErrorKind::TimedOut.into());
        };
        std::thread::sleep(left.min(Duration::from_millis(5)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guard_kills_and_reaps() {
        if env::var_os("NATIVE_CACHE_TEST_SLEEP").is_some() {
            std::thread::sleep(Duration::from_secs(10));
            return;
        }
        let mut cmd = Command::new(env::current_exe().unwrap());
        cmd.args(["--exact", "lake::tests::guard_kills_and_reaps"])
            .env("NATIVE_CACHE_TEST_SLEEP", "1");
        let Capture {
            pid,
            status,
            result,
            ..
        } = capture(&mut cmd, Duration::from_millis(150), &mut [vec![], vec![]]).unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(status.signal(), Some(9));
        assert_eq!(
            waitid(
                WaitId::Pid(Pid::from_raw(pid as i32).unwrap()),
                WaitIdOptions::EXITED | WaitIdOptions::NOHANG
            )
            .unwrap_err(),
            rustix::io::Errno::CHILD
        );
    }
}
