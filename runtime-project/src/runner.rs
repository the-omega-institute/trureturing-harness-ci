//! Invocation-local startup, concurrent pipe readers and bounded settlement.
use crate::policy::{self, Stop};
use rustix::{
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process, kill_process_group, waitid},
};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    os::{fd::AsFd, unix::process::CommandExt},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

static SIGNAL: OnceLock<Arc<AtomicUsize>> = OnceLock::new();

pub fn listen() -> io::Result<()> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    let state = SIGNAL.get_or_init(Default::default);
    for sig in [SIGINT, SIGTERM] {
        signal_hook::flag::register_usize(sig, state.clone(), sig as usize)?;
    }
    Ok(())
}

fn signalled() -> usize {
    SIGNAL.get().map_or(0, |f| f.load(Ordering::SeqCst))
}
pub fn propagate() {
    let sig = signalled();
    if sig != 0 {
        let _ = signal_hook::low_level::emulate_default_handler(sig as i32);
        std::process::exit(128 + sig as i32);
    }
}

pub const BUDGET: Duration = Duration::from_secs(300);
const TICK: Duration = Duration::from_millis(1);
const DRAIN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Io,
    Memory,
    Startup,
    Reader,
    Limit,
    Cancelled,
    Timeout,
    Skip,
    Assertion,
}

#[derive(Debug, Clone)]
pub struct Fault(Arc<Failure>);
#[derive(Debug)]
pub struct Failure {
    pub kind: Kind,
    pub message: Arc<str>,
    startup: AtomicBool,
    pub cause: Option<Kind>,
}
pub type Result<T> = std::result::Result<T, Fault>;

impl std::ops::Deref for Fault {
    type Target = Failure;
    fn deref(&self) -> &Failure {
        &self.0
    }
}
impl Fault {
    pub fn startup(&self) -> bool {
        self.startup.load(Ordering::Acquire)
    }
    pub fn new(kind: Kind, message: impl Into<Arc<str>>) -> Self {
        Self(Arc::new(Failure {
            kind,
            message: message.into(),
            startup: AtomicBool::new(false),
            cause: None,
        }))
    }
    fn at_start(self) -> Self {
        if policy::startup_tag(true, self.kind == Kind::Memory) {
            self.startup.store(true, Ordering::Release);
        }
        self
    }
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::new(
            if error.kind() == io::ErrorKind::OutOfMemory {
                Kind::Memory
            } else {
                Kind::Io
            },
            error.to_string(),
        )
    }
}
pub fn classify<T>(result: Result<T>, command: &str) -> Result<T> {
    result.map_err(|error| {
        if policy::classify_guard(true, error.kind == Kind::Timeout) {
            Fault::new(
                Kind::Skip,
                format!(
                    "infrastructure-hang-guard expired for {command}: {}",
                    error.message
                ),
            )
        } else {
            error
        }
    })
}

#[derive(Clone, Default)]
pub struct Token(Arc<AtomicBool>);
impl Token {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn requested(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
#[derive(Default, Clone)]
pub struct Drain(Arc<OnceLock<Instant>>);
impl Drain {
    fn arm(&self) {
        self.0.get_or_init(Instant::now);
    }
    pub fn expired(&self) -> bool {
        signalled() != 0 || self.0.get().is_some_and(|t| t.elapsed() >= DRAIN)
    }
    fn check(&self) -> io::Result<()> {
        if self.expired() {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "pipe drain expired",
            ))
        } else {
            Ok(())
        }
    }
}

#[derive(Default)]
struct Entries {
    sequence: usize,
    last: BTreeMap<String, String>,
}
#[derive(Default)]
pub struct Evidence {
    entries: Mutex<Entries>,
    pub cancelled: Token,
}
impl Evidence {
    pub fn record(&self, name: &str, value: impl std::fmt::Display) {
        let mut e = self.entries.lock().unwrap();
        let cancelled = self.cancelled.requested();
        e.sequence += 1;
        let value = format!("{value}#{}(cancel-requested={cancelled})", e.sequence);
        if !cancelled && name.ends_with(".bytes") {
            e.last
                .insert(format!("{name}.before-cancel"), value.clone());
        }
        e.last.insert(name.to_owned(), value);
    }
    pub fn observe<T>(&self, name: &str, result: Result<T>) -> Result<T> {
        match &result {
            Ok(_) => self.record(name, "completed"),
            Err(fault) => self.record(name, format!("threw({:?})", fault.kind)),
        }
        result
    }
    pub fn snapshot(&self, exited: Option<bool>, message: &str) -> String {
        let before = self.cancelled.requested();
        let state = exited.map_or_else(|| "unknown".to_owned(), |x| x.to_string());
        self.record(
            "has-exited.before-cleanup",
            format!("{state}(cancel-before={before})"),
        );
        let e = self.entries.lock().unwrap();
        let mut result = format!(
            "completion observations [record-order-only; unknown=not-observed; snapshot=non-atomic-before-cleanup; exception-site=completion-arbitration; exception-message={message}; token=shared-linked"
        );
        for key in [
            "stdin",
            "stdin.write",
            "stdin.close",
            "stdout.bytes",
            "stdout.eof",
            "stdout.complete",
            "stderr.bytes",
            "stderr.eof",
            "stderr.complete",
            "exit-wait.complete",
            "cancellation.callback",
            "has-exited.before-cleanup",
            "stdout.bytes.before-cancel",
            "stderr.bytes.before-cancel",
        ] {
            result.push_str(&format!(
                "; {key}={}",
                e.last.get(key).map(String::as_str).unwrap_or("unknown")
            ));
        }
        let status = match exited {
            Some(true) => "completed",
            Some(false) => "pending",
            None => "not-created",
        };
        format!("{result}; task-status-sampled-before-cleanup: exit-wait={status}]")
    }
}

