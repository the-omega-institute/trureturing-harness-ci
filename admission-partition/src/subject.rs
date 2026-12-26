//! The caller provides the CLI programs and the Actions module. The binding
//! exposes observations only. All assertions and fixture choices are Rust.
use crate::process;
use pyo3::{
    prelude::*,
    types::{PyCFunction, PyDict, PyTuple},
};
use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub type Platform = (&'static str, &'static str);

pub trait Subject {
    type Keys: Fields;
    fn command(&mut self, command: &mut Command) -> io::Result<Output>;
    fn load(&mut self, repo: &Path, platform: bool) -> io::Result<()>;
    fn keys(
        &mut self,
        root: &Path,
        env: &[(&str, &str)],
        platform: Option<Platform>,
    ) -> io::Result<Self::Keys>;
}

// Look up one field at a time. A later missing field must not mask an
// earlier failed assertion.
pub trait Fields {
    fn text(&self, path: &[&str]) -> io::Result<Option<String>>;
    fn truth(&self, name: &str) -> io::Result<bool>;
}

impl Fields for Py<PyAny> {
    fn text(&self, path: &[&str]) -> io::Result<Option<String>> {
        Python::attach(|py| -> PyResult<_> {
            let mut item = self.bind(py).clone();
            for &key in path {
                item = item.get_item(key)?;
            }
            Ok(item.extract::<String>().ok())
        })
        .map_err(io::Error::other)
    }

    fn truth(&self, name: &str) -> io::Result<bool> {
        Python::attach(|py| self.bind(py).get_item(name)?.is_truthy()).map_err(io::Error::other)
    }
}

#[derive(Default)]
pub struct External {
    module: Option<Py<PyAny>>,
    repo: PathBuf,
}

// Only the single-threaded installed runner enters the external subject.
// Restore the invocation directory even on a module or callback exception.
fn in_repo<T>(repo: &Path, call: impl FnOnce(Python<'_>) -> PyResult<T>) -> io::Result<T> {
    let original = std::env::current_dir()?;
    std::env::set_current_dir(repo)?;
    let result = Python::attach(call);
    std::env::set_current_dir(original)?;
    result.map_err(io::Error::other)
}

impl Subject for External {
    type Keys = Py<PyAny>;

    fn command(&mut self, command: &mut Command) -> io::Result<Output> {
        process::capture(command)
    }

    fn load(&mut self, repo: &Path, platform: bool) -> io::Result<()> {
        self.repo = repo.to_owned();
        self.module = None;
        let module = in_repo(repo, |py| {
            let dir = repo.join("tools/scripts/worktree");
            if platform {
                py.import("sys")?
                    .getattr("path")?
                    .call_method1("insert", (0, dir.as_os_str()))?;
                py.import("lean_cache")?;
            }
            let util = py.import("importlib.util")?;
            let spec = util.call_method1(
                "spec_from_file_location",
                ("lean_actions", dir.join("lean_actions.py")),
            )?;
            let module = util.call_method1("module_from_spec", (&spec,))?;
            spec.getattr("loader")?
                .call_method1("exec_module", (&module,))?;
            Ok(module.unbind())
        })?;
        self.module = Some(module);
        Ok(())
    }

    fn keys(
        &mut self,
        root: &Path,
        env: &[(&str, &str)],
        platform: Option<Platform>,
    ) -> io::Result<Self::Keys> {
        let module = self
            .module
            .as_ref()
            .ok_or_else(|| io::Error::other("Actions module unavailable"))?;
        in_repo(&self.repo, |py| {
            let path = py.import("pathlib")?.getattr("Path")?.call1((root,))?;
            let run = || {
                module
                    .bind(py)
                    .call_method1("actions_keys", (&path,))
                    .map(Bound::unbind)
            };
            let os = py.import("os")?;
            let local = os.getattr("environ")?.call_method0("copy")?;
            for &(key, value) in env {
                local.set_item(key, value)?;
            }
            // This subject reads os.environ. Keep overrides out of the
            // native environment inherited by subsequent child processes.
            scoped(&os, "environ", &local, || {
                let Some((system, machine)) = platform else {
                    return run();
                };
                let target = py.import("lean_cache")?.getattr("platform")?;
                let system = constant(py, system)?;
                let machine = constant(py, machine)?;
                scoped(&target, "system", &system, || {
                    scoped(&target, "machine", &machine, run)
                })
            })
        })
    }
}

fn constant<'py>(py: Python<'py>, value: &'static str) -> PyResult<Bound<'py, PyCFunction>> {
    PyCFunction::new_closure(
        py,
        None,
        None,
        move |_: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| value,
    )
}

fn scoped<T>(
    obj: &Bound<'_, PyAny>,
    name: &str,
    replacement: &Bound<'_, PyAny>,
    operation: impl FnOnce() -> PyResult<T>,
) -> PyResult<T> {
    let original = obj.getattr(name)?;
    obj.setattr(name, replacement)?;
    let result = operation();
    obj.setattr(name, original)?;
    result
}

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
