//! Each SDK process owns its two pipes, process group and five-minute budget.
use crate::{
    Result,
    policy::{OutputRoute, PathSearch},
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    ffi::OsStr,
    fs::OpenOptions,
    io::{self, Read},
    os::unix::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        io::AsRawFd,
        process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

const LIMIT: usize = 16 * 1024 * 1024;
const BUDGET: Duration = Duration::from_secs(300);
const SIGNAL_INTERVAL: Duration = Duration::from_millis(100);
// After the launcher exits with both pipes closed, an unclassified job
// has lost its opportunity to authorize a proof. Allow only cleanup.
#[cfg(target_os = "linux")]
const LAUNCH_CLEANUP: Duration = Duration::from_secs(1);

// The muxer names a directory trace by executable and PID. A forwarder
// may itself run dotnet first. That other process's trace is not evidence
// for the eventual exec, especially if the forwarder clears its environment.
#[derive(Default)]
struct Launcher {
    pid: u32,
    program: Option<PathBuf>,
    live: Option<PathBuf>,
    forwarding: Forwarding,
    #[cfg(target_os = "linux")]
    first_exec: bool,
    #[cfg(target_os = "linux")]
    watching: bool,
    #[cfg(target_os = "linux")]
    forks: Vec<LaunchChild>,
    #[cfg(target_os = "linux")]
    waiting: bool,
    #[cfg(target_os = "linux")]
    incomplete: bool,
}

// The native host uses these three settings when resolving runtimeconfig.
// Keep absent keys distinct from an unobserved environment.
const ROLL_FORWARD: [&str; 3] = [
    "DOTNET_ROLL_FORWARD",
    "DOTNET_ROLL_FORWARD_ON_NO_CANDIDATE_FX",
    "DOTNET_ROLL_FORWARD_TO_PRERELEASE",
];
type RollForward = [Option<std::ffi::OsString>; ROLL_FORWARD.len()];

// Linux assigns /dev/full character device 1:7. Never reopen an arbitrary
// destination supplied by a forwarder or write into the observed pipes.
#[cfg(target_os = "linux")]
fn full_device(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    metadata.file_type().is_char_device() && metadata.rdev() == libc::makedev(1, 7)
}

#[cfg(target_os = "linux")]
pub fn write_full(bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut device = OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open("/dev/full")?;
    if !full_device(&device.metadata()?) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    device.write_all(bytes)
}

pub fn destination<'a>(
    route: OutputRoute,
    stdout: &'a mut Vec<u8>,
    stderr: &'a mut Vec<u8>,
) -> Option<&'a mut Vec<u8>> {
    match route {
        OutputRoute::Visible => Some(stdout),
        OutputRoute::Stderr => Some(stderr),
        _ => None,
    }
}

pub struct OuterFailure {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Default)]
pub struct Forwarding {
    pub route: OutputRoute,
    pub error_route: OutputRoute,
    settings: Option<RollForward>,
    observed_host: Option<PathBuf>,
    target: Option<u32>,
    cwd: Option<PathBuf>,
    probe_span: Option<std::ops::Range<usize>>,
    pub outer: Option<OuterFailure>,
}

impl Forwarding {
    fn append(&self, output: &mut Output, result: Output) {
        output.status = result.status;
        for (route, bytes) in [
            (self.route, result.stdout),
            (self.error_route, result.stderr),
        ] {
            if let Some(pipe) = destination(route, &mut output.stdout, &mut output.stderr) {
                pipe.extend(bytes);
            }
        }
    }

