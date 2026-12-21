// Fresh sibling leaves, atomic placement, resource snapshots and sampling
// follow tools/benchmarks/request_cgroup.py at a7985b1d.
use super::{LAUNCHER_SHA, Result, digest, env, require};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::{
            fs::MetadataExt,
            net::UnixStream,
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};

const MOUNT: &str = "/sys/fs/cgroup";
const PAGING: [&str; 2] = ["pswpin", "pswpout"];
const OPTIONAL: [&str; 5] = ["zswpin", "zswpout", "zswpwb", "swpin_zero", "swpout_zero"];
const OOM: [&str; 3] = ["oom", "oom_kill", "oom_group_kill"];
pub(super) const CONTROLS: &[&str] = &[
    "cgroup.type",
    "cgroup.controllers",
    "cpu.max",
    "cpu.max.burst",
    "cpu.weight",
    "cpu.idle",
    "cpu.uclamp.min",
    "cpu.uclamp.max",
    "cpuset.cpus.effective",
    "cpuset.mems.effective",
    "cpuset.cpus.partition",
    "io.max",
    "io.weight",
    "io.latency",
    "memory.min",
    "memory.low",
    "memory.high",
    "memory.max",
    "memory.oom.group",
    "memory.swap.high",
    "memory.swap.max",
    "memory.zswap.max",
    "memory.zswap.writeback",
    "pids.max",
    "rdma.max",
    "misc.max",
];

type Counters = BTreeMap<String, u64>;
type Controls = BTreeMap<String, String>;
type Ancestors = BTreeMap<String, Controls>;

pub(super) fn counters(text: &str, keys: &[&str]) -> Result<Counters> {
    let mut values = Counters::new();
    for line in text.lines() {
        let mut columns = line.split_whitespace();
        if let Some(key) = columns.next().filter(|key| keys.contains(key)) {
            let value = columns.next().ok_or("missing kernel counter")?.parse()?;
            require(
                values.insert(key.into(), value).is_none(),
                "duplicate kernel counter",
            )?;
        }
    }
    Ok(values)
}

pub(super) fn swap_pages() -> Result<Counters> {
    let values = counters(&fs::read_to_string("/proc/vmstat")?, &PAGING)?;
    require(values.len() == PAGING.len(), "missing VM swap counters")?;
    Ok(values)
}

pub(super) fn swap_delta(before: &Counters, after: &Counters) -> Result<Counters> {
    PAGING
        .into_iter()
        .map(|key| {
            let delta = after[key]
                .checked_sub(before[key])
                .ok_or("nonmonotone VM swap counter")?;
            Ok((key.into(), delta))
        })
        .collect()
}

