//! Historical request sampling without a delegated cgroup.
use super::super::Result;
use super::file_error;
use serde_json::{Value, value::to_raw_value};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Child, Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub(super) struct Measurement {
    pub start: f64,
    pub elapsed: f64,
    pub peak: u64,
    pub before: Pages,
    pub after: Pages,
    pub group: Option<Value>,
}

// CPython converts the combined integer timestamp before subtracting.
fn seconds(sec: i64, nanos: i64) -> f64 {
    if nanos == 0 {
        sec as f64
    } else {
        (sec * 1_000_000_000 + nanos) as f64 / 1e9
    }
}

#[cfg(target_os = "linux")]
pub(super) fn monotonic() -> Result<f64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the pointer is valid for one timespec and the clock is constant.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(seconds(time.tv_sec, time.tv_nsec))
}

#[cfg(not(target_os = "linux"))]
pub(super) fn monotonic() -> Result<f64> {
    Err("historical Linux sampling is unavailable on this platform".into())
}

fn read_text(path: &Path) -> Result<String> {
    Ok(fs::read_to_string(path).map_err(|e| file_error(path, e))?)
}

pub(super) fn integer(value: &str) -> Result<i64> {
    Ok(value.parse().map_err(|_| {
        format!(
            "ValueError: invalid literal for int() with base 10: {}",
            super::quote(value)
        )
    })?)
}

#[cfg(target_os = "linux")]
fn vanished_or_denied(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    ) || error.raw_os_error() == Some(libc::ESRCH)
}

#[cfg(target_os = "linux")]
fn tree_rss(proc: &Path, pid: u32) -> Result<u64> {
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut resident = BTreeMap::new();
    for entry in fs::read_dir(proc).map_err(|e| file_error(proc, e))? {
        let entry = entry?;
        let Ok(child) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let path = entry.path().join("stat");
        let stat = match fs::read_to_string(&path) {
            Ok(stat) => stat,
            Err(error) if vanished_or_denied(&error) => continue,
            Err(error) => return Err(file_error(&path, error).into()),
        };
        // comm can itself contain spaces and closing parentheses.
        let missing = "IndexError: list index out of range";
        let (_, tail) = stat.rsplit_once(')').ok_or(missing)?;
        let mut fields = tail.split_whitespace();
        let parent = integer(fields.nth(1).ok_or(missing)?)? as u32;
        let rss = integer(fields.nth(19).ok_or(missing)?)?;
        children.entry(parent).or_default().push(child);
        resident.insert(child, rss);
    }

    let mut pending = vec![pid];
    let mut count = 0i64;
    while let Some(child) = pending.pop() {
        if let Some(descendants) = children.remove(&child) {
            pending.extend(descendants);
        }
        count += resident.get(&child).copied().unwrap_or(0);
    }
    // SAFETY: sysconf takes only a defined integer selector.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    Ok(count.max(0) as u64 * u64::try_from(size)?)
}

type Pages = BTreeMap<String, i64>;

fn parse_pages(text: &str) -> Result<Pages> {
    let mut values = Pages::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(key), Some(value)) = (fields.next(), fields.next()) else {
            let count = line.split_whitespace().count();
            return Err(format!(
                "ValueError: not enough values to unpack (expected 2, got {count})"
            )
            .into());
        };
        if fields.next().is_some() {
            return Err("ValueError: too many values to unpack (expected 2)".into());
        }
        if matches!(key, "pswpin" | "pswpout") {
            values.insert(key.to_owned(), integer(value)?);
        }
    }
    Ok(values)
}

pub(super) fn swap_pages() -> Result<Pages> {
    parse_pages(&read_text(Path::new("/proc/vmstat"))?)
}

fn return_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| -status.signal().unwrap_or(1))
}

fn successful(code: i32) -> Result<()> {
    super::require(
        code == 0,
        format!("ValueError: scoped request failed: {code}"),
    )
}

fn final_swap(
    early: bool,
    status: ExitStatus,
    read: impl FnOnce() -> Result<Pages>,
) -> Result<Pages> {
    // Only the later driver samples vmstat on a failed request.
    if early {
        successful(return_code(status))?;
    }
    let after = read()?;
    if !early {
        successful(return_code(status))?;
    }
    Ok(after)
}

// Both drivers subtract only when constructing the final evidence row.
pub(super) fn delta(before: &Pages, mut after: Pages) -> Result<Pages> {
    for (key, value) in &mut after {
        *value -= before
            .get(key)
            .ok_or_else(|| format!("KeyError: '{key}'"))?;
    }
    Ok(after)
}