    // Retain only the first value of each host policy key, as getenv does.
    fn setting(settings: &mut RollForward, entry: &[u8]) {
        if let Some(pos) = entry.iter().position(|&b| b == b'=') {
            for (key, value) in ROLL_FORWARD.iter().zip(settings) {
                if value.is_none() && key.as_bytes() == &entry[..pos] {
                    *value = Some(OsStr::from_bytes(&entry[pos + 1..]).to_owned());
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn roll_forward(pid: u32) -> io::Result<RollForward> {
        use std::io::{BufRead, BufReader};
        let file = std::fs::File::open(format!("/proc/{pid}/environ"))?;
        let mut settings = RollForward::default();
        for entry in BufReader::new(file).split(0) {
            Self::setting(&mut settings, &entry?);
        }
        Ok(settings)
    }

    // A forwarder can print its own inventory and redirect the muxer's stdout.
    #[cfg(target_os = "linux")]
    fn output_route(pid: u32, descriptor: i32, pipes: [i32; 2]) -> io::Result<OutputRoute> {
        use std::os::unix::fs::MetadataExt;
        let dir = PathBuf::from(format!("/proc/{pid}/fd"));
        let target = dir.join(descriptor.to_string());
        // procfs exposes access mode on the link itself. The dynamic
        // loader can temporarily reuse a closed fd 1 for a read-only file.
        match std::fs::symlink_metadata(&target) {
            Ok(link) if link.mode() & 0o200 == 0 => return Ok(OutputRoute::Unwritable),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // An inaccessible descriptor table is not evidence of closure.
                std::fs::read_dir(dir)?;
                return Ok(OutputRoute::Unwritable);
            }
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        let fd = std::fs::metadata(target)?;
        if full_device(&fd) {
            return Ok(OutputRoute::Full);
        }
        let same = |pipe| -> io::Result<bool> {
            let file = std::fs::metadata(format!("/proc/self/fd/{pipe}"))?;
            Ok((fd.dev(), fd.ino()) == (file.dev(), file.ino()))
        };
        Ok(crate::policy::pipe_route(same(pipes[0])?, same(pipes[1])?))
    }

    fn configure(&self, cmd: &mut Command) {
        if let Some(settings) = &self.settings {
            for (key, value) in ROLL_FORWARD.iter().zip(settings) {
                if let Some(value) = value {
                    cmd.env(key, value);
                } else {
                    cmd.env_remove(key);
                }
            }
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn sample(pid: u32, pipes: [i32; 2], host: PathBuf) -> Self {
        // A forwarder can run an unrelated inventory and ignore the request.
        #[cfg(target_os = "linux")]
        if forwarded_probe(pid) != Some(true) {
            return Self::default();
        }
        Self::sample_target(pid, pipes, host)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn sample_target(pid: u32, pipes: [i32; 2], host: PathBuf) -> Self {
        Self {
            route: Self::output_route(pid, 1, pipes).unwrap_or(OutputRoute::Unknown),
            error_route: Self::output_route(pid, 2, pipes).unwrap_or(OutputRoute::Unknown),
            settings: Self::roll_forward(pid).ok(),
            observed_host: Some(host),
            target: Some(pid),
            #[cfg(target_os = "linux")]
            cwd: std::fs::read_link(format!("/proc/{pid}/cwd")).ok(),
            #[cfg(target_os = "macos")]
            cwd: darwin::working_directory(pid),
            probe_span: None,
            outer: None,
        }
    }

    // A failed resolver cannot supply a reference list. Use only the
    // bound target's private trace and captured interval. Leave conflicting
    // or incomplete bytes intact, and never scan the resolver's diagnostics.
    fn retire_traced(&self, output: &mut Output, dir: Option<&Path>, root: &Path, pid: u32) {
        let pid = self.target.unwrap_or(pid);
        let Some(trace) = dir.and_then(|d| host_trace(&d.join(format!("dotnet.{pid}.log")))) else {
            return;
        };
        if observed_root(&trace).as_deref() != Some(root) {
            return;
        }
        let Some(rows) = traced_inventory(&trace) else {
            return;
        };
        let Some(pipe) = destination(self.route, &mut output.stdout, &mut output.stderr) else {
            return;
        };
        let span = self.probe_span.clone().unwrap_or(0..pipe.len());
        let Some(bytes) = pipe.get(span.clone()) else {
            return;
        };
        let copies = inventory_spans(bytes, &rows, 1);
        if let Some(one) = copies.first()
            && crate::policy::retire_copy(
                copies.len(),
                self.probe_span.is_some(),
                one.end == bytes.len(),
            )
        {
            pipe.drain(span.start + one.start..span.start + one.end);
        }
    }

    // A waiting launcher can write on either side of the child.
    // Only the observed interval can contain the child's inventory.
    fn retire_reference(&self, output: &mut Output, inventory: &[u8]) -> bool {
        let Some(pipe) = destination(self.route, &mut output.stdout, &mut output.stderr) else {
            return true;
        };
        let span = self.probe_span.clone().unwrap_or(0..pipe.len());
        let Some(range) = pipe
            .get(span.clone())
            .and_then(|bytes| probe_range(bytes, inventory, self.probe_span.is_some()))
        else {
            return false;
        };
        pipe.drain(span.start + range.start..span.start + range.end);
        true
    }

    fn project_matches(&self, cwd: &Path) -> bool {
        crate::policy::project_bound(
            self.observed_host.is_some(),
            self.cwd.is_some(),
            self.cwd
                .as_ref()
                .is_some_and(|path| cwd.canonicalize().as_ref().ok() == Some(path)),
        )
    }

    // Bind observations to the final muxer. A snapshot of an intermediate
    // image cannot establish the final environment or output route.
    fn bind(&mut self, program: Option<&Path>, root: &Path) -> bool {
        let host = root.join("dotnet");
        if self.observed_host.as_ref() == Some(&host) {
            return self.settings.is_some();
        }
        self.settings = None;
        if self.observed_host.is_none() && program == Some(&host) {
            self.route = OutputRoute::Visible;
            self.error_route = OutputRoute::Stderr;
            return true;
        }
        self.route = OutputRoute::Unknown;
        false
    }
}

#[cfg(target_os = "macos")]
#[path = "darwin.rs"]
mod darwin;

fn host_trace(path: &Path) -> Option<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= LIMIT).then_some(bytes)
}

fn observed_root(trace: &[u8]) -> Option<PathBuf> {
    // The muxer emits this adjacent pair just before hostfxr startup. Do
    // not infer a framework or installation from the list of runtimes.
    let mut lines = trace.split(|&b| b == b'\n').rev();
    while let Some(line) = lines.next() {
        let Some(root) = line
            .strip_prefix(b"Dotnet path: [")
            .and_then(|s| s.strip_suffix(b"]"))
        else {
            continue;
        };
        let host = lines
            .next()?
            .strip_prefix(b"Host path: [")?
            .strip_suffix(b"]")?;
        let root = Path::new(OsStr::from_bytes(root));
        if root.is_absolute() && root.join("dotnet") == Path::new(OsStr::from_bytes(host)) {
            return Some(root.to_owned());
        }
    }
    None
}

// A launcher may wait for one muxer before replacing itself with another.
// Without fork events, a second tagged invocation is still a veto. It
// cannot establish a recipient, its status, or the writer of any bytes.
fn other_request(dir: &Path, pid: u32) -> Option<bool> {
    let ours = format!("dotnet.{pid}.log");
    let tag = probe_tag();
    let mut remaining = LIMIT;
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let name = path.file_name()?.to_str()?;
        if name == ours || !name.starts_with("dotnet.") {
            continue;
        }
        name.strip_prefix("dotnet.")?
            .strip_suffix(".log")?
            .parse::<u32>()
            .ok()?;
        let trace = host_trace(&path)?;
        remaining = remaining.checked_sub(trace.len())?;
        let mut lines = trace.split(|&b| b == b'\n');
        if lines
            .any(|line| line.starts_with(b"--- Invoked dotnet [") && line.ends_with(b" main = {"))
            && lines.next().is_some()
            && lines.next() == Some(b"--list-runtimes".as_slice())
            && lines.next() == Some(tag.as_bytes())
            && lines.next() == Some(b"}".as_slice())
        {
            return Some(true);
        }
    }
    Some(false)
}

// A trace can account for private output even if no observed process
// establishes launch identity. This lookup never selects a library.
fn probe_inventories(dir: &Path) -> Option<(usize, Vec<Vec<u8>>)> {
    let mut reference = None;
    let mut probes = 0;
    let mut remaining = LIMIT;
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let name = path.file_name()?.to_str()?;
        name.strip_prefix("dotnet.")?
            .strip_suffix(".log")?
            .parse::<u32>()
            .ok()?;
        let trace = host_trace(&path)?;
        remaining = remaining.checked_sub(trace.len())?;
        let rows = traced_inventory(&trace)?;
        if let Some(previous) = &reference {
            if previous != &rows {
                return None;
            }
        } else {
            reference = Some(rows);
        }
        probes += 1;
    }
    Some((probes, reference?))
}

// hostfxr traces framework discovery in directory order, then prints
// the complete set in version order. Compare the rows as bytes, without
// opening traced paths or interpreting version numbers.
fn traced_inventory(trace: &[u8]) -> Option<Vec<Vec<u8>>> {
    let shared = observed_root(trace)?.join("shared");
    let mut lines = trace.split(|&b| b == b'\n');
    lines.find(|line| *line == b"Application '--list-runtimes' is not a managed executable.")?;
    let mut current = None;
    let mut rows = Vec::new();
    let mut remaining = LIMIT;
    for line in lines {
        if let Some(path) = line.strip_prefix(b"Gathering FX locations in [") {
            let dir = Path::new(OsStr::from_bytes(path.strip_suffix(b"]")?));
            if dir.parent()? != shared {
                return None;
            }
            current = Some(dir);
        } else if let Some(version) = line.strip_prefix(b"Found FX version [") {
            let dir = current?;
            let name = dir.file_name()?.as_bytes();
            let version = version.strip_suffix(b"]")?;
            let path = dir.as_os_str().as_bytes();
            remaining = remaining.checked_sub(name.len() + version.len() + path.len() + 5)?;
            rows.push([name, b" ", version, b" [", path, b"]\n"].concat());
        }
    }
    rows.sort_unstable();
    (!rows.is_empty()).then_some(rows)
}

fn inventory_spans(bytes: &[u8], rows: &[Vec<u8>], probes: usize) -> Vec<std::ops::Range<usize>> {
    let size: usize = rows.iter().map(Vec::len).sum();
    let mut end = 0;
    let mut consumed = 0;
    bytes
        .split_inclusive(|&b| b == b'\n')
        .filter_map(|line| {
            end += line.len();
            if !line.ends_with(b"]\n") || end - consumed < size {
                return None;
            }
            let start = end - size;
            let block = &bytes[start..end];
            let mut actual: Vec<_> = block
                .split_inclusive(|&b| b == b'\n')
                .take(rows.len() + 1)
                .collect();
            if actual.len() != rows.len() {
                return None;
            }
            actual.sort_unstable();
            if actual != rows {
                return None;
            }
            consumed = end;
            Some(start..end)
        })
        .take(probes + 1)
        .collect()
}

// Other writers may append bytes before the muxer's exit stop. Only
// search inside an observed child's interval, never a direct launcher's
// arbitrary prefix. Require an exact inventory, including row order.
fn probe_range(bytes: &[u8], inventory: &[u8], observed: bool) -> Option<std::ops::Range<usize>> {
    if let Some(start) = crate::policy::visible_prefix(bytes, inventory, false) {
        return Some(start..bytes.len());
    }
    if !observed || inventory.is_empty() {
        return None;
    }
    let mut found = None;
    let mut end = 0;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        end += line.len();
        if line.ends_with(b"]\n")
            && let Some(start) = crate::policy::visible_prefix(&bytes[..end], inventory, false)
        {
            if found.is_some() {
                return None;
            }
            found = Some(start..end);
        }
    }
    found
}

// Equal inventories can share overlapping observation windows. Assign
// one complete copy to each window, starting with the earliest deadline.
// Ambiguous counts or incomplete coverage cannot retire any bytes.
#[cfg(target_os = "linux")]
fn attributable_inventories(
    pipe: &[u8],
    rows: &[Vec<u8>],
    mut windows: Vec<std::ops::Range<usize>>,
) -> Option<Vec<std::ops::Range<usize>>> {
    // A helper can print an identical list between two requests. Count
    // only copies wholly inside a recipient's own window. An overlap can
    // expose the same bytes to multiple recipients, so deduplicate offsets.
    let mut available = std::collections::BTreeSet::new();
    for w in &windows {
        let bytes = pipe.get(w.clone())?;
        for copy in inventory_spans(bytes, rows, windows.len()) {
            available.insert((w.start + copy.start, w.start + copy.end));
            if available.len() > windows.len() {
                return None;
            }
        }
    }
    windows.sort_unstable_by_key(|w| w.end);
    let mut assigned = Vec::new();
    for w in windows {
        let &(a, b) = available.range((w.start, 0)..).next()?;
        if !crate::policy::inventory_contained(w.start, w.end, a, b) {
            return None;
        }
        available.remove(&(a, b));
        assigned.push(a..b);
    }
    Some(assigned)
}

fn reject_probe(output: &mut Output, route: OutputRoute, dir: Option<&Path>) {
    let Some((probes, rows)) = dir.and_then(probe_inventories) else {
        return;
    };
    let out = inventory_spans(&output.stdout, &rows, probes);
    let err = inventory_spans(&output.stderr, &rows, probes);
    // Remove at most the final copy. Preserve earlier lists and binary
    // diagnostics. Missing or conflicting evidence preserves both pipes.
    match crate::policy::inventory_pipe(route, probes, out.len(), err.len()) {
        OutputRoute::Visible => {
            output.stdout.drain(out[probes - 1].clone());
        }
        OutputRoute::Stderr => {
            output.stderr.drain(err[probes - 1].clone());
        }
        _ => {}
    }
}

// An exec forwarder may clear the trace environment. Observe the launcher
// and its traced children. Never take a library directory from stdout.
#[cfg(target_os = "linux")]
fn executable(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(target_os = "macos")]
fn executable(pid: u32) -> Option<PathBuf> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: buf covers the full size passed to proc_pidpath.
    let len = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if len <= 0 {
        return None;
    }
    let path = std::ffi::CStr::from_bytes_until_nul(&buf).ok()?;
    Some(PathBuf::from(OsStr::from_bytes(path.to_bytes())))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn executable(_: u32) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "linux")]
