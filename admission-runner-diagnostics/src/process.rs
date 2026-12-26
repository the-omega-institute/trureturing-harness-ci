//! External commands run in private fixtures. Helpers never receive shell code.
use crate::{api, fixture::SECONDS};
use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, Read, Seek, Write},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{self, Child, Command, ExitStatus, Output},
    thread,
    time::{Duration, Instant},
};

pub fn executable(name: &str) -> io::Result<PathBuf> {
    env::split_paths(&env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()))
        .map(|p| p.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{name} not found")))?
        .canonicalize()
}
pub fn internal(role: &str) -> io::Result<Command> {
    let mut cmd = Command::new(env::current_exe()?);
    cmd.args(["--fixture-process", role])
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("PYTHONPATH");
    Ok(cmd)
}
pub fn wait(child: &mut Child, limit: Duration) -> io::Result<ExitStatus> {
    let end = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= end {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "process handshake deadline expired",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn collect(mut file: File) -> io::Result<Vec<u8>> {
    file.rewind()?;
    let mut buf = vec![];
    file.read_to_end(&mut buf)?;
    Ok(buf)
}

pub fn capture(cmd: &mut Command, limit: Duration, broken: bool) -> io::Result<(u32, Output)> {
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    if broken {
        let (read, write) = io::pipe()?;
        drop(read);
        cmd.stdout(write);
    } else {
        cmd.stdout(stdout.try_clone()?);
    }
    let mut child = cmd.stderr(stderr.try_clone()?).spawn()?;
    let status = wait(&mut child, limit).inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    Ok((
        child.id(),
        Output {
            status,
            stdout: collect(stdout)?,
            stderr: collect(stderr)?,
        },
    ))
}

pub fn gone(pid: u32) -> io::Result<bool> {
    let pid = i32::try_from(pid).map_err(io::Error::other)?;
    if pid <= 1 {
        return Ok(false);
    }
    // SAFETY: signal zero probes an individual PID without delivering a signal.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return Ok(false);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(true)
    } else {
        Err(error)
    }
}

pub fn tracer_double() -> u8 {
    if env::var_os("TRACER_START_FAILURE").is_some() {
        // SAFETY: read-only parent identity. Exit if the API helper times out.
        let owner = unsafe { libc::getppid() };
        let deadline = Instant::now() + SECONDS * 6;
        while Instant::now() < deadline && owner > 1 && unsafe { libc::getppid() } == owner {
            thread::sleep(Duration::from_millis(50));
        }
        return 0;
    }
    let _ = writeln!(io::stdout(), "ptrace denied PRIVATE_ENV");
    23
}

pub fn helper(args: Vec<OsString>) -> io::Result<u8> {
    match args.first().and_then(|s| s.to_str()) {
        Some("echo") if args.len() >= 2 => {
            let argv: Vec<_> = args[2..].iter().map(|s| s.to_string_lossy()).collect();
            writeln!(io::stdout(), "{}", serde_json::json!([process::id(), argv]))?;
            Ok(args[1].to_string_lossy().parse().unwrap_or(125))
        }
        Some("exit") => Ok(7),
        Some(role @ ("api" | "darwin" | "broken-console")) => api::helper(role, &args[1..]),
        #[cfg(target_os = "linux")]
        Some(role) => crate::linux::helper(role, &args[1..]),
        _ => Ok(125),
    }
}