pub(super) fn control(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(value) => Ok(Some(value.trim().into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn controls(group: &Path) -> Result<Controls> {
    let mut result = Controls::new();
    let mut names: Vec<String> = CONTROLS.iter().map(|name| name.to_string()).collect();
    for path in fs::read_dir(group)? {
        let name = path?.file_name().to_string_lossy().into_owned();
        if name.starts_with("hugetlb.") && name.ends_with(".max") {
            names.push(name);
        }
    }
    for name in names {
        if let Some(value) = control(&group.join(&name))? {
            result.insert(name, value);
        }
    }
    Ok(result)
}

fn relative(path: &Path) -> Result<String> {
    let path = path
        .strip_prefix(MOUNT)?
        .to_str()
        .ok_or("invalid cgroup path")?;
    Ok(if path.is_empty() {
        ".".into()
    } else {
        path.into()
    })
}

fn ancestors(parent: &Path) -> Result<Ancestors> {
    let mut result = Ancestors::new();
    for path in parent.ancestors() {
        result.insert(relative(path)?, controls(path)?);
        if path == Path::new(MOUNT) {
            break;
        }
    }
    Ok(result)
}

fn number(path: &Path) -> Result<u64> {
    Ok(fs::read_to_string(path)?.trim().parse()?)
}

fn populated(events: &str) -> Result<u64> {
    counters(events, &["populated"])?
        .remove("populated")
        .ok_or_else(|| "missing cgroup population".into())
}

#[derive(Serialize)]
struct Snapshot {
    populated: u64,
    memory_peak: u64,
    swap_peak: u64,
    paging: Counters,
    optional: Counters,
    pressure_us: Counters,
    oom: Counters,
}

impl Snapshot {
    fn read(group: &Path, initial: bool) -> Result<Self> {
        let stats = fs::read_to_string(group.join("memory.stat"))?;
        let mut pressure = Counters::new();
        for line in fs::read_to_string(group.join("memory.pressure"))?.lines() {
            let mut fields = line.split_whitespace();
            let kind = fields.next().ok_or("missing pressure kind")?;
            let total = fields
                .find_map(|field| field.strip_prefix("total="))
                .ok_or("missing pressure total")?;
            require(
                pressure.insert(kind.into(), total.parse()?).is_none(),
                "duplicate pressure counter",
            )?;
        }
        let result = Self {
            populated: populated(&fs::read_to_string(group.join("cgroup.events"))?)?,
            memory_peak: number(&group.join("memory.peak"))?,
            swap_peak: number(&group.join("memory.swap.peak"))?,
            paging: counters(&stats, &PAGING)?,
            optional: counters(&stats, &OPTIONAL)?,
            pressure_us: pressure,
            oom: counters(&fs::read_to_string(group.join("memory.events"))?, &OOM)?,
        };
        require(
            result.populated == 0
                && result.paging.len() == PAGING.len()
                && result.pressure_us.contains_key("some")
                && result.pressure_us.contains_key("full")
                && result.pressure_us.len() == 2
                && result.oom.contains_key("oom")
                && result.oom.contains_key("oom_kill"),
            "incomplete cgroup lifetime or counters",
        )?;
        if initial {
            require(
                result.memory_peak == 0
                    && result.swap_peak == 0
                    && [
                        &result.paging,
                        &result.optional,
                        &result.pressure_us,
                        &result.oom,
                    ]
                    .into_iter()
                    .flat_map(BTreeMap::values)
                    .all(|value| *value == 0),
                "cgroup already used",
            )?;
        } else {
            require(result.memory_peak > 0, "request produced no memory charge")?;
        }
        Ok(result)
    }

    fn same_schema(&self, other: &Self) -> bool {
        self.paging.keys().eq(other.paging.keys())
            && self.optional.keys().eq(other.optional.keys())
            && self.pressure_us.keys().eq(other.pressure_us.keys())
            && self.oom.keys().eq(other.oom.keys())
    }
}

pub(super) fn own_cgroup() -> Result<PathBuf> {
    let groups = fs::read_to_string("/proc/self/cgroup")?;
    let path = groups
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))
        .ok_or("unified cgroup unavailable")?;
    let path = Path::new(MOUNT).join(path).canonicalize()?;
    relative(&path)?;
    Ok(path)
}

pub(super) fn memory_limit() -> Result<u64> {
    let meminfo = fs::read_to_string("/proc/meminfo")?;
    let kb: u64 = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|row| row.split_whitespace().next())
        .ok_or("missing total memory")?
        .parse()?;
    let mut limit = kb.checked_mul(1024).ok_or("memory value overflow")?;
    for group in own_cgroup()?.ancestors() {
        if let Some(bound) = control(&group.join("memory.max"))?.filter(|value| value != "max") {
            limit = limit.min(bound.parse()?);
        }
        if group == Path::new(MOUNT) {
            break;
        }
    }
    Ok(limit)
}

pub(super) fn monotonic() -> Result<f64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(time.tv_sec as f64 + time.tv_nsec as f64 / 1e9)
}

fn wait_event(fd: RawFd, events: i16, timeout: Duration) -> Result<bool> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut file = libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i32;
        match unsafe { libc::poll(&mut file, 1, remaining) } {
            0 => return Ok(false),
            1 if file.revents & (events | libc::POLLERR | libc::POLLHUP) != 0 => return Ok(true),
            -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => continue,
            -1 => return Err(io::Error::last_os_error().into()),
            _ => return Err("unexpected kernel fd event".into()),
        }
    }
}

pub(super) fn empty(group: &Path, kill: bool) -> Result<()> {
    let mut events = File::open(group.join("cgroup.events"))?;
    let mut text = String::new();
    events.read_to_string(&mut text)?;
    if populated(&text)? == 0 {
        return Ok(());
    }
    if kill {
        fs::write(group.join("cgroup.kill"), "1")?;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        require(
            !remaining.is_zero() && wait_event(events.as_raw_fd(), libc::POLLPRI, remaining)?,
            "request descendants still live in delegated leaf",
        )?;
        text.clear();
        events.seek(SeekFrom::Start(0))?;
        events.read_to_string(&mut text)?;
        if populated(&text)? == 0 {
            return Ok(());
        }
    }
}

