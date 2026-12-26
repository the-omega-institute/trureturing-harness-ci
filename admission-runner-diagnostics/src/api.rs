//! Bind the supplied modules in one-shot processes. No module or mock survives
//! a method. Rust constructs every input, double and expected observation.
use crate::{
    Case,
    fixture::{self, OPT, Problem, Verdict, WRAPPER, require},
    policy, process,
};
use pyo3::{
    exceptions::{PyAssertionError, PyInterruptedError, PyPermissionError, PyRuntimeError},
    prelude::*,
    types::{PyCFunction, PyDict, PyList, PyTuple},
};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    os::unix::fs::symlink,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
type Obj<'a> = Bound<'a, PyAny>;

pub fn invoke(case: Case, dir: &Path) -> Verdict {
    let name = crate::NAMED.iter().find(|(_, c)| *c == case).unwrap().0;
    if matches!(case, Case::Partial | Case::Missing) {
        symlink(env::current_exe()?, dir.join("strace"))?;
    }
    let mut cmd = process::internal("api")?;
    cmd.arg(name)
        .arg(dir)
        .env("PATH", dir)
        .env_remove("TRACER_START_FAILURE");
    if case == Case::Partial {
        cmd.env("TRACER_START_FAILURE", "1");
    }
    if case == Case::Console {
        // Pass observations from the closed-reader invocation, never a synthetic success.
        let mut broken = process::internal("broken-console")?;
        broken.env("PATH", dir);
        let (_, out) = process::capture(&mut broken, Duration::from_secs(5), true)?;
        require(
            out.status.code() == Some(7) && out.stderr.is_empty(),
            "closed console changed exit or stderr",
        )?;
        cmd.arg(out.status.code().unwrap().to_string())
            .arg(out.stderr.len().to_string());
    }
    let (_, out) = process::capture(&mut cmd, Duration::from_secs(15), false)?;
    // The live partial-start observer emits join records to the caller.
    // Like its emit(), a closed observer console cannot change the business exit.
    if case == Case::Partial {
        let _ = io::stdout().write_all(&out.stdout);
    }
    // An early successful exit of the subject is not a completed assertion.
    match out.status.code() {
        Some(0) if fs::read(dir.join("verdict")).is_ok_and(|bytes| bytes == name.as_bytes()) => {
            Ok(())
        }
        Some(1) => Err(Problem::Fail(match case {
            Case::Console => "partial console record or newline",
            Case::Missing => "missing, denied or early tracer exit",
            Case::Start | Case::Close => "observer failure changed exit, reason or redaction",
            Case::Dispatch => "unexpected dispatch inputs",
            Case::Memory => "unexpected memory sample",
            Case::Partial => "failed startup did not reap tracer",
            Case::Stale => "cleanup addressed stale identity",
            _ => "subject assertion",
        })),
        _ => Err(io::Error::other(format!(
            "subject API error: {}",
            String::from_utf8_lossy(&out.stderr)
        ))
        .into()),
    }
}