fn live_muxer(pid: u32) -> Option<PathBuf> {
    let path = executable(pid)?;
    let root = path.parent()?;
    (path.file_name()? == "dotnet" && root.is_absolute() && root.join("host/fxr").is_dir())
        .then(|| root.to_owned())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Launcher {
    // A debugger may own exec stops. Bracket each live observation by the
    // same executable and bind it again to the muxer's final root.
    fn sample_live(&mut self, pipes: [i32; 2]) {
        let Some(host) = executable(self.pid) else {
            return;
        };
        if host.file_name().is_none_or(|name| name != "dotnet")
            || self.forwarding.observed_host.as_ref() == Some(&host)
        {
            return;
        }
        // A direct launch inherits the driver's pipe and policy. Never
        // apply a snapshot of the initial forwarder to a different root.
        if self.program.as_ref() == Some(&host) {
            self.live = host
                .parent()
                .filter(|d| d.join("host/fxr").is_dir())
                .map(Path::to_owned);
            self.forwarding = Forwarding::default();
            return;
        }
        let sample = Forwarding::sample(self.pid, pipes, host.clone());
        if executable(self.pid).as_ref() == Some(&host) {
            self.live = host
                .parent()
                .filter(|d| d.join("host/fxr").is_dir())
                .map(Path::to_owned);
            self.forwarding = sample;
        }
    }
}

fn probe_tag() -> String {
    // A single trailing argument is ignored by the pinned .NET 10
    // --list-runtimes parser. Bind a forwarded argv to this invocation
    // without running another command or tagging restore/build.
    format!("proof-{}", std::process::id())
}

#[cfg(target_os = "linux")]
fn forwarded_probe(pid: u32) -> Option<bool> {
    probe_arguments(pid, false)
}

#[cfg(target_os = "linux")]
fn probe_arguments(pid: u32, relay: bool) -> Option<bool> {
    let tag = probe_tag();
    let expected = format!("--list-runtimes\0{tag}\0");
    let args = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let tail = args.splitn(2, |&b| b == 0).nth(1)?;
    // An interpreter receives the script path before the original arguments.
    // Only a non-muxer may carry this prefix. Require a single intact pair.
    let prefix = tail.strip_suffix(expected.as_bytes());
    if tail == expected.as_bytes()
        || (relay
            && prefix.is_some_and(|p| {
                p.ends_with(&[0]) && !p.split(|&b| b == 0).any(|word| word == tag.as_bytes())
            }))
    {
        Some(true)
    } else if tail.split(|&b| b == 0).any(|word| word == tag.as_bytes()) {
        None
    } else {
        Some(false)
    }
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct LaunchChild {
    pid: i32,
    // Index in the append-only job list. A completed PID can be reused.
    parent: Option<usize>,
    relay: bool,
    started: bool,
    done: bool,
    succeeded: bool,
    uncertain: bool,
    start: Option<usize>,
    end: Option<[usize; 2]>,
    forwarding: Forwarding,
}

#[cfg(target_os = "linux")]
impl LaunchChild {
    const EVENTS: libc::c_int =
        libc::PTRACE_O_TRACEEXEC | libc::PTRACE_O_TRACEFORK | libc::PTRACE_O_TRACEVFORK;

    // Only a creation event in this invocation can register a child.
    fn from_fork(pid: i32, parent: Option<usize>) -> io::Result<Self> {
        let mut child: libc::c_ulong = 0;
        // SAFETY: the stopped parent reported a fork or vfork. The kernel
        // writes the PID of its automatically stopped child to this word.
        if unsafe { libc::ptrace(libc::PTRACE_GETEVENTMSG, pid, 0usize, &mut child) } < 0 {
            return Err(io::Error::last_os_error());
        }
        if child == 0 || child > i32::MAX as libc::c_ulong {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            pid: child as i32,
            parent,
            ..Self::default()
        })
    }

    // At exec the muxer has not written yet. At the exit stop its
    // waiting parent has not resumed. Count both drained and queued
    // bytes on the same pipe, without consuming the queued bytes.
    fn positions(pipes: [i32; 2], output: &[Pipe; 2]) -> Option<[usize; 2]> {
        let mut result = [0; 2];
        for (index, value) in result.iter_mut().enumerate() {
            let mut pending: libc::c_int = 0;
            // SAFETY: the pipe is live and FIONREAD writes one integer.
            if unsafe { libc::ioctl(pipes[index], libc::FIONREAD, &mut pending) } < 0 {
                return None;
            }
            *value = output[index]
                .bytes
                .len()
                .checked_add(pending.try_into().ok()?)?;
        }
        Some(result)
    }

    // A dispatcher may itself start the recipient. Its own successful
    // wait cannot replace the recipient's identity or exit status.
    fn poll(
        &mut self,
        pipes: [i32; 2],
        output: &[Pipe; 2],
        index: usize,
        jobs: &mut Vec<Self>,
    ) -> io::Result<()> {
        if self.done {
            return Ok(());
        }
        let mut status = 0;
        // SAFETY: wait for this tracee only. The kernel initializes status
        // on success. The tracee's parent gets its own final notification.
        let result = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG | libc::__WALL) };
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(());
            }
            if error.raw_os_error() == Some(libc::ECHILD) {
                self.done = true;
                self.uncertain = true;
                return Ok(());
            }
            return Err(error);
        }
        if result == 0 {
            return Ok(());
        }
        if !libc::WIFSTOPPED(status) {
            self.done = true;
            self.succeeded = libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
            return Ok(());
        }
        let mut signal = libc::WSTOPSIG(status);
        if !self.started {
            // SAFETY: the first stop is the kernel's automatic attach
            // notification. Retain the launch events and request an exit stop.
            if unsafe {
                libc::ptrace(
                    libc::PTRACE_SETOPTIONS,
                    self.pid,
                    0usize,
                    (Self::EVENTS | libc::PTRACE_O_TRACEEXIT) as usize,
                )
            } < 0
            {
                return Err(io::Error::last_os_error());
            }
            self.started = true;
            if signal == libc::SIGSTOP {
                signal = 0;
            }
        } else if matches!(
            status >> 16,
            libc::PTRACE_EVENT_FORK | libc::PTRACE_EVENT_VFORK
        ) {
            jobs.push(Self::from_fork(self.pid, Some(index))?);
            signal = 0;
        } else if status >> 16 == libc::PTRACE_EVENT_EXEC {
            signal = 0;
            self.forwarding = Forwarding::default();
            let pid = self.pid as u32;
            self.relay = false;
            self.uncertain = if let Some(path) = executable(pid) {
                let muxer = path.file_name().is_some_and(|n| n == "dotnet");
                match probe_arguments(pid, !muxer) {
                    Some(true) if muxer => {
                        self.forwarding = Forwarding::sample_target(pid, pipes, path);
                        false
                    }
                    Some(tagged) => {
                        self.relay = tagged;
                        false
                    }
                    None => true,
                }
            } else {
                true
            };
            let index = usize::from(self.forwarding.route == OutputRoute::Stderr);
            self.start = Self::positions(pipes, output).map(|offsets| offsets[index]);
        } else if status >> 16 == libc::PTRACE_EVENT_EXIT {
            signal = 0;
            self.end = Self::positions(pipes, output);
            let index = usize::from(self.forwarding.route == OutputRoute::Stderr);
            self.forwarding.probe_span = self
                .start
                .zip(self.end)
                .map(|(start, end)| start..end[index]);
        }
        // SAFETY: resume the same child, preserving application signals.
        if unsafe { libc::ptrace(libc::PTRACE_CONT, self.pid, 0usize, signal) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl Launcher {
    fn pending_muxer_exit(&self) -> bool {
        self.forks.iter().any(|child| {
            crate::policy::pending_muxer_exit(
                child.relay || child.forwarding.observed_host.is_some(),
                child.end.is_some(),
                child.done,
            )
        })
    }

    // Fork records precede their descendants. Walk only the ancestry of
    // this recipient. A tagged sibling or a failing relay cannot be used
    // to explain away another possible request.
    fn relays_confirmed(&self, recipient: &LaunchChild) -> bool {
        let mut parent = recipient.parent;
        let mut ancestors = 0;
        let mut relays = 0;
        let mut successful = true;
        for (index, child) in self.forks.iter().enumerate().rev() {
            if child.relay {
                relays += 1;
                successful &= child.done && child.succeeded;
            }
            if Some(index) == parent {
                ancestors += usize::from(child.relay);
                parent = child.parent;
            }
        }
        crate::policy::relays_complete(relays, ancestors, successful)
    }

    fn classified_children(&self) -> bool {
        // A helper's exit stop seals its final image. Relays and recipients
        // also need their terminal statuses before the proof can proceed.
        self.forks.iter().all(|child| {
            crate::policy::launch_child_complete(
                child.relay || child.forwarding.observed_host.is_some(),
                child.uncertain,
                child.end.is_some(),
                child.done,
            )
        })
    }

    // A final exec belongs to the same invocation. Include it even if a
    // preceding job has not yet declared or completed its request.
    fn finish_exec(&mut self, output: &Output) {
        if self.waiting || self.forwarding.observed_host.is_none() {
            return;
        }
        if let Some(span) = &mut self.forwarding.probe_span {
            span.end = if self.forwarding.route == OutputRoute::Stderr {
                output.stderr.len()
            } else {
                output.stdout.len()
            };
        }
        if !self.forks.is_empty() {
            self.forks.push(LaunchChild {
                pid: self.pid as i32,
                done: true,
                succeeded: output.status.success(),
                forwarding: std::mem::take(&mut self.forwarding),
                ..LaunchChild::default()
            });
            self.waiting = true;
        }
    }

    fn waiting_root(
        &mut self,
        cwd: &Path,
        trace_dir: Option<&Path>,
        output: &mut Output,
    ) -> Option<PathBuf> {
        let complete = crate::policy::launch_complete(self.incomplete, self.classified_children());
        let mut requests = self
            .forks
            .iter()
            .enumerate()
            .filter(|(_, child)| child.forwarding.observed_host.is_some());
        let (index, child) = requests.next()?;
        let count = 1 + requests.count();
        let complete = complete && self.relays_confirmed(child);
        let child = &mut self.forks[index];
        let sample = &mut child.forwarding;
        let host = sample.observed_host.as_ref()?;
        let root = host.parent()?.to_owned();
        let trace =
            trace_dir.and_then(|dir| host_trace(&dir.join(format!("dotnet.{}.log", child.pid))));
        let captured = matches!(sample.route, OutputRoute::Visible | OutputRoute::Stderr);
        let identified = (!captured || sample.probe_span.is_some())
            && sample.project_matches(cwd)
            && match trace {
                Some(bytes) => observed_root(&bytes).as_ref() == Some(&root),
                None => root.join("host/fxr").is_dir(),
            };
        if !crate::policy::waiting_muxer(
            count,
            complete,
            identified,
            child.succeeded,
            sample.route,
            sample.error_route,
            sample.settings.is_some(),
        ) {
            return None;
        }
        if !output.status.success() {
            let [out, err] = child.end?;
            if out > output.stdout.len() || err > output.stderr.len() {
                return None;
            }
            sample.outer = Some(OuterFailure {
                code: output.status.code().unwrap_or(2),
                stdout: output.stdout.split_off(out),
                stderr: output.stderr.split_off(err),
            });
        }
        self.forwarding = std::mem::take(sample);
        Some(root)
    }

    // Rejection is final before this call. Retire each confirmed
    // private inventory only on that recipient's pipe and within its own
    // observed interval. Keep untagged helper writes, even identical lists.
    fn reject_children(
        &self,
        output: &mut Output,
        dir: Option<&Path>,
        cwd: &Path,
        resolver: &Path,
        interrupted: &AtomicUsize,
    ) {
        // A dispatcher can wait for the sole recipient, which may print
        // its inventory before failing. Require that recipient's own trace.
        let requests = self
            .forks
            .iter()
            .filter(|c| c.forwarding.observed_host.is_some())
            .count();
        // A trace-free duplicate can still identify one installation,
        // but never one invocation. Only ask that installation for a
        // reference list. Do not initialize a framework or select an SDK.
        let reference = std::cell::OnceCell::new();
        let mut remaining = LIMIT;
        for (route, pipe) in [
            (OutputRoute::Visible, &mut output.stdout),
            (OutputRoute::Stderr, &mut output.stderr),
        ] {
            let mut groups = std::collections::BTreeMap::new();
            for child in &self.forks {
                let sample = &child.forwarding;
                if sample.route != route {
                    continue;
                }
                let (Some(host), Some(span)) = (&sample.observed_host, &sample.probe_span) else {
                    continue;
                };
                let trace =
                    dir.and_then(|d| host_trace(&d.join(format!("dotnet.{}.log", child.pid))));
                if !child.succeeded
                    && (!output.status.success()
                        || requests != 1
                        || !child.done
                        || child.uncertain
                        || trace.is_none())
                {
                    continue;
                }
                let rows = if let Some(trace) = trace {
                    if observed_root(&trace).as_deref() != host.parent() {
                        continue;
                    }
                    traced_inventory(&trace)
                } else {
                    reference
                        .get_or_init(|| self.shared_inventory(cwd, resolver, interrupted))
                        .clone()
                };
                if let Some(rows) = rows {
                    let Some(left) = remaining.checked_sub(rows.iter().map(Vec::len).sum()) else {
                        return;
                    };
                    remaining = left;
                    groups
                        .entry(rows)
                        .or_insert_with(Vec::new)
                        .push(span.clone());
                }
            }
            let mut ranges = Vec::new();
            for (rows, windows) in groups {
                if let Some(spans) = attributable_inventories(pipe, &rows, windows) {
                    ranges.extend(spans);
                }
            }
            ranges.sort_unstable_by_key(|span| span.start);
            let mut end = pipe.len();
            for span in ranges.into_iter().rev() {
                if span.end <= end {
                    end = span.start;
                    pipe.drain(span);
                }
            }
        }
    }

    fn shared_inventory(
        &self,
        cwd: &Path,
        resolver: &Path,
        interrupted: &AtomicUsize,
    ) -> Option<Vec<Vec<u8>>> {
        let cwd = cwd.canonicalize().ok()?;
        let targets: Vec<_> = self
            .forks
            .iter()
            .filter(|c| c.forwarding.observed_host.is_some())
            .collect();
        if targets.len() < 2 || !self.classified_children() {
            return None;
        }
        let first = &targets[0].forwarding;
        let root = first.observed_host.as_ref()?.parent()?;
        if !root.join("host/fxr").is_dir() || first.settings.is_none() {
            return None;
        }
        for child in targets {
            if !child.succeeded
                || child.forwarding.cwd.as_ref() != Some(&cwd)
                || child.forwarding.route == OutputRoute::Unknown
                || child.forwarding.error_route == OutputRoute::Unknown
                || child.forwarding.observed_host != first.observed_host
                || child.forwarding.settings != first.settings
            {
                return None;
            }
        }
        let mut cmd = Command::new(resolver);
        cmd.current_dir(cwd).arg(root).arg("--list-runtimes");
        first.configure(&mut cmd);
        let output = capture(&mut cmd, None, interrupted).ok()?;
        if !output.status.success() || output.stdout.is_empty() || output.stdout.len() > LIMIT {
            return None;
        }
        let mut rows: Vec<_> = output
            .stdout
            .split_inclusive(|&b| b == b'\n')
            .map(<[u8]>::to_vec)
            .collect();
        rows.sort_unstable();
        Some(rows)
    }

    // A native forwarder or script can itself sit beside host/fxr. Observe
    // execs in the launch child through the last image, never in SDK stages.
    fn watch(&mut self, cmd: &mut Command) {
        self.watching = true;
        self.first_exec = true;
        // SAFETY: this no-argument kernel request runs in the child before
        // exec. It cannot attach to any other process.
        unsafe {
            cmd.pre_exec(|| {
                libc::ptrace(libc::PTRACE_TRACEME, 0, 0usize, 0usize);
                Ok(())
            });
        }
    }

    fn observe(&mut self, pipes: [i32; 2], output: &[Pipe; 2]) -> io::Result<()> {
        let mut jobs = Vec::new();
        for (index, child) in self.forks.iter_mut().enumerate() {
            child.poll(pipes, output, index, &mut jobs)?;
        }
        self.forks.extend(jobs);
        // SAFETY: wait for stops only, on our direct child. Do not consume
        // exit events: the pipe loop and group cleanup own the final wait.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                self.pid,
                &mut info,
                libc::WSTOPPED | libc::WNOHANG,
            )
        };
        if result < 0 {
            let error = io::Error::last_os_error();
            if matches!(error.raw_os_error(), Some(libc::ECHILD | libc::EINTR)) {
                return Ok(());
            }
            return Err(error);
        }
        if info.si_code != libc::CLD_TRAPPED {
            if self.first_exec {
                self.sample_live(pipes);
            }
            return Ok(());
        }
        // SAFETY: CLD_TRAPPED initializes the signal/exec event status.
        let status = unsafe { info.si_status() };
        let pid = self.pid as i32;
        let first = self.first_exec && status == libc::SIGTRAP;
        let exec = first || status == (libc::SIGTRAP | (libc::PTRACE_EVENT_EXEC << 8));
        let mut request = libc::PTRACE_CONT;
        let fork = matches!(
            status >> 8,
            libc::PTRACE_EVENT_FORK | libc::PTRACE_EVENT_VFORK
        );
        if fork {
            self.forks.push(LaunchChild::from_fork(pid, None)?);
            self.waiting = true;
        } else if exec {
            // Retain earlier jobs. finish_exec adds this image to their count.
            self.waiting = false;
            self.first_exec = false;
            self.live = live_muxer(self.pid);
            self.forwarding = Forwarding::default();
            // execvp may skip an executable whose interpreter is absent.
            // Only the first successful image can establish a direct launch.
            // Every later exec must supply its own forwarding observations.
            self.program = if first { executable(self.pid) } else { None };
            if !first
                && let Some(path) = executable(self.pid)
                && path.file_name().is_some_and(|name| name == "dotnet")
            {
                self.forwarding = Forwarding::sample(self.pid, pipes, path);
                if self.forwarding.observed_host.is_some() {
                    let index = usize::from(self.forwarding.route == OutputRoute::Stderr);
                    let start = LaunchChild::positions(pipes, output).map(|offsets| offsets[index]);
                    self.forwarding.probe_span = start.map(|n| n..n);
                }
            }
            if first {
                // SAFETY: only the stopped child's exec notifications change.
                if unsafe {
                    libc::ptrace(
                        libc::PTRACE_SETOPTIONS,
                        pid,
                        0usize,
                        LaunchChild::EVENTS as usize,
                    )
                } < 0
                {
                    request = libc::PTRACE_DETACH;
                }
            }
        }
        let signal = if exec || fork { 0 } else { status };
        if request == libc::PTRACE_DETACH {
            self.watching = false;
        }
        // SAFETY: resume the same stopped child, forwarding ordinary signals.
        if unsafe { libc::ptrace(request, pid, 0usize, signal as usize) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

pub struct Launch {
    pub output: Output,
    // The launcher can complete even if a later resolver cannot start.
    // Keep its captured output and status independent of that error.
    pub resolution: Result<Option<PathBuf>>,
    pub forwarding: Forwarding,
}

pub fn launch(cwd: &Path, engine: &Path, interrupted: &AtomicUsize) -> Result<Launch> {
    // A full project need not provide writable temporary storage. The
    // direct child's executable can still establish the target in that case.
    // The muxer treats a missing trace directory as a file name. Place
    // it inside the owned directory so a late open after cleanup cannot
    // create a file in the caller's temporary directory.
    let owner = tempfile::tempdir().ok();
    let trace = owner.as_ref().and_then(|dir| {
        let path = dir.path().join("host");
        std::fs::create_dir(&path).ok().map(|()| path)
    });
    let mut command = Command::new("dotnet");
    command
        .current_dir(cwd)
        .env("ProofEngineAssembly", engine)
        .arg("--list-runtimes");
    command.arg(probe_tag());
    if let Some(dir) = &trace {
        command
            .env("DOTNET_HOST_TRACE", "1")
            .env("DOTNET_HOST_TRACE_VERBOSITY", "4")
            .env("DOTNET_HOST_TRACEFILE", dir);
    }
    let mut launcher = Launcher {
        program: find_program(
            cwd,
            std::env::var_os("PATH").as_deref(),
            PathSearch::Launcher,
        )
        .and_then(|path| path.canonicalize().ok()),
        ..Launcher::default()
    };
    #[cfg(target_os = "linux")]
    launcher.watch(&mut command);
    let mut output = capture_process(&mut command, None, interrupted, Some(&mut launcher))?;
    let trace_dir = trace.as_deref();
    let installation = engine
        .parent()
        .and_then(Path::parent)
        .ok_or("missing admission installation")?;
    let resolver = installation.join("native/resolve-framework");
    #[cfg(target_os = "linux")]
    launcher.finish_exec(&output);
    #[cfg(target_os = "linux")]
    let waiting = launcher.waiting;
    #[cfg(not(target_os = "linux"))]
    let waiting = false;
    #[cfg(target_os = "linux")]
    let child = if waiting {
        launcher.program = None;
        launcher.forwarding = Forwarding::default();
        launcher.waiting_root(cwd, trace_dir, &mut output)
    } else {
        None
    };
    #[cfg(not(target_os = "linux"))]
    let child: Option<PathBuf> = None;
    #[cfg(target_os = "linux")]
    if waiting && child.is_none() && launcher.forks.len() > 1 {
        launcher.reject_children(&mut output, trace_dir, cwd, &resolver, interrupted);
        return Ok(Launch {
            output,
            resolution: Ok(None),
            forwarding: launcher.forwarding,
        });
    }
    if crate::policy::stop_at_launcher(output.status.success(), child.is_some()) {
        return Ok(Launch {
            output,
            resolution: Ok(None),
            forwarding: launcher.forwarding,
        });
    }
    let root = if waiting {
        child
    } else {
        trace_dir
            .and_then(|d| host_trace(&d.join(format!("dotnet.{}.log", launcher.pid))))
            .as_deref()
            .and_then(observed_root)
            .or(launcher.live)
    };
    let mut forwarding = launcher.forwarding;
    if let Some(dir) = &root {
        let settings_known = forwarding.bind(launcher.program.as_deref(), dir);
        if !crate::policy::launch_observed(forwarding.route, settings_known)
            || !crate::policy::launch_observed(forwarding.error_route, settings_known)
        {
            reject_probe(&mut output, forwarding.route, trace_dir);
            forwarding.route = OutputRoute::Unknown;
            return Ok(Launch {
                output,
                resolution: Ok(root),
                forwarding,
            });
        }
        let retire = |output: &mut Output| {
            forwarding.retire_traced(output, trace_dir, dir, launcher.pid);
        };
        if !waiting && trace_dir.is_some_and(|d| other_request(d, launcher.pid) != Some(false)) {
            reject_probe(&mut output, forwarding.route, trace_dir);
            return Ok(Launch {
                output,
                resolution: Ok(None),
                forwarding,
            });
        }
        if !forwarding.project_matches(cwd) {
            retire(&mut output);
            return Ok(Launch {
                output,
                resolution: Ok(None),
                forwarding,
            });
        }
        let resolve = || {
            let mut cmd = Command::new(&resolver);
            cmd.current_dir(cwd).arg(dir);
            forwarding.configure(&mut cmd);
            cmd
        };
        let inventory = capture(resolve().arg("--list-runtimes"), None, interrupted);
        let mut matched = true;
        let result = match inventory {
            Ok(list) if list.status.success() => {
                // This consumes the probe once. A later failure must never
                // run trace-based retirement over the remaining public bytes.
                matched = forwarding.retire_reference(&mut output, &list.stdout);
                capture(&mut resolve(), None, interrupted)
            }
            failure => {
                retire(&mut output);
                failure
            }
        };
        let resolution = result.map(|resolved| {
            forwarding.append(&mut output, resolved);
            if !matched && output.status.success() {
                None
            } else {
                root
            }
        });
        return Ok(Launch {
            output,
            resolution,
            forwarding,
        });
    }
    reject_probe(&mut output, forwarding.route, trace_dir);
    Ok(Launch {
        output,
        resolution: Ok(None),
        forwarding,
    })
}

fn find_program(cwd: &Path, path: Option<&OsStr>, search: PathSearch) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .filter(|dir| crate::policy::search_entry(search, dir.as_os_str().is_empty()))
        .map(|dir| cwd.join(dir).join("dotnet"))
        .find(|file| {
            let Ok(name) = std::ffi::CString::new(file.as_os_str().as_bytes()) else {
                return false;
            };
            // SAFETY: name is a live terminated path.
            file.is_file() && unsafe { libc::access(name.as_ptr(), libc::X_OK) == 0 }
        })
}

fn start_error(program: &OsStr, cwd: &Path, error: &io::Error) -> String {
    let message = error.to_string();
    let detail = message
        .rsplit_once(" (os error ")
        .map_or(message.as_str(), |(s, _)| s);
    format!(
        "An error occurred trying to start process '{}' with working directory '{}'. {detail}",
        program.to_string_lossy(),
        cwd.display()
    )
}

pub fn dotnet(
    cwd: &Path,
    engine: &Path,
    root: &Path,
    forwarding: &Forwarding,
    args: &[&str],
    interrupted: &AtomicUsize,
) -> Result<(i32, String)> {
    let host = root.join("dotnet");
    let local = cwd.join("dotnet");
    let installed = host.is_file();
    let program = match crate::policy::sdk_location(installed, !installed && local.is_file()) {
        crate::policy::SdkLocation::Host => host,
        crate::policy::SdkLocation::Project => local,
        crate::policy::SdkLocation::Search => {
            find_program(cwd, std::env::var_os("PATH").as_deref(), PathSearch::Sdk).ok_or_else(
                || {
                    start_error(
                        OsStr::new("dotnet"),
                        cwd,
                        &io::Error::from_raw_os_error(libc::ENOENT),
                    )
                },
            )?
        }
    };
    let mut cmd = Command::new(program);
    forwarding.configure(&mut cmd);
    cmd.arg0("dotnet")
        .current_dir(cwd)
        .env("ProofEngineAssembly", engine)
        .args(args);
    let result = capture(&mut cmd, Some(BUDGET), interrupted)?;
    let mut text = String::from_utf8_lossy(&result.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&result.stderr));
    let status = result.status;
    Ok((
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        text,
    ))
}

