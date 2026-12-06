use super::{Result, policy, require};
use serde_json::json;
use std::{
    collections::BTreeMap,
    env, fs, io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

type Servers = BTreeMap<String, &'static str>;

fn classify(line: &str) -> Option<(String, &'static str)> {
    let mut fields = line.split_whitespace();
    let pid = fields.next()?;
    let program = fields.next()?;
    let eligible = matches!(program, "dotnet" | "VBCSCompiler" | "MSBuild");
    let (mut compiler, mut msbuild, mut node_mode) = (false, false, false);
    for arg in fields {
        let arg = arg.to_lowercase();
        let basename = Path::new(&arg).file_name().and_then(|n| n.to_str());
        compiler |= matches!(basename, Some("vbcscompiler" | "vbcscompiler.dll"));
        msbuild |= basename == Some("msbuild.dll");
        node_mode |= arg.contains("nodemode:");
    }
    let name = match policy::build_server_class(eligible, compiler, msbuild, node_mode) {
        1 => "VBCSCompiler",
        2 => "MSBuild",
        _ => return None,
    };
    Some((pid.to_owned(), name))
}

fn snapshot() -> Result<Servers> {
    let uid = unsafe { libc::getuid() };
    let output = Command::new("ps")
        .args(["-u", &uid.to_string(), "-o", "pid=,comm=,args="])
        .output()?;
    require(
        output.status.success(),
        format!("ps failed: {}", String::from_utf8_lossy(&output.stderr)),
    )?;
    Ok(std::str::from_utf8(&output.stdout)?
        .lines()
        .filter_map(classify)
        .collect())
}

#[cfg(target_os = "linux")]
fn wait_for_exit(servers: &Servers, deadline: Instant) -> Result<()> {
    let mut handles = Vec::new();
    let mut events = Vec::new();
    for pid in servers.keys() {
        let pid: libc::pid_t = pid.parse()?;
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
        if raw < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ESRCH) {
                return Ok(());
            }
            return Err(err.into());
        }
        let handle = unsafe { OwnedFd::from_raw_fd(raw as _) };
        events.push(libc::pollfd {
            fd: handle.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        handles.push(handle);
    }
    let ms = deadline
        .saturating_duration_since(Instant::now())
        .as_millis();
    let count = unsafe { libc::poll(events.as_mut_ptr(), events.len() as _, ms as _) };
    if count < 0 {
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err.into());
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn wait_for_exit(servers: &Servers, deadline: Instant) -> Result<()> {
    let fd = unsafe { libc::kqueue() };
    if fd < 0 {
        return Err(io::Error::last_os_error().into());
    }
    let queue = unsafe { OwnedFd::from_raw_fd(fd) };
    let changes: Vec<libc::kevent> = servers
        .keys()
        .map(|pid| {
            Ok(libc::kevent {
                ident: pid.parse()?,
                filter: libc::EVFILT_PROC,
                flags: libc::EV_ADD | libc::EV_ONESHOT,
                fflags: libc::NOTE_EXIT,
                data: 0,
                udata: std::ptr::null_mut(),
            })
        })
        .collect::<Result<_>>()?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    let timeout = libc::timespec {
        tv_sec: remaining.as_secs() as _,
        tv_nsec: remaining.subsec_nanos() as _,
    };
    let mut event = std::mem::MaybeUninit::<libc::kevent>::uninit();
    let count = unsafe {
        libc::kevent(
            queue.as_raw_fd(),
            changes.as_ptr(),
            changes.len() as _,
            event.as_mut_ptr(),
            1,
            &timeout,
        )
    };
    if count < 0 {
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err.into());
        }
    } else if count > 0 {
        let event = unsafe { event.assume_init() };
        let code = event.data as i32;
        if event.flags & libc::EV_ERROR != 0 && code != libc::ESRCH && code != 0 {
            return Err(io::Error::from_raw_os_error(code).into());
        }
    }
    Ok(())
}

pub(super) fn shutdown(label: &str) -> Result<i32> {
    let before = snapshot()?;
    let start = Instant::now();
    let status = Command::new("dotnet")
        .args(["build-server", "shutdown"])
        .status()?;
    let command_time = start.elapsed();
    let deadline = start + command_time + Duration::from_secs(10);
    let mut after = snapshot()?;
    while !after.is_empty() && Instant::now() < deadline {
        wait_for_exit(&after, deadline)?;
        after = snapshot()?;
    }
    let sdk = status
        .code()
        .unwrap_or_else(|| -status.signal().unwrap_or(1));
    let record = json!({
        "release": label, "controller": env::var("GITHUB_SHA")?, "candidate": env::var("CANDIDATE_SHA")?,
        "command":["dotnet", "build-server", "shutdown"], "exit_code":sdk,
        "command_seconds":command_time.as_secs_f64(), "elapsed_seconds":start.elapsed().as_secs_f64(),
        "before":before, "after":after,
    });
    println!("{record}");
    let path = PathBuf::from(env::var_os("RUNNER_TEMP").ok_or("missing RUNNER_TEMP")?)
        .join("bench")
        .join(format!("build-server-{label}.json"));
    fs::write(path, format!("{record}\n"))?;
    Ok(policy::shutdown_exit(sdk, !after.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classifies_only_supported_server_commands() {
        for (row, name) in [
            (
                "37 dotnet dotnet /sdk/Roslyn/VBCSCompiler.dll",
                Some("VBCSCompiler"),
            ),
            (
                "39 MSBuild dotnet /sdk/MSBuild.DLL /nodeMode:1",
                Some("MSBuild"),
            ),
            ("39 MSBuild dotnet /sdk/MSBuild.DLL", None),
            ("39 MSBuild dotnet /nodeMode:1", None),
            ("41 sh VBCSCompiler /sdk/MSBuild.dll /nodemode:1", None),
            (
                "42 dotnet /s/MSBuild.dll /nodemode:1 /s/VBCSCompiler",
                Some("VBCSCompiler"),
            ),
            ("44 dotnet", None),
            ("", None),
        ] {
            assert_eq!(classify(row).map(|(_, name)| name), name, "{row}");
        }
    }
}