pub fn helper(role: &str, args: &[OsString]) -> io::Result<u8> {
    let result = Python::attach(|py| -> PyResult<bool> {
        let sys = py.import("sys")?;
        sys.setattr("dont_write_bytecode", true)?;
        if role == "api" && args.len() >= 2 {
            let case = crate::NAMED
                .iter()
                .find(|(n, _)| args[0] == *n)
                .ok_or_else(|| PyRuntimeError::new_err("unknown case"))?
                .1;
            let dir = Path::new(&args[1]);
            if case == Case::Dispatch {
                return dispatch(py);
            }
            let m = load(py)?;
            return match case {
                Case::Memory => memory(&m, dir),
                Case::Console if args.len() == 4 => console(
                    &m,
                    args[2].to_string_lossy().parse().unwrap_or(-1),
                    args[3].to_string_lossy().parse().unwrap_or(usize::MAX),
                ),
                Case::Partial => partial_start(&m),
                Case::Stale => stale(&m),
                Case::Missing | Case::Start | Case::Close => failure(&m, case),
                _ => Err(PyRuntimeError::new_err("unexpected API request")),
            };
        }
        let m = load(py)?;
        if role == "darwin" {
            let mut argv = vec![WRAPPER.into(), OsString::from("--")];
            argv.extend(business()?);
            sys.setattr("platform", "darwin")?;
            sys.setattr("argv", argv)?;
            m.call_method0("main")?;
            return Ok(false);
        }
        if role == "broken-console" {
            m.getattr("Observer")?.setattr("start", noop(py)?)?;
            let code = m
                .call_method1("observed", (business()?,))?
                .extract::<u8>()?;
            std::process::exit(code.into());
        }
        Ok(false)
    });
    Ok(match result {
        Ok(true) => {
            fs::write(
                Path::new(&args[1]).join("verdict"),
                args[0].as_encoded_bytes(),
            )?;
            0
        }
        Ok(false) => 1,
        Err(e) => Python::attach(|py| {
            // Do not echo private exception arguments from the observer.
            let _ = writeln!(
                io::stderr(),
                "{}",
                e.get_type(py)
                    .name()
                    .map_or_else(|_| "Exception".to_string(), |s| s.to_string())
            );
            if e.is_instance_of::<PyAssertionError>(py) {
                1
            } else {
                2
            }
        }),
    })
}
fn business() -> io::Result<Vec<OsString>> {
    Ok(vec![
        env::current_exe()?.into_os_string(),
        "--fixture-process".into(),
        "exit".into(),
    ])
}
fn load(py: Python<'_>) -> PyResult<Obj<'_>> {
    let util = py.import("importlib.util")?;
    let spec = util.call_method1(
        "spec_from_file_location",
        ("runner_diagnostics", env::current_dir()?.join(WRAPPER)),
    )?;
    let module = util.call_method1("module_from_spec", (&spec,))?;
    spec.getattr("loader")?
        .call_method1("exec_module", (&module,))?;
    Ok(module)
}

fn callback<F>(py: Python<'_>, f: F) -> PyResult<Bound<'_, PyCFunction>>
where
    F: Fn(&Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> + Send + Sync + 'static,
{
    PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| f(args),
    )
}
fn noop(py: Python<'_>) -> PyResult<Bound<'_, PyCFunction>> {
    callback(py, |args| Ok(args.py().None()))
}
fn path<'a>(py: Python<'a>, path: &Path) -> PyResult<Obj<'a>> {
    py.import("pathlib")?.getattr("Path")?.call1((path,))
}

fn dispatch(py: Python<'_>) -> PyResult<bool> {
    let repo = env::current_dir()?;
    py.import("sys")?.getattr("path")?.call_method1(
        "insert",
        (0, repo.join("tools/scripts/worktree").as_os_str()),
    )?;
    let cache = py.import("lean_pr_cache")?;
    let sha = "a".repeat(40);
    let reference = "refs/heads/dev";
    let identity = PyDict::new(py);
    identity.set_item("repository", "owner/repo")?;
    identity.set_item("target_ref", reference)?;
    identity.set_item("merge", &sha)?;
    let expected =
        format!(r#"{{"repository":"owner/repo","target_ref":"refs/heads/dev","merge":"{sha}"}}"#);
    let identity = identity.unbind();
    cache.setattr(
        "source_identity",
        callback(py, move |args| Ok(identity.clone_ref(args.py()).into_any()))?,
    )?;
    for key in ["validate_remote", "receipt"] {
        cache.setattr(key, noop(py)?)?;
    }
    cache.getattr("actions")?.setattr("output", noop(py)?)?;
    for setting in ["false", "true", "1", "True"] {
        let captured = Arc::new(Mutex::new(None));
        let last = captured.clone();
        cache.setattr(
            "api",
            callback(py, move |args| {
                *last.lock().unwrap() = Some(args.get_item(2)?.get_item("inputs")?.unbind());
                let result = PyDict::new(args.py());
                result.set_item("workflow_run_id", 123)?;
                Ok(result.into_any().unbind())
            })?,
        )?;
        py.import("os")?
            .getattr("environ")?
            .set_item(OPT, setting)?;
        cache.call_method1("dispatch", (path(py, &repo)?,))?;
        let inputs = captured
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| PyRuntimeError::new_err("missing API call"))?;
        let fields = inputs.bind(py).cast::<PyDict>()?;
        let equals = |key: &str, value: &str| -> PyResult<bool> {
            Ok(fields
                .get_item(key)?
                .is_some_and(|v| v.eq(value).unwrap_or(false)))
        };
        if !policy::dispatch(
            policy::exact(setting.as_bytes(), b"true"),
            fields.len(),
            equals("operation", "pr")?,
            equals("source_ref", reference)?,
            equals("source_sha", &sha)?,
            equals("pr_source", &expected)?,
            equals("runner_diagnostics", "true")?,
        ) {
            return Ok(false);
        }
    }
    Ok(true)
}

// Keep the expected integer only when the subject compares equal to it.
// Index conversion can accept unrelated objects and excludes equal floats.
pub fn integer_match(expected: i64, value: &Obj<'_>) -> PyResult<Option<i64>> {
    let equal = expected.into_pyobject(value.py())?.as_any().eq(value)?;
    Ok(equal.then_some(expected))
}

fn memory(m: &Obj<'_>, dir: &Path) -> PyResult<bool> {
    for (name, text) in [
        ("memory.current", "1234"),
        ("memory.max", "max"),
        ("memory.swap.current", "12"),
        ("memory.swap.max", "100"),
        ("memory.events", "low 0\noom 2\noom_kill 1\n"),
        (
            "memory.pressure",
            "some avg10=1.25 avg60=2.50 avg300=3.75 total=10\nfull avg10=0.25 avg60=0.50 avg300=0.75 total=5\n",
        ),
    ] {
        fs::write(dir.join(name), text)?;
    }
    let sample = m.call_method1("memory_sample", (path(m.py(), dir)?,))?;
    let events = sample.get_item("memory.events")?;
    let pressure = sample.get_item("memory.pressure")?;
    let some = pressure.get_item("some")?;
    Ok(policy::memory(
        integer_match(1234, &sample.get_item("memory.current")?)?,
        sample.get_item("memory.max")?.eq("max")?,
        integer_match(12, &sample.get_item("memory.swap.current")?)?,
        integer_match(2, &events.get_item("oom")?)?,
        integer_match(1, &events.get_item("oom_kill")?)?,
        some.get_item("avg10")?.eq(1.25)?,
        some.get_item("avg300")?.eq(3.75)?,
        integer_match(5, &pressure.get_item("full")?.get_item("total")?)?,
    ))
}

fn console(m: &Obj<'_>, status: i32, stderr: usize) -> PyResult<bool> {
    let py = m.py();
    let output = Arc::new(Mutex::new(Vec::new()));
    let writes = output.clone();
    let calls = AtomicUsize::new(0);
    m.getattr("os")?.setattr(
        "write",
        callback(py, move |args| {
            if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                return Err(PyInterruptedError::new_err(()));
            }
            let data = args.get_item(1)?;
            let bytes = data.extract::<&[u8]>()?;
            let n = bytes.len().min(3);
            writes.lock().unwrap().extend_from_slice(&bytes[..n]);
            Ok(n.into_pyobject(args.py())?.into_any().unbind())
        })?,
    )?;
    let kw = PyDict::new(py);
    kw.set_item("si_pid", 123)?;
    m.call_method("emit", ("signal",), Some(&kw))?;
    let text = output.lock().unwrap();
    let records = fixture::records(&text)?;
    let sender = records
        .first()
        .and_then(|r| fixture::reported_pid(&r["si_pid"]));
    Ok(policy::console(
        status,
        stderr,
        sender,
        text.ends_with(b"\n"),
    ))
}