// Probe without reaping. Until cleanup the group leader must retain its PID,
// even if it exited while a descendant still has a pipe open.
fn exited(pid: u32) -> Option<bool> {
    // SAFETY: waitid writes to a valid, zeroed siginfo_t. WNOHANG can return
    // without an event, in which case si_pid is zero. WNOWAIT preserves the child.
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        if libc::waitid(
            libc::P_PID,
            pid,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        ) == 0
        {
            Some(info.si_pid() != 0)
        } else {
            None
        }
    }
}

// The deadline is sampled when an event is recorded. A read can race the
// deadline, so retain the last count seen before cancellation separately.
struct Events<'a> {
    sequence: usize,
    deadline: Option<Instant>,
    interrupted: &'a AtomicUsize,
}

impl Events<'_> {
    fn cancelled(&self) -> bool {
        self.interrupted.load(Ordering::SeqCst) != 0
            || self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
    }
    fn mark(&mut self) -> Mark {
        self.sequence += 1;
        Mark {
            sequence: self.sequence,
            cancelled: self.cancelled(),
        }
    }
}

#[derive(Clone, Copy)]
struct Mark {
    sequence: usize,
    cancelled: bool,
}
impl std::fmt::Display for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}(cancel-requested={})", self.sequence, self.cancelled)
    }
}