fn limit_from(meminfo: &str, group: &Path) -> Result<u64> {
    let line = meminfo
        .lines()
        .find(|line| line.starts_with("MemTotal:"))
        .ok_or("StopIteration")?;
    let kb = line
        .split_whitespace()
        .nth(1)
        .ok_or("IndexError: list index out of range")?;
    let limit = u64::try_from(integer(kb)?)?
        .checked_mul(1024)
        .ok_or("memory value overflow")?;
    if group.is_file() {
        let text = read_text(group)?;
        let value = text.trim();
        if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(bound) = value.parse::<u64>() {
                return Ok(limit.min(bound));
            }
        }
    }
    Ok(limit)
}

pub(super) fn memory_limit() -> Result<u64> {
    let meminfo = read_text(Path::new("/proc/meminfo"))?;
    limit_from(&meminfo, Path::new("/sys/fs/cgroup/memory.max"))
}

// Match Popen.wait(timeout=0.2) on POSIX. Each RSS sample starts a fresh
// timeout. A short request can finish before the next sample is due.
fn wait_interval(child: &mut Child) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_millis(200);
    let mut delay = Duration::from_millis(1);
    while child.try_wait()?.is_none() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        thread::sleep(delay.min(remaining));
        delay = (delay * 2).min(Duration::from_millis(50));
    }
    Ok(())
}

fn complete_group(
    mut data: Value,
    code: i32,
    finish: impl FnOnce(&mut Value) -> Result<()>,
    stderr: &mut impl Write,
) -> Result<Value> {
    finish(&mut data)?;
    if code != 0 {
        stderr.write_all(&super::json::historical_line(&to_raw_value(&data)?)?)?;
        stderr.flush()?;
    }
    successful(code)?;
    Ok(data)
}

#[cfg(target_os = "linux")]
pub(super) fn observe(
    command: &mut Command,
    early: bool,
    parent: Option<&Path>,
) -> Result<Measurement> {
    match parent {
        None => measure(command, early, None),
        Some(parent) => {
            let launcher = super::super::linux::launcher()?;
            super::cgroup::sample(parent, |path, data| {
                measure(command, false, Some((path, data, &launcher)))
            })
        }
    }
}

#[cfg(target_os = "linux")]
fn measure(
    command: &mut Command,
    early: bool,
    group: Option<(&Path, Value, &Path)>,
) -> Result<Measurement> {
    let before = swap_pages()?;
    let start = monotonic()?;
    let (mut child, pid) = match &group {
        Some((path, _, launcher)) => {
            super::super::linux::launch_placed(command, path, launcher, true)?
        }
        None => {
            let child = command
                .spawn()
                .map_err(|e| file_error(Path::new(command.get_program()), e))?;
            let pid = child.id();
            (child, pid)
        }
    };
    let sample = || tree_rss(Path::new("/proc"), pid);
    let sampled = (|| -> Result<u64> {
        let mut peak = sample()?;
        while child.try_wait()?.is_none() {
            peak = peak.max(sample()?);
            wait_interval(&mut child)?;
        }
        Ok(peak)
    })();
    // Popen.__exit__ waits for the request even if sampling raised an error.
    let status = child.wait()?;
    let peak = sampled?;
    let elapsed = monotonic()? - start;
    let after = if group.is_some() {
        swap_pages()?
    } else {
        final_swap(early, status, swap_pages)?
    };
    let mut observation = Measurement {
        start,
        elapsed,
        peak,
        before,
        after,
        group: None,
    };
    if let Some((path, data, _)) = group {
        let code = return_code(status);
        observation.group = Some(complete_group(
            data,
            code,
            |data| super::cgroup::finish(path, data, pid, code, &observation),
            &mut io::stderr(),
        )?);
    }
    Ok(observation)
}