struct Group(PathBuf);

impl Drop for Group {
    fn drop(&mut self) {
        if let Err(error) = empty(&self.0, true).and_then(|_| Ok(fs::remove_dir(&self.0)?)) {
            eprintln!("cannot remove request cgroup {}: {error}", self.0.display());
        }
    }
}

pub(super) struct Leaf {
    group: Group,
    parent: PathBuf,
    observer: PathBuf,
    uid: u32,
    settings: Controls,
    ancestors: Ancestors,
    before: Snapshot,
}

impl Leaf {
    pub fn open(parent: &Path) -> Result<Self> {
        let parent = parent.canonicalize()?;
        let observer = own_cgroup()?;
        require(
            parent.starts_with(MOUNT) && observer.parent() == Some(parent.as_path()),
            "observer must be a sibling in the delegated domain",
        )?;
        let uid = unsafe { libc::getuid() };
        require(
            uid != 0 && uid == unsafe { libc::geteuid() },
            "ordinary runner UID required",
        )?;
        require(
            fs::read_to_string(parent.join("cgroup.subtree_control"))?
                .split_whitespace()
                .any(|name| name == "memory"),
            "memory accounting is not delegated",
        )?;
        let id = fs::read_to_string("/proc/sys/kernel/random/uuid")?
            .trim()
            .replace('-', "");
        require(super::hex(&id, 32), "invalid kernel request UUID")?;
        let path = parent.join(format!("report-{id}"));
        fs::create_dir(&path)?;
        let group = Group(path);
        let settings = controls(&group.0)?;
        require(
            settings == controls(&observer)?
                && settings
                    .get("cgroup.type")
                    .is_some_and(|kind| kind == "domain")
                && settings.contains_key("memory.max"),
            "observer and request resource settings differ",
        )?;
        let before = Snapshot::read(&group.0, true)?;
        let ancestors = ancestors(&parent)?;
        Ok(Self {
            group,
            parent,
            observer,
            uid,
            settings,
            ancestors,
            before,
        })
    }

    pub fn finish(
        self,
        pid: u32,
        status: i32,
        clock: f64,
        start: Instant,
        elapsed: f64,
        vm_before: &Counters,
        vm_command_end: &Counters,
    ) -> Result<Value> {
        empty(&self.group.0, false)?;
        let after = Snapshot::read(&self.group.0, false)?;
        let lifetime = start.elapsed().as_secs_f64();
        let vm_end = swap_pages()?;
        swap_delta(vm_command_end, &vm_end)?;
        require(
            self.before.same_schema(&after)
                && self.settings == controls(&self.group.0)?
                && self.settings == controls(&self.observer)?
                && self.ancestors == ancestors(&self.parent)?,
            "resource settings or counters changed during request",
        )?;
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
        let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")?;
        require(
            clock > 0.0 && elapsed > 0.0 && lifetime >= elapsed,
            "invalid request interval",
        )?;
        let row = json!({
            "schema": 1, "uid": self.uid, "kernel": kernel.trim(), "boot": boot.trim(),
            "parent": relative(&self.parent)?, "observer": super::json::cgroup_name(&self.observer)?,
            "name": super::json::cgroup_name(&self.group.0)?, "inode": self.group.0.metadata()?.ino(),
            "controls": self.settings, "ancestors": self.ancestors, "before": self.before,
            "pid": pid, "status": status, "start_monotonic": clock, "command_seconds": elapsed,
            "after": after, "lifetime_seconds": lifetime, "vm_before": vm_before,
            "vm_command_end": vm_command_end, "vm_end": vm_end,
        });
        if status != 0 {
            eprintln!("{row}");
        }
        Ok(row)
    }
}