struct Pipe {
    bytes: Vec<u8>,
    last: Mark,
    before: Option<(usize, Mark)>,
    eof: Option<(Mark, Mark)>,
}

impl Pipe {
    fn new(events: &mut Events<'_>) -> Self {
        let last = events.mark();
        Self {
            bytes: Vec::new(),
            last,
            before: (!last.cancelled).then_some((0, last)),
            eof: None,
        }
    }
    fn record(&mut self, bytes: &[u8], events: &mut Events<'_>) {
        self.bytes.extend_from_slice(bytes);
        self.last = events.mark();
        if !self.last.cancelled {
            self.before = Some((self.bytes.len(), self.last));
        }
    }
    fn status(&self) -> &'static str {
        if self.eof.is_some() {
            "completed"
        } else {
            "pending"
        }
    }
    fn lower_bound(&self) -> String {
        self.before
            .map_or_else(|| "unknown".into(), |(n, mark)| format!("{n}{mark}"))
    }
    fn describe(&self, name: &str) -> String {
        let (eof, complete) = match self.eof {
            Some((first, last)) => (format!("observed{first}"), format!("completed{last}")),
            None => ("unknown".into(), "unknown".into()),
        };
        format!(
            "{name}.bytes={}{}; {name}.eof={eof}; {name}.complete={complete}",
            self.bytes.len(),
            self.last
        )
    }
}