#[cfg(not(target_os = "linux"))]
pub(super) fn observe(_: &mut Command, _: bool, _: Option<&Path>) -> Result<Measurement> {
    Err("historical Linux sampling is unavailable on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounting_precedes_request_failure_and_only_failed_requests_print() -> Result<()> {
        let mut stderr = Vec::new();
        let data = serde_json::json!({"z":1});
        let err =
            complete_group(data.clone(), 7, |_| Err("accounting".into()), &mut stderr).unwrap_err();
        assert_eq!(err.to_string(), "accounting");
        assert_eq!(
            complete_group(data.clone(), 0, |_| Ok(()), &mut stderr)?,
            data
        );
        assert!(stderr.is_empty());
        let err = complete_group(
            data,
            7,
            |row| {
                row["status"] = Value::from(7);
                Ok(())
            },
            &mut stderr,
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "ValueError: scoped request failed: 7");
        assert_eq!(stderr, b"{\"status\": 7, \"z\": 1}\n");
        Ok(())
    }

    #[test]
    fn historical_clock_matches_python_conversion_before_subtraction() {
        assert_eq!(
            seconds(100, 136_542_489) - seconds(99, 0),
            1.136542489000007
        );
        assert_eq!(seconds(9_223_372_036, 0), 9_223_372_036.0);
    }

    #[test]
    fn swap_uses_only_final_keys_and_keeps_signed_deltas() -> Result<()> {
        let before = parse_pages("pgfault x\npswpin 1\npswpout 4\npswpin 9\n")?;
        let ok = ExitStatus::from_raw(0);
        let after = final_swap(false, ok, || parse_pages("pswpin 7\n"))?;
        assert_eq!(delta(&before, after)?, Pages::from([("pswpin".into(), -2)]));
        assert!(final_swap(true, ok, || parse_pages(""))?.is_empty());
        let new_key = final_swap(true, ok, || parse_pages("pswpout 2"))?;
        let error = delta(&Pages::new(), new_key).unwrap_err();
        assert_eq!(error.to_string(), "KeyError: 'pswpout'");
        Ok(())
    }

    #[test]
    fn failed_request_orders_final_read_by_driver_version() {
        let exit = ExitStatus::from_raw(7 << 8);
        let early = final_swap(true, exit, || panic!("unexpected vmstat read"));
        assert_eq!(
            early.unwrap_err().to_string(),
            "ValueError: scoped request failed: 7"
        );
        let late = final_swap(false, exit, || Err("vmstat failed".into()));
        assert_eq!(late.unwrap_err().to_string(), "vmstat failed");
        // A successful read must not mask a failed request with a missing baseline key.
        let signal = final_swap(false, ExitStatus::from_raw(15), || parse_pages("pswpin 1"));
        assert_eq!(
            signal.unwrap_err().to_string(),
            "ValueError: scoped request failed: -15"
        );
    }

    #[test]
    fn memory_uses_first_total_and_only_a_decimal_root_limit() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let group = temp.path().join("memory.max");
        let info = "MemFree: 10 kB\nMemTotal: 32 kB\nMemTotal: 16 kB\n";
        assert_eq!(limit_from(info, &group)?, 32768);
        for (value, expected) in [
            ("max", 32768),
            ("+12", 32768),
            ("65536", 32768),
            (" 4096\n", 4096),
            ("0", 0),
        ] {
            fs::write(&group, value)?;
            assert_eq!(limit_from(info, &group)?, expected);
        }
        assert_eq!(
            limit_from("", &group).unwrap_err().to_string(),
            "StopIteration"
        );
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rss_counts_the_request_tree_and_skips_disappearing_pids() -> Result<()> {
        let proc = tempfile::tempdir()?;
        for (pid, parent, pages) in [(10, 1, 2), (11, 10, 3), (12, 11, 4), (13, 1, 99)] {
            let dir = proc.path().join(pid.to_string());
            fs::create_dir(&dir)?;
            fs::write(
                dir.join("stat"),
                format!("{pid} (a ) name) S {parent} {}{pages} 99", "0 ".repeat(19)),
            )?;
        }
        fs::create_dir(proc.path().join("14"))?;
        let page = tree_rss(proc.path(), 12)? / 4;
        assert!(page > 0);
        assert_eq!(tree_rss(proc.path(), 10)?, 9 * page);
        assert_eq!(tree_rss(proc.path(), 14)?, 0);
        for errno in [libc::ESRCH, libc::ENOENT, libc::EACCES, libc::EPERM] {
            assert!(vanished_or_denied(&io::Error::from_raw_os_error(errno)));
        }
        assert!(!vanished_or_denied(&io::Error::from_raw_os_error(
            libc::EIO
        )));
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn request_exit_and_signal_use_python_return_codes() {
        for (script, code) in [("exit 7", 7), ("kill -TERM $$", -15)] {
            let error = observe(Command::new("sh").args(["-c", script]), false, None).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("ValueError: scoped request failed: {code}")
            );
        }
    }
}
