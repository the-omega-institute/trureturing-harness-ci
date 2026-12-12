use regex_lite::Regex;
use serde::Deserialize;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};
use trureturing_ci_detect::policy::{SeatCapacity, aged_seat, seat_capacity, waiter_precedes};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

static ROW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(\d+)\s+\d+\s+(.*)").unwrap());
static RUNNER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:\S*/)?bash\s+)?(?:.*?/)?run-codex-worker\.sh\s+").unwrap()
});
static FLIGHT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)--flight-id ([0-9a-f]{24})(?:\s|$)").unwrap());
static TARGET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\s)--work-target ").unwrap());
static NEXT_OPTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" --[a-zA-Z]").unwrap());
static WAITER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\S*/)?bash\s+.*(?:seat-wait|dispatch-when-free)\.(?:sh|new) ").unwrap()
});

// The older waiter also compares targets whose final directory no longer exists.
fn physical(path: &Path) -> io::Result<PathBuf> {
    fn resolve(path: &Path, mut result: PathBuf, depth: usize) -> PathBuf {
        for component in path.components() {
            match component {
                Component::ParentDir => {
                    result.pop();
                }
                Component::CurDir => {}
                Component::Normal(part) => {
                    result.push(part);
                    if depth < 40
                        && let Ok(target) = fs::read_link(&result)
                    {
                        result.pop();
                        result = resolve(&target, result, depth + 1);
                    }
                }
                part => result.push(part.as_os_str()),
            }
        }
        result
    }
    Ok(resolve(path, env::current_dir()?, 0))
}

fn priority(name: &str, prefix: &str) -> u8 {
    let plain = name.strip_prefix(prefix).unwrap_or(name);
    if ["review-", "implb-", "rework-", "hotfix-"]
        .iter()
        .any(|p| plain.starts_with(p))
    {
        0
    } else if ["mirror-", "impla-", "fixa-", "fixb-", "fix-"]
        .iter()
        .any(|p| plain.starts_with(p))
    {
        1
    } else {
        2
    }
}

fn running_target(command: &str) -> Result<Option<(&str, PathBuf)>> {
    if command.contains(" -c ") || !RUNNER.is_match(command) {
        return Ok(None);
    }
    let Some(parts) = FLIGHT.captures(command) else {
        return Ok(None);
    };
    let tree = match TARGET.find(command) {
        Some(prefix) => {
            let tail = &command[prefix.end()..];
            let value = NEXT_OPTION
                .find(tail)
                .map_or(tail, |option| &tail[..option.start()]);
            physical(Path::new(value.trim_matches(['\'', '"'])))?
        }
        None => PathBuf::new(),
    };
    Ok(Some((parts.get(1).unwrap().as_str(), tree)))
}

#[derive(Deserialize)]
struct Waiter {
    name: String,
    flight: String,
    worktree: PathBuf,
}

fn flights(scratch: &Path) -> io::Result<HashMap<String, String>> {
    let text = match fs::read_to_string(scratch.join("flights.txt")) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(e) => return Err(e),
    };
    Ok(text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?.into(), fields.next().unwrap_or("").into()))
        })
        .collect())
}

