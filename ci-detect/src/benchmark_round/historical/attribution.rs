use super::super::{Result, require};
use super::seed::{field, truthy};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const PAGING: [&str; 2] = ["pswpin", "pswpout"];
const OOM: [&str; 3] = ["oom", "oom_kill", "oom_group_kill"];
const PRESSURE: [&str; 2] = ["some", "full"];

fn natural(value: &Value) -> bool {
    value.as_u64().is_some()
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_bool().map(|b| f64::from(u8::from(b))))
}

fn canonical_uuid(value: &Value) -> bool {
    let Some(value) = value.as_str() else {
        return false;
    };
    value.len() == 36
        && [8, 13, 18, 23]
            .into_iter()
            .all(|index| value.as_bytes()[index] == b'-')
        && value.bytes().enumerate().all(|(index, byte)| {
            [8, 13, 18, 23].contains(&index)
                || byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()
        })
}

fn report_name(value: &Value) -> bool {
    let Some(value) = value.as_str() else {
        return false;
    };
    value.len() == 39
        && value.starts_with("report-")
        && value[7..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn check_map(data: &Value, key: &str, names: &[&str], initial: bool) -> Result<()> {
    let values = field(data, key)?;
    let Some(values) = values.as_object() else {
        return Err(format!("ValueError: invalid cgroup {key}").into());
    };
    require(
        names.iter().all(|name| values.contains_key(*name)) && values.values().all(natural),
        format!("ValueError: invalid cgroup {key}"),
    )?;
    if initial {
        require(
            values.values().all(|value| value.as_u64() == Some(0)),
            "ValueError: cgroup was already used",
        )?;
    }
    Ok(())
}

pub(super) fn check_snapshot(data: &Value, initial: bool) -> Result<()> {
    for key in ["populated", "memory_peak", "swap_peak"] {
        require(
            natural(field(data, key)?),
            format!("ValueError: invalid cgroup {key}"),
        )?;
    }
    check_map(data, "paging", &PAGING, initial)?;
    check_map(data, "pressure_us", &PRESSURE, initial)?;
    check_map(data, "oom", &OOM[..2], initial)?;
    check_map(data, "optional", &[], initial)?;
    require(
        field(data, "populated")?.as_u64() == Some(0),
        "ValueError: incomplete cgroup lifetime",
    )?;
    if initial {
        require(
            field(data, "memory_peak")?.as_u64() == Some(0)
                && field(data, "swap_peak")?.as_u64() == Some(0),
            "ValueError: cgroup has a previous charge",
        )?;
    } else {
        require(
            field(data, "memory_peak")?
                .as_u64()
                .is_some_and(|value| value > 0),
            "ValueError: request produced no memory charge",
        )?;
    }
    Ok(())
}

fn relative_ancestors(value: &str) -> Option<BTreeSet<String>> {
    let path = if value.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(value)
    };
    if path.is_absolute() || path.components().any(|part| part.as_os_str() == "..") {
        return None;
    }
    let path: PathBuf = path
        .components()
        .filter(|c| *c != std::path::Component::CurDir)
        .collect();
    Some(
        path.ancestors()
            .map(|part| {
                if part.as_os_str().is_empty() {
                    ".".into()
                } else {
                    part.to_string_lossy().into_owned()
                }
            })
            .collect(),
    )
}

fn counter_keys(value: &Value, key: &str) -> Result<BTreeSet<String>> {
    Ok(field(value, key)?
        .as_object()
        .ok_or_else(|| format!("ValueError: kernel counters changed: {key}"))?
        .keys()
        .cloned()
        .collect())
}

fn vm_counters(value: &Value) -> Result<&serde_json::Map<String, Value>> {
    value
        .as_object()
        .filter(|values| {
            values.len() == PAGING.len()
                && PAGING
                    .iter()
                    .all(|key| values.get(*key).is_some_and(natural))
        })
        .ok_or_else(|| "ValueError: missing VM swap counters".into())
}

pub(super) fn attributed(row: &Value) -> Result<bool> {
    let data = field(row, "request_cgroup")?;
    require(
        number(field(data, "schema")?) == Some(1.0) && number(field(data, "status")?) == Some(0.0),
        "ValueError: incompatible or failed cgroup sample",
    )?;
    for key in ["pid", "uid", "inode"] {
        require(
            field(data, key)?.as_u64().is_some_and(|n| n > 0),
            "ValueError: invalid request identity",
        )?;
    }
    require(
        truthy(field(data, "kernel")?)
            && truthy(field(data, "observer")?)
            && field(data, "parent")?.is_string()
            && report_name(field(data, "name")?)
            && {
                let boot = field(data, "boot")?;
                if let Some(value) = boot.as_str() {
                    let hex = value.replace("urn:", "").replace("uuid:", "");
                    let hex = hex.trim_matches(['{', '}']).replace('-', "");
                    require(
                        hex.len() == 32,
                        "ValueError: badly formed hexadecimal UUID string",
                    )?;
                    require(
                        hex.bytes().all(|b| b.is_ascii_hexdigit()),
                        format!(
                            "ValueError: invalid literal for int() with base 16: '{}'",
                            hex
                        ),
                    )?;
                }
                canonical_uuid(boot)
            },
        "ValueError: missing cgroup identity",
    )?;
    let controls = field(data, "controls")?;
    require(
        field(controls, "cgroup.type")?.as_str() == Some("domain")
            && field(controls, "memory.max").is_ok(),
        "ValueError: missing effective memory configuration",
    )?;
    let parent = field(data, "parent")?.as_str().unwrap();
    let expected = relative_ancestors(parent).ok_or("ValueError: incomplete hierarchy")?;
    require(
        field(data, "ancestors")?
            .as_object()
            .map(|m| m.keys().cloned().collect::<BTreeSet<_>>())
            .is_some_and(|actual| actual == expected),
        "ValueError: incomplete hierarchy",
    )?;
    for key in ["start_monotonic", "command_seconds", "lifetime_seconds"] {
        let val = field(data, key)?;
        let n = number(val).ok_or_else(|| {
            format!(
                "TypeError: must be real number, not {}",
                match val {
                    Value::Null => "NoneType",
                    Value::Array(_) => "list",
                    Value::Object(_) => "dict",
                    _ => "str",
                }
            )
        })?;
        require(n > 0.0, "ValueError: invalid request interval")?;
    }
    require(
        number(field(data, "lifetime_seconds")?) >= number(field(data, "command_seconds")?)
            && number(field(data, "command_seconds")?) == number(field(row, "seconds")?),
        "ValueError: invalid request interval",
    )?;
    let before = field(data, "before")?;
    let after = field(data, "after")?;
    check_snapshot(before, true)?;
    check_snapshot(after, false)?;
    for key in ["paging", "optional", "oom", "pressure_us"] {
        require(
            counter_keys(before, key)? == counter_keys(after, key)?,
            format!("ValueError: kernel counters changed: {key}"),
        )?;
    }
    let start = field(data, "vm_before")?;
    let command = field(data, "vm_command_end")?;
    let end = field(data, "vm_end")?;
    let row_swap = vm_counters(field(row, "swap_pages")?)?;
    let vm_start = vm_counters(start)?;
    let vm_command = vm_counters(command)?;
    let vm_end = vm_counters(end)?;
    for key in PAGING {
        let before = vm_start[key].as_u64().unwrap();
        let after = vm_command[key].as_u64().unwrap();
        require(
            after <= vm_end[key].as_u64().unwrap()
                && after.checked_sub(before) == row_swap[key].as_u64(),
            "ValueError: inconsistent whole-VM counters",
        )?;
    }
    let vm_unchanged = vm_start == vm_end;
    let out_unchanged = vm_end["pswpout"] == vm_start["pswpout"];
    let no_peak = field(after, "swap_peak")?.as_u64() == Some(0);
    let no_charges = !["paging", "optional", "oom"]
        .into_iter()
        .flat_map(|key| field(after, key).unwrap().as_object().unwrap().values())
        .any(|value| value.as_u64() != Some(0));
    Ok(super::policy::historical_swap(
        vm_unchanged,
        out_unchanged,
        no_peak,
        no_charges,
    ))
}

fn identity(value: &Value) -> Result<String> {
    serde_json::to_string(value).map_err(Into::into)
}

fn runner_config(data: &Value) -> Result<Vec<Value>> {
    let mut config = [
        "kernel",
        "boot",
        "uid",
        "parent",
        "observer",
        "controls",
        "ancestors",
    ]
    .into_iter()
    .map(|key| field(data, key).cloned())
    .collect::<Result<Vec<_>>>()?;
    for key in ["optional", "oom"] {
        let mut keys = field(field(data, "before")?, key)?
            .as_object()
            .ok_or_else(|| format!("ValueError: invalid cgroup {key}"))?
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        keys.sort();
        config.push(Value::Array(keys.into_iter().map(Value::String).collect()));
    }
    Ok(config)
}

pub(super) fn validate_set(rows: &[Value]) -> Result<()> {
    let runs = rows
        .iter()
        .map(|row| {
            Ok((
                identity(field(row, "run")?)?,
                identity(field(row, "integration")?)?,
            ))
        })
        .collect::<Result<BTreeSet<_>>>()?;
    require(runs.len() == 1, "ValueError: mixed ARM runs")?;
    let mut seen = BTreeSet::new();
    let mut per_runner = std::collections::BTreeMap::new();
    for row in rows {
        attributed(row)?;
        let data = field(row, "request_cgroup")?;
        let request = (
            identity(field(data, "boot")?)?,
            identity(field(data, "name")?)?,
        );
        require(seen.insert(request), "ValueError: reused request cgroup")?;
        let runner = (
            identity(field(row, "scope")?)?,
            identity(field(row, "round")?)?,
        );
        let config = runner_config(data)?;
        require(
            per_runner.entry(runner).or_insert_with(|| config.clone()) == &config,
            "ValueError: inconsistent request accounting in one ARM job",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn snapshots_keep_initial_and_after_error_order() -> Result<()> {
        let mut data = json!({
            "populated": 0, "memory_peak": 0, "swap_peak": 0,
            "paging": {"pswpin": 0, "pswpout": 0},
            "pressure_us": {"some": 0, "full": 0},
            "oom": {"oom": 0, "oom_kill": 0},
            "optional": {}
        });
        check_snapshot(&data, true)?;
        data["memory_peak"] = json!(1);
        assert_eq!(
            check_snapshot(&data, true).unwrap_err().to_string(),
            "ValueError: cgroup has a previous charge"
        );
        data["memory_peak"] = json!(0);
        assert_eq!(
            check_snapshot(&data, false).unwrap_err().to_string(),
            "ValueError: request produced no memory charge"
        );
        Ok(())
    }

    #[test]
    fn identity_precedes_hierarchy_and_paths_are_relative() {
        let row = json!({"request_cgroup": {"schema": 1, "status": 0}});
        assert_eq!(attributed(&row).unwrap_err().to_string(), "KeyError: 'pid'");
        assert!(canonical_uuid(&json!(
            "00000000-0000-0000-0000-000000000000"
        )));
        assert!(relative_ancestors("delegated/report").is_some());
        assert!(relative_ancestors("../report").is_none());
    }

    #[test]
    fn empty_validation_set_is_a_mixed_run() {
        assert_eq!(
            validate_set(&[]).unwrap_err().to_string(),
            "ValueError: mixed ARM runs"
        );
    }

    #[test]
    fn historical_identity_distinguishes_malformed_and_noncanonical_boot() {
        let mut row = json!({"request_cgroup": {
            "schema":true, "status":false, "pid":42, "uid":1, "inode":2,
            "kernel":"linux", "observer":"observer", "parent":"job",
            "name":"report-0123456789abcdef0123456789abcdef", "boot":"bad-uuid"
        }});
        assert_eq!(
            attributed(&row).unwrap_err().to_string(),
            "ValueError: badly formed hexadecimal UUID string"
        );
        row["request_cgroup"]["boot"] = json!("{01234567-89ab-cdef-0123-456789abcdef}");
        assert_eq!(
            attributed(&row).unwrap_err().to_string(),
            "ValueError: missing cgroup identity"
        );
        assert_eq!(
            relative_ancestors("./runner.slice//job.scope/"),
            Some(BTreeSet::from([
                ".".into(),
                "runner.slice".into(),
                "runner.slice/job.scope".into()
            ]))
        );
    }

    #[test]
    fn a_valid_sample_may_have_a_negative_swap_verdict() -> Result<()> {
        let before = json!({"populated":0,"memory_peak":0,"swap_peak":0,
            "paging":{"pswpin":0,"pswpout":0},"optional":{},"pressure_us":{"some":0,"full":0},
            "oom":{"oom":0,"oom_kill":0,"oom_group_kill":0}});
        let vm = json!({"pswpin":0,"pswpout":0});
        let mut row = json!({"seconds":1.0,"swap_pages":vm,"request_cgroup":{
            "schema":1,"status":0,"pid":42,"uid":1,"inode":2,"kernel":"linux","observer":"observer",
            "parent":"job","name":"report-0123456789abcdef0123456789abcdef",
            "boot":"01234567-89ab-cdef-0123-456789abcdef","controls":{"cgroup.type":"domain","memory.max":"max"},
            "ancestors":{".":{},"job":{}},"start_monotonic":true,"command_seconds":1,"lifetime_seconds":1.25,
            "before":before,"after":before,"vm_before":vm,"vm_command_end":vm,"vm_end":vm
        }});
        let data = &mut row["request_cgroup"];
        data["after"]["memory_peak"] = json!(64);
        data["after"]["oom"]["oom_group_kill"] = json!(1);
        assert!(attributed(&row)?);
        row["request_cgroup"]["vm_end"]["pswpin"] = json!(1);
        assert!(!attributed(&row)?);
        row["request_cgroup"]["after"]["oom"]["oom_group_kill"] = json!(0);
        assert!(attributed(&row)?);
        row["request_cgroup"]["vm_end"]["pswpout"] = json!(1);
        assert!(!attributed(&row)?);
        Ok(())
    }
}
