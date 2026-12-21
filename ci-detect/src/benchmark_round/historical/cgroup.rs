//! Historical cgroup-v2 accounting for the delegated round protocol.
use super::super::Result;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

const MOUNT: &str = "/sys/fs/cgroup";
const OPTIONAL: [&str; 5] = ["zswpin", "zswpout", "zswpwb", "swpin_zero", "swpout_zero"];
const PRESSURE: [&str; 2] = ["some", "full"];
const OOM: [&str; 3] = ["oom", "oom_kill", "oom_group_kill"];

#[cfg(target_os = "linux")]
const CONTROLS: &[&str] = super::super::linux::CONTROLS;
#[cfg(not(target_os = "linux"))]
const CONTROLS: &[&str] = &[];

type Counters = BTreeMap<String, i64>;
type Controls = BTreeMap<String, String>;

fn read_text(path: &Path) -> Result<String> {
    Ok(fs::read_to_string(path).map_err(|error| super::file_error(path, error))?)
}

fn counters(path: &Path) -> Result<Counters> {
    let mut values = Counters::new();
    for line in read_text(path)?.lines() {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        match fields.as_slice() {
            [key, val] => {
                values.insert((*key).to_owned(), super::meter::integer(val)?);
            }
            [] | [_] => {
                return Err(format!(
                    "ValueError: not enough values to unpack (expected 2, got {})",
                    fields.len()
                )
                .into());
            }
            _ => return Err("ValueError: too many values to unpack (expected 2)".into()),
        }
    }
    Ok(values)
}

fn counter(values: &Counters, key: &str) -> Result<i64> {
    values
        .get(key)
        .copied()
        .ok_or_else(|| format!("KeyError: {}", super::quote(key)).into())
}