fn make_inheritable(fd: RawFd) -> io::Result<()> {
    if unsafe { libc::fcntl(fd, libc::F_SETFD, 0) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn launch(command: &mut Command, leaf: Option<&Leaf>) -> Result<(Child, u32)> {
    let Some(leaf) = leaf else {
        let child = command.spawn()?;
        let pid = child.id();
        return Ok((child, pid));
    };
    launch_placed(command, &leaf.group.0, &launcher()?, false)
}

pub(super) fn launcher() -> Result<PathBuf> {
    let launcher = env::current_exe()?.with_file_name("cgroup-launch");
    require(
        Some(digest(&launcher)?.as_str()) == LAUNCHER_SHA,
        "packaged cgroup launcher checksum differs",
    )?;
    Ok(launcher)
}

pub(super) fn launch_placed(
    command: &mut Command,
    path: &Path,
    launcher: &Path,
    historical: bool,
) -> Result<(Child, u32)> {
    let group = File::open(path)?;
    let (reader, writer) = UnixStream::pair()?;
    let group_fd = group.as_raw_fd();
    let writer_fd = writer.as_raw_fd();
    let mut place = Command::new(launcher);
    place
        .args([group_fd.to_string(), writer_fd.to_string()])
        .arg(command.get_program())
        .args(command.get_args())
        .envs(command.get_envs().filter_map(|(k, v)| v.map(|v| (k, v))));
    // These two descriptors are owned by the observer. Clear CLOEXEC only in the
    // intermediate child to avoid leaking placement authority to other children.
    unsafe {
        place.pre_exec(move || {
            make_inheritable(group_fd)?;
            make_inheritable(writer_fd)
        });
    }
    let mut child = place.spawn()?;
    drop(writer);
    let mut announcement = String::new();
    let pid = BufReader::new(reader)
        .read_line(&mut announcement)
        .and_then(|_| {
            announcement
                .trim()
                .parse::<u32>()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "missing placed pid"))
        });
    match pid {
        Ok(pid) if pid > 0 => Ok((child, pid)),
        _ => {
            let status = child.wait()?;
            if historical {
                let code = status
                    .code()
                    .unwrap_or_else(|| -status.signal().unwrap_or(1));
                return Err(format!(
                    "RuntimeError: atomic request placement failed (launcher exit {code})"
                )
                .into());
            }
            Err(format!("atomic request placement failed ({status})").into())
        }
    }
}

fn tree_rss(pid: u32, page_size: u64) -> Result<u64> {
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut resident = BTreeMap::new();
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        let Ok(child) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        // The comm field can contain spaces, closing parentheses and non-UTF8.
        let Ok(stat) = fs::read(entry.path().join("stat")) else {
            continue;
        };
        let Some(right) = stat.iter().rposition(|byte| *byte == b')') else {
            continue;
        };
        let tail = std::str::from_utf8(&stat[right + 1..])?;
        let mut parts = tail.split_whitespace();
        let Some(parent) = parts.nth(1) else {
            continue;
        };
        let Some(rss) = parts.nth(19) else {
            continue;
        };
        children.entry(parent.parse()?).or_default().push(child);
        resident.insert(child, rss.parse::<i64>()?.max(0) as u64);
    }
    let mut pending = vec![pid];
    let mut count = 0;
    while let Some(child) = pending.pop() {
        pending.extend(children.remove(&child).into_iter().flatten());
        count += resident.get(&child).copied().unwrap_or(0);
    }
    Ok(count * page_size)
}

pub(super) fn observe(command: &mut Command, leaf: Option<&Leaf>) -> Result<(i32, u32, u64)> {
    let pages = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    require(pages > 0, "invalid proc page size")?;
    let (mut child, pid) = launch(command, leaf)?;
    let sampled = (|| -> Result<u64> {
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id(), 0u32) };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        let event = unsafe { File::from_raw_fd(fd as RawFd) };
        let mut peak = tree_rss(pid, pages as u64)?;
        // The timeout is the original RSS observation interval. Exit is an
        // fd event, with no separate process status polling.
        while !wait_event(event.as_raw_fd(), libc::POLLIN, Duration::from_millis(200))? {
            peak = peak.max(tree_rss(pid, pages as u64)?);
        }
        Ok(peak)
    })();
    if sampled.is_err() {
        if let Some(leaf) = leaf {
            let _ = empty(&leaf.group.0, true);
        }
        let _ = child.kill();
    }
    let status = child.wait()?;
    Ok((
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        pid,
        sampled?,
    ))
}