fn waiter_records(
    scratch: &Path,
    procs: &[(u64, &str)],
    known: &HashMap<String, String>,
) -> Result<Vec<Waiter>> {
    let mut records: Vec<Waiter> = Vec::new();
    let live: HashMap<u64, &str> = procs.iter().copied().collect();
    let directory = match fs::read_dir(scratch.join("waiters")) {
        Ok(entries) => Some(entries),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    for entry in directory.into_iter().flatten() {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let invalid = || format!("invalid waiter record {}", path.display());
        let bytes = fs::read(&path).map_err(|_| invalid())?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        let pid = value.get("pid").ok_or_else(invalid)?;
        if let Some(command) = pid.as_u64().and_then(|p| live.get(&p))
            && !command.contains(" -c ")
            && WAITER.is_match(command)
        {
            let waiter: Waiter = serde_json::from_value(value).map_err(|_| invalid())?;
            if let Some(old) = records.iter_mut().find(|w| w.name == waiter.name) {
                *old = waiter;
            } else {
                records.push(waiter);
            }
        }
    }
    for (_, command) in procs {
        if command.contains(" -c ") {
            continue;
        }
        let Some(words) = shlex::split(command) else {
            continue;
        };
        if words.len() < 6 || Path::new(&words[0]).file_name().is_none_or(|n| n != "bash") {
            continue;
        }
        let script = Path::new(&words[1]).file_name().and_then(|n| n.to_str());
        if !matches!(
            script,
            Some("dispatch-when-free.sh" | "dispatch-when-free.new" | "seat-wait.sh")
        ) {
            continue;
        }
        if let Some(flight) = known.get(&words[2])
            && !flight.is_empty()
            && !records.iter().any(|w| w.name == words[2])
        {
            records.push(Waiter {
                name: words[2].clone(),
                flight: flight.clone(),
                worktree: PathBuf::from(&words[4]),
            });
        }
    }
    Ok(records)
}

fn unsigned(value: &str) -> Result<u64> {
    // The waiter accepts arbitrary-length decimal limits and timestamps.
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid decimal value {value}").into());
    }
    Ok(value.bytes().fold(0u64, |n, byte| {
        n.saturating_mul(10).saturating_add(u64::from(byte - b'0'))
    }))
}

fn run() -> Result<(u8, String)> {
    let [name, tree, cap, since]: [String; 4] = env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "usage: trureturing-seat-gate NAME WORKTREE CAP SINCE")?;
    let mut text = String::new();
    io::stdin().read_to_string(&mut text)?;
    let mut processes = Vec::new();
    let mut running = HashMap::new();
    for line in text.lines() {
        let Some(capture) = ROW.captures(line) else {
            continue;
        };
        let command = capture.get(2).unwrap().as_str();
        processes.push((capture[1].parse()?, command));
        if let Some((flight, target)) = running_target(command)? {
            running.insert(flight, target);
        }
    }
    if processes.is_empty() {
        return Err("no readable process rows".into());
    }
    let tree = physical(Path::new(&tree))?;
    let busy = |path: &Path| running.values().any(|p| p == path);
    match seat_capacity(busy(&tree), running.len(), unsigned(&cap)?) {
        SeatCapacity::Busy => return Ok((1, "worktree-busy".into())),
        SeatCapacity::Full => return Ok((1, "seat-cap".into())),
        SeatCapacity::Available => {}
    }
    let scratch = PathBuf::from(env::var_os("OP_SCRATCH").ok_or("OP_SCRATCH is required")?);
    let prefix = env::var("OP_NAME_PREFIX").unwrap_or_default();
    let own = priority(&name, &prefix);
    let known = flights(&scratch)?;
    let low_running = known
        .iter()
        .filter(|(n, f)| priority(n, &prefix) == 2 && running.contains_key(f.as_str()))
        .count();
    let waited = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_secs()
        .saturating_sub(unsigned(&since)?);
    if !aged_seat(own, waited, low_running) {
        for waiter in waiter_records(&scratch, &processes, &known)? {
            if waiter_precedes(
                waiter.name == name,
                own,
                priority(&waiter.name, &prefix),
                running.contains_key(waiter.flight.as_str()),
                busy(&physical(&waiter.worktree)?),
            ) {
                return Ok((1, format!("higher-priority={}", waiter.name)));
            }
        }
    }
    Ok((0, format!("seats={} prio={own}", running.len())))
}

fn main() -> ExitCode {
    match run() {
        Ok((code, text)) => {
            println!("{text}");
            ExitCode::from(code)
        }
        Err(e) => {
            eprintln!("PIPELINE_DATA_ERROR {e}");
            ExitCode::from(16)
        }
    }
}