// Sample before closing pipes, killing the group or waiting for the child.
// The native poll loop has no CLR exception, task or cancellation token.
fn timeout(budget: Duration, pid: u32, output: &[Pipe; 2], events: &mut Events<'_>) -> String {
    let [out, err] = output;
    let reason = io::Error::from(io::ErrorKind::TimedOut);
    let caller = events.interrupted.load(Ordering::SeqCst) != 0;
    let before = events.cancelled();
    let status = exited(pid);
    let observed = events.mark();
    let exit = status.map_or_else(
        || "unknown".into(),
        |v| format!("{v}(cancel-before={before}){observed}"),
    );
    let wait = match status {
        Some(true) => "exited",
        Some(false) => "pending",
        None => "unknown",
    };
    format!(
        "dotnet timed out after {} seconds; completion observations [record-order-only; unknown=not-observed; snapshot=non-atomic-before-cleanup; \
         exception-site=completion-arbitration; runner=native; exception-type={}; exception-message={reason}; token=none; caller-cancel-requested={caller}; \
         stdin=null; stdin.write=unknown; stdin.flush=unknown; stdin.close=unknown; {}; {}; \
         exit-wait.complete=unknown; cancellation.callback=unknown; has-exited.before-cleanup={exit}; \
         stdout.bytes.before-cancel={}; stderr.bytes.before-cancel={}; \
         task-status-sampled-before-cleanup: stdout={}, stderr={}, stdin=null, exit-wait={wait}]",
        budget.as_secs_f64(),
        std::any::type_name_of_val(&reason),
        out.describe("stdout"),
        err.describe("stderr"),
        out.lower_bound(),
        err.lower_bound(),
        out.status(),
        err.status()
    )
}

