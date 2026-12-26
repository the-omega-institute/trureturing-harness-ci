//! One private directory and a fresh subject process for each method.
use crate::{Case, Report, api, policy, process};
use serde_json::Value;
use std::{
    env, io,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

pub const OPT: &str = "STRATALINT_RUNNER_DIAGNOSTICS";
pub const WRAPPER: &str = "tools/scripts/report/runner-diagnostics.py";
pub const SECONDS: Duration = Duration::from_secs(10);
pub enum Problem {
    Fail(&'static str),
    Error(io::Error),
}
pub type Verdict = Result<(), Problem>;
impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::Error(error)
    }
}
impl From<serde_json::Error> for Problem {
    fn from(error: serde_json::Error) -> Self {
        Self::Error(io::Error::new(io::ErrorKind::InvalidData, error))
    }
}
pub fn require(ok: bool, reason: &'static str) -> Verdict {
    if ok {
        Ok(())
    } else {
        Err(Problem::Fail(reason))
    }
}

pub fn repository(path: &Path) -> io::Result<PathBuf> {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    env::set_current_dir(path)?;
    env::current_dir()
}
pub fn skip(case: Case, linux: bool, root: bool) -> Option<&'static str> {
    match case {
        Case::Signal if !linux => Some("Linux ptrace behavior"),
        Case::Sudo if !linux => Some("Linux sudo ptrace behavior"),
        Case::Sudo if root => Some("root attaches directly; sudo path needs a non-root runner"),
        _ => None,
    }
}

pub fn run(repo: &Path, case: Case) -> Report {
    let mut report = Report::default();
    let dir = match tempfile::Builder::new()
        .prefix("runner-diagnostics-")
        .tempdir()
    {
        Ok(d) => d,
        Err(e) => {
            report.errors.push(e);
            return report;
        }
    };
    let result = dir
        .path()
        .canonicalize()
        .map_err(Problem::from)
        .and_then(|root| check(repo, &root, case));
    match result {
        Err(Problem::Fail(reason)) => report.failure = Some(reason.into()),
        Err(Problem::Error(err)) => report.errors.push(err),
        Ok(()) => {}
    }
    if let Err(e) = dir.close() {
        report.errors.push(e);
    }
    report
}

fn check(repo: &Path, dir: &Path, case: Case) -> Verdict {
    let subject = if case == Case::Dispatch {
        "tools/scripts/worktree/lean_pr_cache.py"
    } else {
        WRAPPER
    };
    if !repo.join(subject).metadata()?.is_file() {
        return Err(io::Error::other("subject must be a regular file").into());
    }
    match case {
        Case::Disabled | Case::Enabled => wrappers(repo, dir, case == Case::Enabled),
        Case::NonLinux => {
            let mut cmd = process::internal("darwin")?;
            cmd.env(OPT, "true").env("PATH", dir);
            let (_, output) = process::capture(&mut cmd, SECONDS, false)?;
            require(output.status.code() == Some(7), "non-Linux business exit")?;
            let entries = records(&output.stdout)?;
            require(
                entries
                    .first()
                    .and_then(|e| e.get("reason"))
                    .is_some_and(|r| r == "linux-only"),
                "missing linux-only reason",
            )
        }
        Case::Signal | Case::Sudo => {
            #[cfg(target_os = "linux")]
            return crate::linux::observe(dir, case == Case::Sudo);
            #[cfg(not(target_os = "linux"))]
            unreachable!()
        }
        _ => api::invoke(case, dir),
    }
}

fn wrappers(repo: &Path, dir: &Path, enabled: bool) -> Verdict {
    let python = process::executable("python3")?;
    wrapper_calls(repo, dir, enabled, &python, |cmd| {
        process::capture(cmd, SECONDS, false)
    })
}

pub fn wrapper_calls(
    repo: &Path,
    dir: &Path,
    enabled: bool,
    python: &Path,
    mut observe: impl FnMut(&mut Command) -> io::Result<(u32, Output)>,
) -> Verdict {
    for setting in [None, Some("false"), Some("1"), Some("True"), Some("true")] {
        if (setting == Some("true")) != enabled {
            continue;
        }
        for code in [0, 7] {
            let mut cmd = Command::new(python);
            cmd.env("PATH", dir)
                .arg("-B")
                .arg(repo.join(WRAPPER))
                .arg("--")
                .arg(env::current_exe()?)
                .args([
                    "--fixture-process",
                    "echo",
                    &code.to_string(),
                    "literal space",
                    "$(literal)",
                ]);
            if let Some(value) = setting {
                cmd.env(OPT, value);
            } else {
                cmd.env_remove(OPT);
            }
            let (pid, out) = observe(&mut cmd)?;
            verify_wrapper(pid, code, enabled, &out)?;
        }
    }
    Ok(())
}
pub fn records(bytes: &[u8]) -> io::Result<Vec<Value>> {
    let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
    text.lines()
        .filter_map(|s| s.strip_prefix("RUNNER_DIAGNOSTICS "))
        .map(|body| serde_json::from_str(body).map_err(io::Error::other))
        .collect()
}

// Only for equality assertions. IDs used for process probes still require integers.
pub fn reported_pid(value: &Value) -> Option<u32> {
    match value {
        Value::Bool(b) => Some(u32::from(*b)),
        Value::Number(n) if n.is_f64() => {
            // Every u32 is exactly representable. Reject truncation and saturation.
            let observed = n.as_f64()?;
            let pid = observed as u32;
            (f64::from(pid) == observed).then_some(pid)
        }
        Value::Number(n) => n.as_u64()?.try_into().ok(),
        _ => None,
    }
}

pub fn verify_wrapper(pid: u32, code: i32, enabled: bool, out: &Output) -> Verdict {
    let status = out.status.code().unwrap_or(-1);
    require(status == code, "business exit changed")?;
    if enabled {
        require(
            policy::observed(
                code,
                status,
                records(&out.stdout)?.len(),
                policy::contains(&out.stderr, b"Traceback"),
            ),
            "missing observation or traceback",
        )
    } else {
        let value: Value = serde_json::from_slice(&out.stdout)?;
        let args = value.as_array().is_some_and(|array| {
            array.len() == 2 && array[1] == serde_json::json!(["literal space", "$(literal)"])
        });
        require(
            policy::transparent(
                code,
                status,
                pid,
                reported_pid(&value[0]),
                args,
                out.stderr.len(),
            ),
            "disabled exec changed PID, arguments or stderr",
        )
    }
}