// Scope teardown joins every worker. Arm the independent I/O deadline
// before the join even if creating a later worker fails.
struct DrainOnExit<'a>(&'a Drain);
impl Drop for DrainOnExit<'_> {
    fn drop(&mut self) {
        self.0.arm();
    }
}

pub struct Pipe<F> {
    file: F,
    pub drain: Drain,
}
impl<F: AsFd> Pipe<F> {
    fn new(file: F, drain: &Drain) -> io::Result<Self> {
        fcntl_setfl(&file, fcntl_getfl(&file)? | OFlags::NONBLOCK)?;
        Ok(Self {
            file,
            drain: drain.clone(),
        })
    }
    fn retry<T>(&mut self, mut op: impl FnMut(&mut F) -> io::Result<T>) -> io::Result<T> {
        loop {
            self.drain.check()?;
            match op(&mut self.file) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(TICK),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => return other,
            }
        }
    }
}
impl<F: Read + AsFd> Read for Pipe<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.retry(|f| f.read(buf))
    }
}
pub type Stdout = Pipe<std::process::ChildStdout>;
pub type Sink = Arc<Mutex<Vec<u8>>>;

fn limited(
    mut pipe: impl Read,
    limit: usize,
    sink: Option<&Sink>,
    evidence: &Evidence,
    name: &str,
) -> Result<Vec<u8>> {
    let bytes = format!("{name}.bytes");
    evidence.record(&bytes, 0);
    let mut data = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let n = pipe.read(&mut buffer)?;
        if n == 0 {
            evidence.record(&format!("{name}.eof"), "observed");
            return Ok(data);
        }
        evidence.record(&bytes, data.len().saturating_add(n));
        if !policy::fits(data.len(), n, limit) {
            return Err(Fault::new(
                Kind::Limit,
                format!("process output exceeded {limit} bytes"),
            ));
        }
        data.extend_from_slice(&buffer[..n]);
        if let Some(sink) = sink {
            sink.lock().unwrap().extend_from_slice(&buffer[..n]);
        }
    }
}

struct Owner(Child);
impl Owner {
    fn pid(&self) -> Pid {
        Pid::from_child(&self.0)
    }
    // Keep ownership of the process group until streams settle. A reaped
    // group leader would allow its PID to be reused before fault cleanup.
    fn exited(&self) -> io::Result<bool> {
        Ok(waitid(
            WaitId::Pid(self.pid()),
            WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT | WaitIdOptions::EXITED,
        )?
        .is_some())
    }
    fn interrupt(&mut self) -> bool {
        if kill_process(self.pid(), Signal::TERM).is_err() {
            return false;
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            if self.exited().unwrap_or(false) {
                return true;
            }
            thread::sleep(TICK);
        }
        false
    }
    fn settle(&mut self) {
        let _ = kill_process_group(self.pid(), Signal::KILL);
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            self.settle();
        }
    }
}

#[derive(Debug)]
pub struct Output<T> {
    pub code: i32,
    pub stdout: T,
    pub stderr: Vec<u8>,
}

pub struct Request<'a> {
    pub command: &'a str,
    pub args: Vec<Result<&'a str>>,
    pub env: Option<(&'a str, &'a str)>,
    pub input: &'a [u8],
    pub out: Option<Sink>,
    pub err: Option<Sink>,
    pub caller: Token,
    pub budget: Duration,
    pub limit: usize,
    pub interrupt: Option<&'a AtomicBool>,
}
pub type Start<'a> = &'a mut dyn FnMut(&mut Command) -> Result<Option<Child>>;
pub fn launch(cmd: &mut Command) -> Result<Option<Child>> {
    Ok(Some(cmd.spawn()?))
}

