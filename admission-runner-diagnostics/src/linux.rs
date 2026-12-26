//! Private Linux worker, real business descendants and bounded cleanup.
use crate::{
    fixture::{OPT, Problem, SECONDS, Verdict, WRAPPER, records, require},
    policy, process,
};
use serde_json::Value;
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::{fs::symlink, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

static CANCEL: AtomicBool = AtomicBool::new(false);
static SIGNALS: AtomicUsize = AtomicUsize::new(0);
extern "C" fn notify(number: i32) {
    if number == libc::SIGTERM {
        CANCEL.store(true, Ordering::SeqCst);
    } else {
        SIGNALS.fetch_add(1, Ordering::SeqCst);
    }
}
fn listen() -> io::Result<()> {
    for number in [libc::SIGTERM, libc::SIGUSR1] {
        // SAFETY: the handler uses only lock-free atomics and has C signal ABI.
        if unsafe { libc::signal(number, notify as *const () as libc::sighandler_t) }
            == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn send(pid: u32, signal: i32) -> io::Result<()> {
    let pid = i32::try_from(pid).map_err(io::Error::other)?;
    if pid <= 1 {
        return Err(io::Error::other("invalid child PID"));
    }
    // SAFETY: all callers use a live Child handle in this process.
    if unsafe { libc::kill(pid, signal) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
fn mark(dir: &Path, name: &str) -> io::Result<()> {
    File::create(dir.join(name))?;
    Ok(())
}
fn until(mut done: impl FnMut() -> io::Result<bool>) -> io::Result<()> {
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        if done()? {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "process handshake deadline expired",
    ))
}
fn read_pid(dir: &Path, name: &str) -> io::Result<u32> {
    fs::read_to_string(dir.join(name))?
        .trim()
        .parse()
        .map_err(io::Error::other)
}
fn business(dir: &Path) -> io::Result<u8> {
    listen()?;
    let mut child = process::internal("grandchild")?.arg(dir).spawn()?;
    let run = (|| {
        fs::write(dir.join("grandchild-pid"), child.id().to_string())?;
        until(|| dir.join("grandchild-ready").try_exists())?;
        mark(dir, "business-ready")?;
        until(|| Ok(CANCEL.load(Ordering::SeqCst) || dir.join("release").try_exists()?))
    })();
    if child.try_wait()?.is_none() {
        let _ = send(child.id(), libc::SIGTERM);
    }
    process::wait(&mut child, Duration::from_secs(3)).inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    mark(dir, "grandchild-joined")?;
    run?;
    Ok(if CANCEL.load(Ordering::SeqCst) { 19 } else { 7 })
}

fn worker(dir: &Path, privileged: bool, python: &OsString) -> io::Result<u8> {
    listen()?;
    // SAFETY: PR_SET_NAME copies this NUL-terminated literal. Restrict the
    // non-dumpable case before launching any subject child.
    if unsafe { libc::prctl(libc::PR_SET_NAME, c"Runner.Worker".as_ptr(), 0, 0, 0) } != 0
        || (privileged && unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0)
    {
        return Err(io::Error::last_os_error());
    }
    let mut child = process::internal("launch")?
        .arg(dir)
        .arg(python)
        .stdin(Stdio::piped())
        .spawn()?;
    // SAFETY: only this subprocess and its descendants can observe the
    // fixture worker. The launch pipe keeps it from racing consent.
    if !privileged
        && unsafe { libc::prctl(libc::PR_SET_PTRACER, child.id() as libc::c_ulong, 0, 0, 0) } != 0
    {
        let e = io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    child.stdin.take().unwrap().write_all(b"1")?;
    // The worker signals its own unreaped child. No PID from a subject
    // record or a writable file is ever used as a signal destination.
    let mut forwarded = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if !forwarded && dir.join("cancel").exists() {
            send(child.id(), libc::SIGTERM)?;
            forwarded = true;
        }
        thread::sleep(Duration::from_millis(10));
    };
    let mut log = format!("{}\n", libc::SIGUSR1).repeat(SIGNALS.load(Ordering::SeqCst));
    if CANCEL.load(Ordering::SeqCst) {
        log.push_str("TERM\n");
    }
    fs::write(dir.join("worker-signals"), log)?;
    Ok(status.code().unwrap_or(125) as u8)
}

pub fn helper(role: &str, args: &[OsString]) -> io::Result<u8> {
    let Some(root) = args.first() else {
        return Ok(125);
    };
    let dir = Path::new(root);
    match role {
        "worker" if args.len() == 3 => worker(dir, args[1] == "sudo", &args[2]),
        "launch" if args.len() == 2 => {
            let mut token = [0];
            io::stdin().read_exact(&mut token)?;
            Err(Command::new(&args[1])
                .arg("-B")
                .arg(env::current_dir()?.join(WRAPPER))
                .arg("--")
                .arg(env::current_exe()?)
                .args(["--fixture-process", "business"])
                .arg(dir)
                .env(OPT, "true")
                .env("PATH", dir)
                .exec())
        }
        "business" => business(dir),
        "grandchild" => {
            listen()?;
            mark(dir, "grandchild-ready")?;
            let end = Instant::now() + Duration::from_secs(60);
            while !CANCEL.load(Ordering::SeqCst) && Instant::now() < end {
                thread::sleep(Duration::from_millis(10));
            }
            Ok(0)
        }
        _ => Ok(125),
    }
}

pub fn observe(dir: &Path, privileged: bool) -> Verdict {
    // A runner may supply an unprivileged boundary. Never enable a set-id tool.
    if privileged {
        use std::os::unix::fs::PermissionsExt;
        let tool = process::executable("sudo")
            .map_err(|_| Problem::Fail("Linux CI must exercise sudo fallback"))?;
        require(
            tool.metadata()?.permissions().mode() & 0o6000 == 0,
            "privilege gain is disabled for the Linux worker",
        )?;
        symlink(tool, dir.join("sudo"))?;
    }
    let strace = process::executable("strace")
        .map_err(|_| Problem::Fail("Linux CI must exercise real strace"))?;
    symlink(strace, dir.join("strace"))?;
    let log = File::create(dir.join("console"))?;
    let mut cmd = process::internal("worker")?;
    cmd.arg(dir)
        .arg(if privileged { "sudo" } else { "direct" })
        .arg(process::executable("python3")?)
        .stdout(log.try_clone()?)
        .stderr(log);
    // SAFETY: setsid is async-signal-safe and operates only on the child.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut child = cmd.spawn()?;
    let result = observe_child(dir, privileged, &mut child);
    if child.try_wait()?.is_none() {
        let _ = mark(dir, "release");
        if process::wait(&mut child, SECONDS).is_err() {
            // SAFETY: the unreaped child owns this new session and group.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            child.wait()?;
        }
    }
    result
}

fn observe_child(dir: &Path, privileged: bool, child: &mut Child) -> Verdict {
    let log = dir.join("console");
    let worker = child.id();
    let handshake = |result: io::Result<()>| match result {
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            Err(Problem::Fail("process handshake deadline expired"))
        }
        other => other.map_err(Problem::from),
    };
    handshake(until(|| dir.join("business-ready").try_exists()))?;
    handshake(until(|| {
        Ok(records(&fs::read(&log)?)?
            .iter()
            .any(|r| r["kind"] == "attached"))
    }))?;
    let sender = std::process::id().to_string();
    send(worker, libc::SIGUSR1)?;
    handshake(until(|| {
        Ok(records(&fs::read(&log)?)?
            .iter()
            .any(|r| r["kind"] == "signal" && r["si_pid"] == sender))
    }))?;
    let grandchild = read_pid(dir, "grandchild-pid")?;
    mark(dir, if privileged { "release" } else { "cancel" })?;
    let code = process::wait(child, SECONDS)?.code().unwrap_or(-1);
    let text = fs::read(&log)?;
    let signals = fs::read_to_string(dir.join("worker-signals"))?;
    let joined = dir.join("grandchild-joined").try_exists()?;
    require(
        policy::business(
            !privileged,
            code,
            policy::contains(&text, br#""sampler_alive": false"#),
            policy::contains(&text, br#""reader_alive": false"#),
            joined,
            process::gone(grandchild)?,
            signals.lines().eq([libc::SIGUSR1.to_string()]),
        ),
        "business or observer shutdown",
    )?;
    verify_joins(&records(&text)?, worker, privileged, process::gone)
}

pub fn verify_joins(
    rows: &[Value],
    worker: u32,
    privileged: bool,
    gone: impl Fn(u32) -> io::Result<bool>,
) -> Verdict {
    let mut count = 0;
    let mut stopped = false;
    let mut memory = false;
    for row in rows {
        if row["kind"] == "memory" && row.get("MemAvailable_kb").is_some() {
            memory = true;
        }
        if row["kind"] != "tracer_joined" {
            continue;
        }
        count += 1;
        let pids = row["stopped_tracer_pids"]
            .as_array()
            .ok_or_else(|| io::Error::other("missing stopped tracer PIDs"))?;
        stopped |= !pids.is_empty();
        for pid in std::iter::once(&row["pid"]).chain(pids) {
            let pid = serde_json::from_value(pid.clone())?;
            require(
                policy::reaped(worker, pid, gone(pid)?),
                "tracer still running or worker targeted",
            )?;
        }
    }
    require(
        policy::detached(privileged, count, stopped, memory),
        "missing tracer join, privileged stop or memory record",
    )
}
