//! Capture each consumer Make dry run in its own process group.
use crate::policy;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{Pid, Signal, kill_process_group},
};
use std::os::unix::process::ExitStatusExt;
use std::{
    fs,
    io::{self, Read},
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const LIMIT: usize = 65536;
const GUARD: Duration = Duration::from_secs(10);

fn dry_run(root: &Path, target: &str) -> Result<String, String> {
    let mut child = Command::new("make")
        .args(["-n", target])
        .current_dir(root)
        .env("TRURETURING_REPOSITORY_CONTRACT_CHECKOUT", root)
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("make -n {target}: {e}"))?;
    let mut streams = [Vec::new(), Vec::new()];
    if let Err(e) = drain(&mut child, Instant::now() + GUARD, &mut streams) {
        let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
        let _ = child.kill();
        child.wait().map_err(|e| e.to_string())?;
        if e.kind() == io::ErrorKind::TimedOut {
            return Err(format!("make timed out after {} seconds", GUARD.as_secs()));
        }
        return Err(e.to_string());
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        let code = status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or_default());
        return Err(format!(
            "make -n {target} exited {code}: {}",
            String::from_utf8_lossy(&streams[1])
        ));
    }
    Ok(String::from_utf8_lossy(&streams[0]).into_owned())
}

fn asset(value: &toml::Value, owner: &str) -> bool {
    let prefix = format!(
        "https://github.com/the-omega-institute/trureturing-harness-{owner}/releases/download/"
    );
    value
        .get("url")
        .and_then(toml::Value::as_str)
        .is_some_and(|url| url.starts_with(&prefix))
        && value
            .get("checksum")
            .and_then(toml::Value::as_str)
            .and_then(|c| c.strip_prefix("sha256:"))
            .is_some_and(|hex| {
                policy::valid_checksum(hex.strip_suffix('\n').unwrap_or(hex).as_bytes())
            })
}

fn issued(document: &toml::Table, tool: &str, owner: &str) -> bool {
    let Some(release) = document
        .get("tools")
        .and_then(|t| t.get(format!("http:{tool}")))
    else {
        return false;
    };
    match release.get("platforms") {
        None => asset(release, owner),
        Some(values) => values
            .as_table()
            .is_some_and(|t| !t.is_empty() && t.values().all(|v| asset(v, owner))),
    }
}

pub fn check(root: &Path, target: &str) -> Result<(), String> {
    let mut pinned = false;
    let (profile, tool, owner, command) = match target {
        "deposit" => {
            let source = fs::read_to_string(root.join("Makefile")).map_err(|e| e.to_string())?;
            pinned = source.contains("trureturing-lean-deposit --packaged ");
            let profile = if !pinned && root.join("Meta/tools-release.json").is_file() {
                "Meta/lean-deposit"
            } else {
                "Meta/lean-deposit-standalone"
            };
            let path = root.display();
            let command = if pinned {
                format!(
                    r#"/bin/sh -c 'CDPATH= cd "$1" && shift && exec /usr/bin/env "$@"' env-in-directory "{path}" trureturing-lean-deposit --packaged "deposit" "$DEPOSIT_BASE" "$DEPOSIT_GID""#
                )
            } else {
                format!(
                    r#"/usr/bin/env -C "{path}" trureturing-lean-deposit "deposit" "$DEPOSIT_BASE" "$DEPOSIT_GID""#
                )
            };
            (Some(profile), "trureturing-lean-deposit", "lean", command)
        }
        "emit" => (
            Some("Meta/scribe-emit"),
            "trureturing-scribe",
            "scribe",
            "trureturing-scribe emit".to_owned(),
        ),
        "scribe-release" => (
            None,
            "trureturing-scribe",
            "scribe",
            "trureturing-scribe release".to_owned(),
        ),
        _ => unreachable!(),
    };
    let output = dry_run(root, target)?;
    let path = profile.map_or_else(
        || ".config/mise/conf.d/scribe.toml".into(),
        |p| format!("{p}/mise.toml"),
    );
    let config = fs::read_to_string(root.join(&path)).map_err(|e| format!("{path}: {e}"))?;
    let document = config
        .strip_prefix('\u{feff}')
        .unwrap_or(&config)
        .parse::<toml::Table>()
        .map_err(|e| format!("{path}: {e}"))?;
    if !issued(&document, tool, owner) {
        return Err(format!("{path}: invalid issued asset for http:{tool}"));
    }
    let invocation =
        profile.map_or_else(|| "mise exec".to_string(), |p| format!("mise -C {p} exec"));
    let selector = if pinned {
        let query =
            format!(r#"mise --quiet config get --file {path} 'tools."http:{tool}".version'"#);
        if !output.contains(&query) {
            return Err(format!("expected {query}"));
        }
        format!(r#""http:{tool}@$version""#)
    } else {
        format!("http:{tool}")
    };
    let expected = format!("{invocation} {selector} -- {command}");
    let aggressive = format!("MISE_ACTIVATE_AGGRESSIVE=1 {expected}");
    if !output.split('\n').any(|line| {
        policy::invocation(
            line.trim().as_bytes(),
            expected.as_bytes(),
            aggressive.as_bytes(),
        )
    }) {
        return Err(format!("make -n {target}: expected {expected}"));
    }
    Ok(())
}

// Adapted from native-cache-project. Keep the leader until both streams close.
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