fn capture(
    cmd: &mut Command,
    budget: Option<Duration>,
    interrupted: &AtomicUsize,
) -> Result<Output> {
    capture_process(cmd, budget, interrupted, None)
}

fn capture_process(
    cmd: &mut Command,
    budget: Option<Duration>,
    interrupted: &AtomicUsize,
    mut launcher: Option<&mut Launcher>,
) -> Result<Output> {
    if interrupted.load(Ordering::SeqCst) != 0 {
        return Err(io::Error::from(io::ErrorKind::Interrupted).into());
    }
    let mut child = cmd
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| -> Box<dyn std::error::Error> {
            match (budget, cmd.get_current_dir()) {
                (Some(_), Some(dir)) => start_error(cmd.get_program(), dir, &error).into(),
                _ => error.into(),
            }
        })?;
    if let Some(slot) = launcher.as_deref_mut() {
        slot.pid = child.id();
        #[cfg(target_os = "linux")]
        if !slot.watching {
            launcher = None;
        }
    }
    let deadline = budget.map(|limit| Instant::now() + limit);
    let mut read = || -> Result<Output> {
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let descriptors = [stdout.as_raw_fd(), stderr.as_raw_fd()];
        let mut poll = [stdout.as_raw_fd(), stderr.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        let pipes: [&mut dyn Read; 2] = [&mut stdout, &mut stderr];
        let mut events = Events {
            sequence: 0,
            deadline,
            interrupted,
        };
        let mut output: [Pipe; 2] = std::array::from_fn(|_| Pipe::new(&mut events));
        let mut buf = [0; 8192];
        #[cfg(target_os = "linux")]
        let mut cleanup = None;
        #[cfg(target_os = "linux")]
        let mut cancelled = false;
        loop {
            if interrupted.load(Ordering::SeqCst) != 0 {
                return Err(io::Error::from(io::ErrorKind::Interrupted).into());
            }
            let left = if let Some((end, limit)) = deadline.zip(budget) {
                let remaining = end.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(timeout(limit, child.id(), &output, &mut events).into());
                }
                remaining
            } else {
                SIGNAL_INTERVAL
            };
            if let Some(slot) = launcher.as_deref_mut() {
                #[cfg(target_os = "linux")]
                {
                    slot.observe(descriptors, &output)?;
                    if !slot.watching {
                        launcher = None;
                    }
                }
                #[cfg(target_os = "macos")]
                slot.sample_live(descriptors);
            }
            // Wait for both EOFs before reaping. This also bounds inherited pipe writers.
            if poll.iter().all(|p| p.fd < 0) {
                // A shell can exit without waiting. The muxer's last writer
                // can close after its exit stop but before waitpid reports
                // the terminal status. Keep polling that same recipient.
                #[cfg(target_os = "linux")]
                if launcher
                    .as_ref()
                    .is_some_and(|slot| slot.pending_muxer_exit())
                {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                // A forwarder can close both streams before exec. Its
                // next notification may be a stop, not the final exit.
                if launcher.is_some() && exited(child.id()) == Some(false) {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                // A dispatcher can release the last pipe while still
                // launching a child. Keep servicing its creation and exit
                // notifications until the owned jobs finish. Never detach
                // with a new child still at its automatic initial stop.
                #[cfg(target_os = "linux")]
                if let Some(slot) = launcher.as_deref_mut()
                    && slot.forks.iter().any(|job| !job.done)
                {
                    slot.incomplete |= !slot.classified_children();
                    let end = cleanup.get_or_insert_with(|| Instant::now() + LAUNCH_CLEANUP);
                    if Instant::now() >= *end {
                        slot.incomplete = true;
                        if cancelled {
                            return Err("unfinished dotnet launcher jobs".into());
                        }
                        // SAFETY: the unreaped leader reserves this private
                        // group. Keep draining its exit notifications and
                        // return the original status and both captured pipes.
                        let result = unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                        if result != 0
                            && io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
                        {
                            return Err(io::Error::last_os_error().into());
                        }
                        cancelled = true;
                        *end = Instant::now() + LAUNCH_CLEANUP;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                if let Some(status) = child.try_wait()? {
                    let [out, err] = output;
                    return Ok(Output {
                        status,
                        stdout: out.bytes,
                        stderr: err.bytes,
                    });
                }
                std::thread::sleep(left.min(Duration::from_millis(10)));
                continue;
            }
            let wait = if launcher.is_some() {
                1
            } else {
                left.min(SIGNAL_INTERVAL).as_millis().max(1) as i32
            };
            // SAFETY: poll owns two initialized entries for the live pipes. A negative fd disables a closed stream.
            let ready = unsafe { libc::poll(poll.as_mut_ptr(), 2, wait) };
            if ready < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err.into());
            }
            for (i, p) in poll.iter_mut().enumerate() {
                if p.revents == 0 || p.fd < 0 {
                    continue;
                }
                let n = match pipes[i].read(&mut buf) {
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.into()),
                };
                if n == 0 {
                    let first = events.mark();
                    p.fd = -1;
                    output[i].eof = Some((first, events.mark()));
                    continue;
                }
                if budget.is_some() && n > LIMIT - output[i].bytes.len() {
                    return Err(format!("process output exceeded {LIMIT} bytes").into());
                }
                output[i].record(&buf[..n], &mut events);
            }
        }
    };
    let result = read();
    if result.is_err() {
        // Keep the leader unreaped until the group has received its signals.
        // Forward a caller's signal before forcing any remaining writers to stop.
        let group = -(child.id() as i32);
        let signal = interrupted.load(Ordering::SeqCst) as i32;
        if signal != 0 {
            // SAFETY: the child leads the private group created by process_group(0).
            if unsafe { libc::kill(group, signal) } == 0 {
                std::thread::sleep(SIGNAL_INTERVAL);
            }
        }
        // SAFETY: the group leader's PID is still reserved.
        let sent = unsafe { libc::kill(group, libc::SIGKILL) };
        if sent != 0 && io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH) {
            child.kill()?;
        }
        child.wait()?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rejected_probe_keeps_ambiguous_or_unrelated_bytes() {
        use crate::policy::inventory_pipe;
        use OutputRoute::{Stderr, Unknown, Visible};
        assert!(inventory_pipe(Unknown, 1, 1, 0) == Visible);
        assert!(inventory_pipe(Unknown, 2, 0, 2) == Stderr);
        for (route, probes, out, err) in [
            (Unknown, 0, 0, 0),
            (Unknown, 1, 1, 1),
            (Unknown, 1, 2, 0),
            (Unknown, 2, 0, 1),
            (Visible, 1, 0, 1),
            (Stderr, 1, 1, 0),
            (OutputRoute::Redirected, 1, 1, 0),
        ] {
            assert!(inventory_pipe(route, probes, out, err) == Unknown);
        }
        let trace = b"Host path: [/sdk/dotnet]\nDotnet path: [/sdk/]\n\
            Application '--list-runtimes' is not a managed executable.\n\
            Gathering FX locations in [/sdk/shared/F]\n\
            Found FX version [10.0.10]\nFound FX version [10.0.9]\n";
        let rows = traced_inventory(trace).unwrap();
        let list = b"F 10.0.9 [/sdk/shared/F]\nF 10.0.10 [/sdk/shared/F]\n";
        let mut bytes = b"before\xff\x00".to_vec();
        let start = bytes.len();
        bytes.extend(list);
        bytes.extend(list);
        bytes.extend(b"after\xfe");
        let spans = inventory_spans(&bytes, &rows, 2);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0], start..start + list.len());
        bytes.drain(spans[1].clone());
        assert_eq!(
            bytes,
            [b"before\xff\x00".as_slice(), list, b"after\xfe"].concat()
        );
        assert!(inventory_spans(&list[1..], &rows, 1).is_empty());
        assert!(traced_inventory(b"Found FX version [10.0.3]\n").is_none());
    }

    #[test]
    fn a_sibling_can_finish_before_the_observed_exit() {
        let list = b"F 10 [/sdk/shared/F]\n";
        let bytes = [b"\xff".as_slice(), list, b"\0diag"].concat();
        assert_eq!(probe_range(&bytes, list, true), Some(1..1 + list.len()));
        assert_eq!(probe_range(&bytes, list, false), None);
        let two = [bytes.as_slice(), list, b"tail"].concat();
        assert_eq!(probe_range(&two, list, true), None);
        #[cfg(target_os = "linux")]
        {
            let rows = [list.to_vec()];
            let both = 0..two.len();
            let first = 1..1 + list.len();
            let last = bytes.len()..bytes.len() + list.len();
            assert_eq!(
                attributable_inventories(&two, &rows, vec![both.clone(), first.clone()]),
                Some(vec![first.clone(), last])
            );
            assert!(attributable_inventories(&two, &rows, vec![both.clone()]).is_none());
            assert!(attributable_inventories(&two, &rows, vec![first, 0..two.len() - 5]).is_none());
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn inventory_outside_a_request_cannot_count_toward_coverage() {
        let row = b"F 10 [/sdk/shared/F]\n";
        let rows = [row.to_vec()];
        let n = row.len();
        let pipe = row.repeat(4);
        let requests = vec![0..n, 3 * n..4 * n];
        assert_eq!(
            attributable_inventories(&pipe, &rows, requests.clone()),
            Some(requests)
        );
        // The middle list crosses the boundary and belongs to neither
        // window, even though their union covers its complete bytes.
        let spans = vec![0..n + 4, n + 2..3 * n];
        assert_eq!(
            attributable_inventories(&pipe, &rows, spans),
            Some(vec![0..n, 2 * n..3 * n])
        );
        assert!(attributable_inventories(&pipe, &rows, vec![0..n, 0..n]).is_none());
    }

    #[test]
    fn only_the_initial_exec_searches_empty_path_components() {
        use std::os::unix::fs::symlink;
        let project = tempfile::tempdir().unwrap();
        let cwd = project.path();
        let local = cwd.join("dotnet");
        let sdk = cwd.join("sdk");
        std::fs::create_dir(&sdk).unwrap();
        let installed = sdk.join("dotnet");
        for file in [&local, &installed] {
            symlink(std::env::current_exe().unwrap(), file).unwrap();
        }
        for (path, launch, secondary) in [
            (":sdk", Some(&local), Some(&installed)),
            ("missing::sdk", Some(&local), Some(&installed)),
            ("missing:", Some(&local), None),
            ("", Some(&local), None),
            (":", Some(&local), None),
            ("sdk:", Some(&installed), Some(&installed)),
            (".:sdk", Some(&local), Some(&local)),
        ] {
            for (search, expected) in [(PathSearch::Launcher, launch), (PathSearch::Sdk, secondary)]
            {
                let actual = find_program(cwd, Some(OsStr::new(path)), search);
                assert_eq!(actual.as_ref(), expected, "{path:?}");
            }
        }
        for search in [PathSearch::Launcher, PathSearch::Sdk] {
            assert!(find_program(cwd, None, search).is_none());
        }
    }

    #[test]
    fn a_known_root_does_not_establish_the_forwarded_pipe_or_policy() {
        let root = Path::new("/sdk");
        let proxy = Path::new("/proxy/dotnet");
        let host = root.join("dotnet");
        for (observed, route, settings) in [
            (host.clone(), OutputRoute::Visible, None),
            (
                host.clone(),
                OutputRoute::Unknown,
                Some(RollForward::default()),
            ),
            (
                proxy.to_owned(),
                OutputRoute::Visible,
                Some(RollForward::default()),
            ),
        ] {
            let mut forwarding = Forwarding {
                observed_host: Some(observed),
                route,
                settings,
                ..Forwarding::default()
            };
            let known = forwarding.bind(Some(proxy), root);
            assert!(!crate::policy::launch_observed(forwarding.route, known));
        }
        let mut direct = Forwarding::default();
        assert!(direct.bind(Some(&host), root));
        assert!(direct.route == OutputRoute::Visible);
    }

    // Invoked only as an isolated pipe writer by the two tests below.
    #[test]
    fn silent_compiler() {
        if env!("CARGO_PKG_NAME") == std::env::var("MOCK_SILENT_COMPILER").unwrap_or_default() {
            std::thread::sleep(Duration::from_secs(8));
        }
    }

    fn silent() -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "capture::tests::silent_compiler"])
            .env("MOCK_SILENT_COMPILER", env!("CARGO_PKG_NAME"));
        cmd
    }

    #[test]
    fn times_out_even_with_both_pipes_open() {
        let err = capture(
            &mut silent(),
            Some(Duration::from_millis(100)),
            &AtomicUsize::new(0),
        )
        .unwrap_err();
        assert!(err.to_string().starts_with("dotnet timed out after "));
        let report = err.to_string();
        assert!(report.contains("snapshot=non-atomic-before-cleanup"));
        assert!(report.contains("has-exited.before-cleanup=false"));
        assert!(report.contains("stdout.eof=unknown"));
        assert!(report.contains("stderr.bytes.before-cancel=0#"));
        assert!(report.contains("exit-wait=pending"));
        assert!(!report.contains("TaskCanceledException"));
    }

    #[test]
    fn late_read_does_not_rewrite_the_last_pre_cancel_count() {
        let signal = AtomicUsize::new(0);
        let mut events = Events {
            sequence: 0,
            deadline: Some(Instant::now() + BUDGET),
            interrupted: &signal,
        };
        let mut out = Pipe::new(&mut events);
        out.record(b"early", &mut events);
        let before = out.lower_bound();
        signal.store(libc::SIGTERM as usize, Ordering::SeqCst);
        out.record(b"late", &mut events);
        assert_eq!(out.lower_bound(), before);
        assert!(before.starts_with("5#"));
        assert!(
            out.describe("stdout")
                .contains("stdout.bytes=9#3(cancel-requested=true)")
        );
        assert_eq!(out.status(), "pending");
        out.eof = Some((events.mark(), events.mark()));
        assert_eq!(out.status(), "completed");
        assert!(out.describe("stdout").contains("stdout.eof=observed"));
    }

    #[test]
    fn interrupts_a_silent_child_before_the_deadline() {
        let interrupted = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                interrupted.store(libc::SIGTERM as usize, Ordering::SeqCst);
            });
            let error =
                capture(&mut silent(), Some(Duration::from_secs(4)), &interrupted).unwrap_err();
            assert_eq!(
                error.downcast_ref::<io::Error>().unwrap().kind(),
                io::ErrorKind::Interrupted
            );
        });
    }
}
