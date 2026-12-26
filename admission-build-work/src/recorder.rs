//! The input is the external recorder. The driver never loads a test module.
use crate::{policy, process};
use pyo3::{
    exceptions::PyAssertionError,
    prelude::*,
    types::{PyCFunction, PyDict, PyTuple},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

pub enum Request<'a> {
    Command(&'a mut Command),
    Direct {
        repo: &'a Path,
        root: &'a Path,
        logs: &'a Path,
        fact: &'a Path,
        previous: &'a [u8],
    },
}

pub enum Observation {
    Completed(Output),
    Replaced(usize),
    Assertion(String),
}

pub fn execute(request: Request<'_>) -> io::Result<Observation> {
    match request {
        Request::Command(cmd) => process::capture(cmd).map(Observation::Completed),
        Request::Direct {
            repo,
            root,
            logs,
            fact,
            previous,
        } => {
            // This is the last invocation of the single-threaded command.
            let original = std::env::current_dir()?;
            std::env::set_current_dir(repo)?;
            let result = Python::attach(|py| match direct(py, root, logs, fact, previous) {
                Ok(count) => Ok(Observation::Replaced(count)),
                Err(e) if e.is_instance_of::<PyAssertionError>(py) => {
                    Ok(Observation::Assertion(e.to_string()))
                }
                Err(e) => Err(io::Error::other(e.to_string())),
            });
            std::env::set_current_dir(original)?;
            result
        }
    }
}

// Observe the destination synchronously. Checking the resulting file or
// polling the directory would miss an unlink just before replacement.
fn direct(
    py: Python<'_>,
    root: &Path,
    logs: &Path,
    fact: &Path,
    previous: &[u8],
) -> PyResult<usize> {
    let path = py.import("pathlib")?.getattr("Path")?;
    let recorder = py
        .import("runpy")?
        .call_method1("run_path", (root.join("build_work.py"),))?
        .get_item("record")?;
    let args = (
        path.call1((root,))?,
        path.call1((logs,))?,
        path.call1((fact,))?,
        "report",
    );
    let original = path.getattr("replace")?;
    let replace = original.clone().unbind();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let expected = previous.to_owned();
    let hook = PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>,
              kwargs: Option<&Bound<'_, PyDict>>|
              -> PyResult<Py<PyAny>> {
            seen.fetch_add(1, Ordering::Relaxed);
            let destination = if args.len() == 2 {
                args.get_item(1)?
            } else {
                kwargs
                    .and_then(|kw| kw.get_item("target").ok().flatten())
                    .ok_or_else(|| PyAssertionError::new_err("missing replacement destination"))?
            };
            let address: PathBuf = destination.extract()?;
            let regular = address.is_file();
            let bytes = if regular {
                fs::read(&address)?
            } else {
                Vec::new()
            };
            if !policy::prior(regular, &bytes, &expected) {
                return Err(PyAssertionError::new_err(if regular {
                    "work fact changed before replacement"
                } else {
                    "work fact disappeared before replacement"
                }));
            }
            Ok(replace.bind(args.py()).call(args, kwargs)?.unbind())
        },
    )?;
    // partialmethod gives the Rust callback the bound source Path. The patch
    // lives only for this direct call in the single-threaded suite runner.
    let descriptor = py
        .import("functools")?
        .call_method1("partialmethod", (hook,))?;
    path.setattr("replace", descriptor)?;
    let result = recorder.call1(args);
    path.setattr("replace", original)?;
    result?;
    Ok(calls.load(Ordering::Relaxed))
}

// The final direct call writes to the caller's stdout. A failed flush
// overrides the suite exit just as a failed stderr report does. Do not
// initialize the external runtime if invocation stopped before that call.
pub fn flush_output() -> io::Result<()> {
    Python::try_attach(|py| -> PyResult<()> {
        let out = py.import("sys")?.getattr("stdout")?;
        if !out.is_none() {
            out.call_method0("flush")?;
        }
        Ok(())
    })
    .unwrap_or(Ok(()))
    .map_err(io::Error::other)
}