fn identity(py: Python<'_>, pid: u32, ppid: u32, start: u32) -> PyResult<Bound<'_, PyDict>> {
    let d = PyDict::new(py);
    d.set_item("name", "strace")?;
    for (key, value) in [
        ("pid", pid),
        ("ppid", ppid),
        ("pgid", pid),
        ("sid", pid),
        ("starttime", start),
    ] {
        d.set_item(key, value)?;
    }
    Ok(d)
}

fn counter<'a>(os: &Obj<'a>, name: &str) -> PyResult<Arc<AtomicUsize>> {
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    os.setattr(
        name,
        callback(os.py(), move |args| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(args.py().None())
        })?,
    )?;
    Ok(count)
}
fn stale(m: &Obj<'_>) -> PyResult<bool> {
    let py = m.py();
    let os = m.getattr("os")?;
    let group_calls = counter(&os, "killpg")?;
    let pid_calls = counter(&os, "kill")?;
    let process = py.import("types")?.getattr("SimpleNamespace")?.call0()?;
    process.setattr("pid", 123)?;
    process.setattr("poll", noop(py)?)?;
    let record = identity(py, 123, 12, 5)?;
    for (field, value) in [("starttime", 6), ("pgid", 456), ("sid", 456)] {
        let changed = record.copy()?;
        changed.set_item(field, value)?;
        let d = changed.unbind();
        m.setattr(
            "identity",
            callback(py, move |a| Ok(d.clone_ref(a.py()).into_any()))?,
        )?;
        m.call_method1("own_group", (&process, &record, libc::SIGTERM))?;
        if group_calls.load(Ordering::Relaxed) > 0 {
            return Ok(false);
        }
    }
    m.setattr(
        "identity",
        callback(py, |args| {
            Ok(identity(args.py(), 123, 12, 6)?.into_any().unbind())
        })?,
    )?;
    let stopped = m.call_method1("stop_privileged_tracer", (123, 5, libc::SIGTERM))?;
    Ok(stopped.is_instance_of::<PyList>()
        && policy::no_stale_signal(
            group_calls.load(Ordering::Relaxed),
            stopped.len()?,
            pid_calls.load(Ordering::Relaxed),
        ))
}