fn controls(group: &Path) -> Result<Controls> {
    let mut names = CONTROLS
        .iter()
        .map(|name| (*name).to_owned())
        .collect::<BTreeSet<_>>();
    for entry in fs::read_dir(group)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with("hugetlb.") && name.ends_with(".max") {
            names.insert(name);
        }
    }
    let mut result = Controls::new();
    for name in names {
        let path = group.join(&name);
        if path.is_file() {
            result.insert(name, read_text(&path)?.trim().to_owned());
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

fn ancestors(parent: &Path) -> Result<BTreeMap<String, Controls>> {
    let mut result = BTreeMap::new();
    let mut path = parent;
    loop {
        result.insert(relative(path)?, controls(path)?);
        if path == Path::new(MOUNT) {
            return Ok(result);
        }
        path = path.parent().ok_or("invalid cgroup ancestry")?;
    }
}

fn pressure(path: &Path) -> Result<BTreeMap<String, i64>> {
    let mut result = BTreeMap::new();
    for line in read_text(path)?.lines() {
        let mut fields = line.split_whitespace();
        let kind = fields
            .next()
            .ok_or("ValueError: not enough values to unpack (expected at least 1, got 0)")?;
        let mut total = None;
        for (i, field) in fields.enumerate() {
            let parts = field.split('=').collect::<Vec<_>>();
            let [key, value] = parts.as_slice() else {
                return Err(format!("ValueError: dictionary update sequence element #{i} has length {}; 2 is required", parts.len()).into());
            };
            if *key == "total" {
                total = Some(*value);
            }
        }
        let total = total.ok_or("KeyError: 'total'")?;
        result.insert(kind.to_owned(), super::meter::integer(total)?);
    }
    Ok(result)
}

fn selected(values: &Counters, names: &[&str]) -> Result<BTreeMap<String, i64>> {
    names
        .iter()
        .map(|name| Ok(((*name).into(), counter(values, name)?)))
        .collect()
}

fn optional(values: &Counters, names: &[&str]) -> BTreeMap<String, i64> {
    names
        .iter()
        .filter_map(|name| values.get(*name).map(|value| ((*name).into(), *value)))
        .collect()
}

fn signed(path: &Path) -> Result<i64> {
    let text = read_text(path)?;
    let value = text.trim();
    value.parse().map_err(|_| {
        format!(
            "ValueError: invalid literal for int() with base 10: {}",
            super::quote(value)
        )
        .into()
    })
}

pub(super) fn snapshot(group: &Path) -> Result<Value> {
    let stats = counters(&group.join("memory.stat"))?;
    let events = counters(&group.join("memory.events"))?;
    let pressure = pressure(&group.join("memory.pressure"))?;
    let lifetime = counters(&group.join("cgroup.events"))?;
    Ok(json!({
        "populated": counter(&lifetime, "populated")?,
        "memory_peak": signed(&group.join("memory.peak"))?,
        "swap_peak": signed(&group.join("memory.swap.peak"))?,
        "paging": selected(&stats, &["pswpin", "pswpout"] )?,
        "optional": optional(&stats, &OPTIONAL),
        "pressure_us": selected(&pressure, &PRESSURE)?,
        "oom": optional(&events, &OOM),
    }))
}

pub(super) fn wait_empty(group: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if counter(&counters(&group.join("cgroup.events"))?, "populated")? == 0 {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "TimeoutError: request descendants still live in {}",
                group.display()
            )
            .into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn cleanup(group: &Path) -> Result<()> {
    let populated = counter(&counters(&group.join("cgroup.events"))?, "populated")?;
    if populated != 0 {
        fs::write(group.join("cgroup.kill"), "1")?;
        wait_empty(group)?;
    }
    fs::remove_dir(group).map_err(|error| super::file_error(group, error).into())
}

fn prefer_cleanup<T>(result: Result<T>, cleanup_result: Result<()>) -> Result<T> {
    match cleanup_result {
        Err(error) => Err(error),
        Ok(()) => result,
    }
}

#[cfg(target_os = "linux")]
fn sample_linux<T>(parent: &Path, run: impl FnOnce(&Path, Value) -> Result<T>) -> Result<T> {
    let parent = parent.canonicalize()?;
    let current = read_text(Path::new("/proc/self/cgroup"))?;
    let path = current
        .lines()
        .find_map(|line| line.strip_prefix("0::"))
        .ok_or("unified cgroup unavailable")?;
    let observer = Path::new(MOUNT)
        .join(path.trim_start_matches('/'))
        .canonicalize()?;
    super::require(
        parent.starts_with(MOUNT) && observer.parent() == Some(parent.as_path()),
        "ValueError: observer must be a sibling in the delegated domain",
    )?;
    let uid = unsafe { libc::getuid() };
    let euid = unsafe { libc::geteuid() };
    super::require(
        uid != 0 && uid == euid,
        "ValueError: original unprivileged runner UID required",
    )?;
    super::require(
        read_text(&parent.join("cgroup.subtree_control"))?
            .split_whitespace()
            .any(|name| name == "memory"),
        "ValueError: memory accounting is not delegated",
    )?;
    let id = read_text(Path::new("/proc/sys/kernel/random/uuid"))?
        .trim()
        .replace('-', "");
    super::require(
        super::super::hex(&id, 32),
        "ValueError: invalid kernel request UUID",
    )?;
    let group = parent.join(format!("report-{id}"));
    fs::create_dir(&group)?;
    let result = (|| {
        let settings = controls(&group)?;
        super::require(
            settings == controls(&observer)?,
            "ValueError: observer and request have different resource settings",
        )?;
        let kind = settings
            .get("cgroup.type")
            .ok_or_else(|| format!("KeyError: {}", super::quote("cgroup.type")))?;
        super::require(
            kind == "domain",
            "ValueError: observer and request have different resource settings",
        )?;
        let before = snapshot(&group)?;
        super::attribution::check_snapshot(&before, true)?;
        let data = json!({
            "schema": 1,
            "uid": uid,
            "kernel": read_text(Path::new("/proc/sys/kernel/osrelease"))?.trim(),
            "boot": read_text(Path::new("/proc/sys/kernel/random/boot_id"))?.trim(),
            "parent": relative(&parent)?,
            "observer": super::super::json::cgroup_name(&observer)?,
            "name": super::super::json::cgroup_name(&group)?,
            "inode": std::os::unix::fs::MetadataExt::ino(&group.metadata()?),
            "controls": settings,
            "ancestors": ancestors(&parent)?,
            "before": before,
        });
        run(&group, data)
    })();
    prefer_cleanup(result, cleanup(&group))
}

pub(super) fn sample<T>(parent: &Path, run: impl FnOnce(&Path, Value) -> Result<T>) -> Result<T> {
    #[cfg(target_os = "linux")]
    {
        sample_linux(parent, run)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (parent, run);
        Err("historical cgroup sampling is unavailable on this platform".into())
    }
}

#[cfg(target_os = "linux")]
pub(super) fn finish(
    group: &Path,
    data: &mut Value,
    pid: u32,
    status: i32,
    observation: &super::meter::Measurement,
) -> Result<()> {
    wait_empty(group)?;
    let after = snapshot(group)?;
    let lifetime = super::meter::monotonic()? - observation.start;
    let vm_end = super::meter::swap_pages()?;
    let observer_name = data
        .get("observer")
        .and_then(Value::as_str)
        .ok_or("KeyError: 'observer'")?;
    let observer = group
        .parent()
        .ok_or("invalid cgroup path")?
        .join(observer_name);
    let parent = group.parent().ok_or("invalid cgroup path")?;
    let before_controls = data
        .get("controls")
        .cloned()
        .ok_or("KeyError: 'controls'")?;
    let before_ancestors = data
        .get("ancestors")
        .cloned()
        .ok_or("KeyError: 'ancestors'")?;
    let object = data.as_object_mut().ok_or("expected cgroup data object")?;
    object.insert("pid".into(), json!(pid));
    object.insert("status".into(), json!(status));
    object.insert("start_monotonic".into(), json!(observation.start));
    object.insert("command_seconds".into(), json!(observation.elapsed));
    object.insert("after".into(), after);
    object.insert("lifetime_seconds".into(), json!(lifetime));
    object.insert(
        "vm_before".into(),
        serde_json::to_value(&observation.before)?,
    );
    object.insert(
        "vm_command_end".into(),
        serde_json::to_value(&observation.after)?,
    );
    object.insert("vm_end".into(), serde_json::to_value(vm_end)?);
    let current_controls = controls(group)?;
    super::require(
        before_controls == serde_json::to_value(&current_controls)?,
        "ValueError: resource settings changed during request",
    )?;
    let observer_controls = controls(&observer)?;
    super::require(
        current_controls == observer_controls,
        "ValueError: resource settings changed during request",
    )?;
    let current_ancestors = ancestors(parent)?;
    super::require(
        before_ancestors == serde_json::to_value(&current_ancestors)?,
        "ValueError: resource settings changed during request",
    )
}

#[cfg(not(target_os = "linux"))]
pub(super) fn finish(
    _: &Path,
    _: &mut Value,
    _: u32,
    _: i32,
    _: &super::meter::Measurement,
) -> Result<()> {
    Err("historical cgroup sampling is unavailable on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_defer_signed_checks_and_use_the_last_total() -> Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("counters");
        fs::write(&file, "pswpin 1\npswpin -2\n")?;
        assert_eq!(counter(&counters(&file)?, "pswpin")?, -2);
        fs::write(&file, "some total=2 total=4\nfull total=-1\n")?;
        let psi = pressure(&file)?;
        assert_eq!(psi["some"], 4);
        assert_eq!(psi["full"], -1);
        fs::write(&file, "some total=2 missing\n")?;
        assert_eq!(
            pressure(&file).unwrap_err().to_string(),
            "ValueError: dictionary update sequence element #1 has length 1; 2 is required"
        );
        Ok(())
    }

    #[test]
    fn snapshot_reads_optional_counters_and_wait_empty_accepts_zero() -> Result<()> {
        let root = tempfile::tempdir()?;
        for (name, value) in [
            ("memory.stat", "pswpin 1\npswpout 2\nzswpin 3\n"),
            ("memory.events", "oom 0\noom_kill 0\noom_group_kill 1\n"),
            ("cgroup.events", "populated 0\n"),
            (
                "memory.pressure",
                "some avg10=0 total=4\nfull avg10=0 total=5\n",
            ),
            ("memory.peak", "-6\n"),
            ("memory.swap.peak", "-7\n"),
        ] {
            fs::write(root.path().join(name), value)?;
        }
        let row = snapshot(root.path())?;
        assert_eq!(row["populated"], 0);
        assert_eq!(row["memory_peak"], json!(-6));
        assert_eq!(row["swap_peak"], json!(-7));
        assert_eq!(row["optional"]["zswpin"], 3);
        assert_eq!(row["pressure_us"]["full"], 5);
        assert_eq!(row["oom"]["oom_group_kill"], 1);
        wait_empty(root.path())?;
        Ok(())
    }

    #[test]
    fn cleanup_failure_is_returned_over_the_closure_result() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(root.path().join("cgroup.events"), "populated 0\n")?;
        let result: Result<()> = Err("closure failed".into());
        let cleanup_result = cleanup(root.path());
        assert!(cleanup_result.is_err());
        let expected = cleanup_result.as_ref().unwrap_err().to_string();
        let actual = prefer_cleanup(result, cleanup_result)
            .unwrap_err()
            .to_string();
        assert_eq!(actual, expected);
        Ok(())
    }

    #[test]
    fn closure_failure_survives_successful_cleanup() {
        let result: Result<()> = Err("closure failed".into());
        assert_eq!(
            prefer_cleanup(result, Ok(())).unwrap_err().to_string(),
            "closure failed"
        );
    }
}
