//! The report stage begins only once the caller has a successful Lean plan.
//! A bundle stays live through loading and verification. Only read_loaded
//! returns rows, once all reports have passed agreement.
mod body;
pub use body::{AuthenticatedModule, Declaration, Module, Refutation, ReportBody};
pub(super) use body::{JsonSink, read as read_shared};
mod capture;
mod provenance;
mod registration;
mod scope;
pub use scope::ReportScope;
pub(super) use scope::{member, module};
mod verified;
use super::{Inputs, Output, Result, Sources, timed};
use crate::{
    policy::{self, ScopedStep},
    report_agreement::{self, Request},
    source_entry::{changed, process},
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const INVALID: &str = "invalid native scoped report reader";
const WORKSPACE: &str = "scoped reports require an absolute TRURETURING_ADMISSION_REPORT_WORKSPACE";

pub struct Reports<'a> {
    pub root: &'a Path,
    pub managed: &'a Path,
    pub manifest: Option<&'a Path>,
    /// The launcher has already removed non-executable workspace settings.
    pub workspace: Option<&'a Path>,
    pub targets: &'a [String],
}

pub struct Bundle<'a> {
    pub path: &'a Path,
    pub workspace: &'a Path,
    pub requested: &'a BTreeSet<String>,
    pub supplemental: &'a Sources,
}

#[derive(Default)]
struct Evidence {
    roots: Vec<String>,
    repeated: Vec<[String; 3]>,
}

fn artifacts(root: &Path, manifest: Option<&Path>) -> Result<Vec<PathBuf>> {
    let Some(file) = manifest else {
        return Ok(Vec::new());
    };
    let paths = changed::read_manifest(file)?
        .into_iter()
        .map(|name| changed::full_path(&root.join(name)))
        .collect::<Result<Vec<_>>>()?;
    // Path equality drops a trailing slash. Ordinal file names retain it.
    let first = report_agreement::ordinal_indices(paths.iter().map(|p| Some(p.as_os_str())))
        .ok_or(INVALID)?;
    if !policy::scoped_artifacts_unique(&first) {
        return Err("duplicate artifact in scoped report manifest".into());
    }
    Ok(paths)
}

impl Reports<'_> {
    fn read(
        &self,
        inputs: &Inputs,
        capture: impl FnMut(Bundle<'_>) -> Result<Evidence>,
    ) -> std::result::Result<(), Output> {
        timed(
            "lean-report-load",
            || {
                self.dispatch(
                    || inputs.read_sources(inputs.reader(self.root, self.managed)),
                    capture,
                    |request| self.check_agreement(request),
                )
            },
            |_| false,
        )
        .map_err(|e| inputs.failure(e))
    }

    fn check_agreement(&self, request: &Request) -> Result<()> {
        let program = self.managed.with_file_name("trureturing-admission");
        let reply = process::helper(
            self.root,
            program
                .to_str()
                .ok_or("invalid admission executable path")?,
            &["report-agreement"],
            &serde_json::to_vec(request).map_err(|e| e.to_string())?,
            1024 * 1024,
        )?;
        if reply.code != 0 {
            return Err(process::strict(&reply.error)?.trim_end().to_owned());
        }
        Ok(())
    }

    fn dispatch(
        &self,
        mut project: impl FnMut() -> Result<Sources>,
        mut capture: impl FnMut(Bundle<'_>) -> Result<Evidence>,
        mut agreement: impl FnMut(&Request) -> Result<()>,
    ) -> Result<()> {
        let paths = artifacts(self.root, self.manifest)?;
        let mut request = Request {
            requested: self.targets.iter().cloned().collect(),
            ..Request::default()
        };
        let targets = request.requested.len();
        let mut extra = Sources::new();
        let mut workspace = None;
        let mut failure = None;
        let mut visit = |step, index: usize| -> Result<()> {
            match step {
                ScopedStep::Project => extra = project()?,
                ScopedStep::Workspace => {
                    workspace = Some(
                        self.workspace
                            .filter(|p| p.is_absolute())
                            .ok_or(WORKSPACE)?,
                    );
                }
                ScopedStep::Capture => {
                    let evidence = capture(Bundle {
                        path: paths.get(index).ok_or(INVALID)?,
                        workspace: workspace.take().ok_or(INVALID)?,
                        requested: &request.requested,
                        supplemental: &extra,
                    })?;
                    request.observed.extend(evidence.roots);
                    request.repeated.extend(evidence.repeated);
                }
                ScopedStep::Agreement => agreement(&request)?,
                _ => return Err(INVALID.into()),
            }
            Ok(())
        };
        let outcome =
            report_agreement::drive(
                false,
                paths.len(),
                targets,
                true,
                |step, index| match visit(step, index as usize) {
                    Ok(()) => 0,
                    Err(error) => {
                        failure = Some(error);
                        -2
                    }
                },
            );
        outcome.map_err(|()| failure.unwrap_or_else(|| INVALID.into()))
    }
}

#[cfg(test)]
mod tests;