fn partial_start(m: &Obj<'_>) -> PyResult<bool> {
    let py = m.py();
    let observer = m.getattr("Observer")?.call0()?;
    let worker = PyDict::new(py);
    worker.set_item("pid", std::process::id())?;
    m.setattr(
        "identity",
        callback(py, |args| {
            let pid = args.get_item(0)?.extract()?;
            Ok(identity(args.py(), pid, std::process::id(), 1)?
                .into_any()
                .unbind())
        })?,
    )?;
    m.getattr("threading")?.getattr("Thread")?.setattr(
        "start",
        callback(py, |_| Err(PyRuntimeError::new_err("thread-start")))?,
    )?;
    let result = observer.call_method1("start_trace", (worker, PyList::empty(py)));
    let raised = match result {
        Err(e) if !e.is_instance_of::<PyRuntimeError>(py) => return Err(e),
        other => other.is_err(),
    };
    let child = observer.getattr("tracer")?;
    let pid = child.getattr("pid")?.extract()?;
    let close = observer.call_method0("close");
    let returned = !child.getattr("returncode")?.is_none();
    let gone = process::gone(pid)?;
    if !gone {
        // A failed subject must not leave the actual sleeping double behind.
        child.call_method0("kill")?;
        child.call_method0("wait")?;
    }
    close?;
    Ok(policy::startup_rollback(raised, returned, gone))
}

fn failure(m: &Obj<'_>, case: Case) -> PyResult<bool> {
    let py = m.py();
    let observer = m.getattr("Observer")?;
    if case == Case::Start {
        observer.setattr(
            "start",
            callback(py, |_| Err(PyRuntimeError::new_err("PRIVATE_ENV")))?,
        )?;
    } else if case == Case::Close {
        observer.setattr("start", noop(py)?)?;
        observer.setattr(
            "close",
            callback(py, |_| Err(PyPermissionError::new_err("PRIVATE_ENV")))?,
        )?;
    } else {
        m.setattr(
            "worker_ancestor",
            callback(py, |args| {
                let d = identity(
                    args.py(),
                    std::process::id(),
                    unsafe { libc::getppid() } as u32,
                    0,
                )?;
                d.set_item("name", "Runner.Worker")?;
                d.set_item("pgid", 0)?;
                d.set_item("sid", 0)?;
                Ok(d.into_any().unbind())
            })?,
        )?;
    }
    for installed in [false, true] {
        if case == Case::Missing {
            let fake = env::var_os("PATH")
                .map(std::path::PathBuf::from)
                .unwrap()
                .join("strace");
            m.getattr("shutil")?.setattr(
                "which",
                callback(py, move |a| {
                    if installed && a.get_item(0)?.eq("strace")? {
                        Ok(fake.as_os_str().into_pyobject(a.py())?.into_any().unbind())
                    } else {
                        Ok(a.py().None())
                    }
                })?,
            )?;
        }
        let out = Arc::new(Mutex::new(Vec::new()));
        let writes = out.clone();
        m.getattr("os")?.setattr(
            "write",
            callback(py, move |a| {
                let data = a.get_item(1)?;
                let bytes = data.extract::<&[u8]>()?;
                let mut output = writes.lock().unwrap();
                output.extend_from_slice(bytes);
                output.push(b'\n');
                Ok(bytes.len().into_pyobject(a.py())?.into_any().unbind())
            })?,
        )?;
        if !m.call_method1("observed", (business()?,))?.eq(7)? {
            return Ok(false);
        }
        let text = out.lock().unwrap();
        if !diagnostics(case, installed, &text) {
            return Ok(false);
        }
        if case != Case::Missing {
            break;
        }
    }
    Ok(true)
}

pub fn diagnostics(case: Case, installed: bool, text: &[u8]) -> bool {
    let reason = match case {
        Case::Start => "observer-start",
        Case::Close => "observer-close",
        _ if installed => "ptrace-or-strace-capability",
        _ => "strace-not-installed",
    };
    let has = |needle: &str| policy::contains(text, needle.as_bytes());
    let ok = policy::redaction(
        has("PRIVATE_ENV"),
        has(&format!(r#""reason": "{reason}""#)),
        case != Case::Close,
        has(r#""sampler_alive": false"#),
    );
    policy::denied(
        installed,
        ok,
        has(r#""exit_code": 23"#),
        has(r#""reader_alive": false"#),
    )
}