impl<'a> Request<'a> {
    pub fn new(command: &'a str, args: &[&'a str]) -> Self {
        Self {
            command,
            args: args.iter().copied().map(Ok).collect(),
            env: None,
            input: &[],
            out: None,
            err: None,
            caller: Token::default(),
            budget: BUDGET,
            limit: 16,
            interrupt: None,
        }
    }
    pub fn buffered(&self, start: Start<'_>) -> Result<Output<Vec<u8>>> {
        self.stream(
            start,
            Ok(|pipe, e: &Evidence| limited(pipe, self.limit, self.out.as_ref(), e, "stdout")),
        )
    }
    pub fn stream<T: Send>(
        &self,
        start: Start<'_>,
        reader: Result<impl FnOnce(Stdout, &Evidence) -> Result<T> + Send>,
    ) -> Result<Output<T>> {
        if self.caller.requested() || signalled() != 0 {
            return Err(Fault::new(Kind::Cancelled, "caller cancellation"));
        }
        let mut cmd = crate::child_command(self.command);
        cmd.current_dir(std::env::temp_dir())
            .process_group(0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if !self.input.is_empty() {
            cmd.stdin(Stdio::piped());
        }
        if let Some((key, value)) = self.env {
            cmd.env_clear().env(key, value);
        }
        for arg in &self.args {
            cmd.arg((*arg).clone()?);
        }
        let child = start(&mut cmd)
            .and_then(|p| {
                p.ok_or_else(|| {
                    Fault::new(Kind::Startup, format!("could not start {}", self.command))
                })
            })
            .map_err(Fault::at_start)?;
        let mut owner = Owner(child);
        let started = Instant::now();
        let reader = reader?;
        let evidence = Evidence::default();
        let drain = Drain::default();
        let stdout = Pipe::new(owner.0.stdout.take().unwrap(), &drain)?;
        let stderr = Pipe::new(owner.0.stderr.take().unwrap(), &drain)?;
        let stdin = owner
            .0
            .stdin
            .take()
            .map(|file| Pipe::new(file, &drain))
            .transpose()?;
        if stdin.is_none() {
            evidence.record("stdin", "not-redirected");
        }
        thread::scope(|scope| {
            let _deadline = DrainOnExit(&drain);
            let mut owner = owner;
            let mut out = Some(thread::Builder::new().spawn_scoped(scope, || {
                evidence.observe("stdout.complete", reader(stdout, &evidence))
            })?);
            let mut err = Some(thread::Builder::new().spawn_scoped(scope, || {
                evidence.observe(
                    "stderr.complete",
                    limited(stderr, self.limit, self.err.as_ref(), &evidence, "stderr"),
                )
            })?);
            let input = stdin
                .map(|mut pipe| {
                    let e = &evidence;
                    thread::Builder::new().spawn_scoped(scope, move || -> io::Result<()> {
                        let mut pending = self.input;
                        let write = std::io::copy(&mut pending, &mut Input(&mut pipe));
                        if let Ok(n) = write {
                            e.record("stdin.write", format!("completed(bytes={n})"));
                        }
                        drop(pipe);
                        e.record("stdin.close", "completed");
                        write.map(|_| ())
                    })
                })
                .transpose()?;
            let (mut output, mut errors) = (None, None);
            let mut exited = false;
            let result = (|| loop {
                if !exited && owner.exited()? {
                    exited = true;
                    evidence.record("exit-wait.complete", "completed");
                }
                let stop = policy::interruption(
                    self.caller.requested() || signalled() != 0,
                    started.elapsed() >= self.budget,
                );
                if stop != Stop::Running {
                    evidence.cancelled.cancel();
                    evidence.record("cancellation.callback", "invoked");
                    let snapshot = evidence.snapshot(Some(exited), "operation cancelled");
                    let mut fault = if stop == Stop::Caller {
                        Fault::new(Kind::Cancelled, snapshot)
                    } else {
                        Fault::new(
                            Kind::Timeout,
                            format!(
                                "{} timed out after {} seconds; {snapshot}",
                                self.command,
                                self.budget.as_secs()
                            ),
                        )
                    };
                    Arc::get_mut(&mut fault.0).unwrap().cause = Some(Kind::Cancelled);
                    return Err(fault);
                }
                if out.as_ref().is_some_and(|h| h.is_finished()) {
                    output = Some(out.take().unwrap().join().unwrap()?);
                }
                if err.as_ref().is_some_and(|h| h.is_finished()) {
                    errors = Some(err.take().unwrap().join().unwrap()?);
                }
                if policy::completed(
                    exited,
                    output.is_some(),
                    errors.is_some(),
                    input.as_ref().is_none_or(|h| h.is_finished()),
                ) {
                    if let Some(writer) = input
                        && let Err(error) = writer.join().unwrap()
                        && !policy::preserve_exit(exited, true)
                    {
                        return Err(error.into());
                    }
                    return Ok(Output {
                        code: owner.0.wait()?.code().unwrap_or(-1),
                        stdout: output.unwrap(),
                        stderr: errors.unwrap(),
                    });
                }
                thread::sleep(TICK);
            })();
            if result.is_err() {
                if let Some(interrupted) = self.interrupt
                    && !exited
                    && signalled() == 0
                {
                    interrupted.store(owner.interrupt(), Ordering::Release);
                }
                owner.settle();
            }
            result
        })
    }
}

struct Input<'a>(&'a mut Pipe<std::process::ChildStdin>);
impl Write for Input<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.retry(|f| f.write(buf))
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.file.flush()
    }
}
