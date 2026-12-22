//! The caller authenticates materials for the decoded rows. No row escapes
//! until the workspace verifier and the final agreement command succeed.
use super::{
    Bundle, Evidence, INVALID, Inputs, Output, Reports, Result, ScopedStep, capture, policy,
    process, provenance::stream, report_agreement,
};
use crate::source_entry::materials;
use indexmap::IndexMap;
use std::{path::Path, time::Duration};

/// Targets are the scope's canonical module names, in source path order.
/// Files retain the verified report iteration order, keyed by repository path.
struct Loaded<T> {
    pub targets: Vec<String>,
    pub files: IndexMap<String, T>,
}

impl Reports<'_> {
    pub fn read_loaded<T>(
        &self,
        inputs: &Inputs,
        mut authenticate: impl FnMut(
            &Path,
            &super::ReportScope<'_>,
            IndexMap<String, super::Module>,
        ) -> Result<IndexMap<String, T>>,
    ) -> std::result::Result<IndexMap<String, T>, Output> {
        let mut files = IndexMap::new();
        self.read(inputs, |bundle| {
            let copy = bundle.capture()?;
            let mut load = |bundle: &Bundle<'_>, path: &Path, roots: &[String]| {
                let scope = super::ReportScope::project(inputs, bundle.supplemental, roots)?;
                let bytes = super::body::read(path)?;
                let report = super::ReportBody::parse(&bytes)?;
                let rows = report.rows(&scope)?;
                let files = authenticate(path, &scope, rows)?;
                let targets = scope
                    .targets
                    .iter()
                    .map(|p| super::scope::module(p))
                    .collect();
                Ok(Loaded { targets, files })
            };
            let result = bundle.consume(self.root, &copy, &mut load, &mut files);
            copy.finish(result)
        })?;
        Ok(files.into_iter().map(|(p, (_, row))| (p, row)).collect())
    }
}

impl Bundle<'_> {
    fn consume<T>(
        &self,
        root: &Path,
        copy: &capture::Captured,
        load: &mut impl FnMut(&Bundle<'_>, &Path, &[String]) -> Result<Loaded<T>>,
        files: &mut IndexMap<String, (String, T)>,
    ) -> Result<Evidence> {
        let provenance = copy.provenance()?;
        let mut observed = Evidence::default();
        let mut origins: Option<&[u8]> = None;
        let mut loaded = None;
        let mut roots = Vec::new();
        let mut first = Vec::new();
        let mut rows = None;
        let mut current = None;
        let mut failure = None;
        let mut visit = |step, index: usize| -> Result<i32> {
            match step {
                ScopedStep::Roots => roots = self.roots(&provenance)?,
                ScopedStep::Load => loaded = Some(load(self, copy.path(), &roots)?),
                ScopedStep::Verify => {
                    let targets = &loaded.as_ref().ok_or(INVALID)?.targets;
                    self.verify(root, copy.path(), targets)?;
                }
                ScopedStep::Observe => observed.roots = std::mem::take(&mut roots),
                ScopedStep::Origins => {
                    origins = Some(materials::document_property(
                        stream(&provenance),
                        "module_origins",
                    )?);
                    let incoming = loaded.take().ok_or(INVALID)?.files;
                    let sources: Vec<_> = files.keys().chain(incoming.keys()).map(Some).collect();
                    if sources.len() > i32::MAX as usize {
                        return Err(INVALID.into());
                    }
                    let indices =
                        report_agreement::ordinal_indices(sources.into_iter()).ok_or(INVALID)?;
                    first = policy::scoped_module_rows(&indices, files.len()).ok_or(INVALID)?;
                    rows = Some(incoming.into_iter());
                    return Ok(first.len() as i32);
                }
                ScopedStep::Digest => {
                    let (path, row) = rows.as_mut().and_then(Iterator::next).ok_or(INVALID)?;
                    let digest = digest(origins.ok_or(INVALID)?, &path)?;
                    current = Some((path, (digest, row)));
                    return first.get(index).copied().ok_or_else(|| INVALID.to_owned());
                }
                ScopedStep::Retain => {
                    let (path, row) = current.take().ok_or(INVALID)?;
                    files.insert(path, row);
                }
                ScopedStep::Repeat => {
                    let (path, (digest, _)) = current.take().ok_or(INVALID)?;
                    let (_, (previous, _)) = files.get_index(index).ok_or(INVALID)?;
                    observed.repeated.push([path, previous.clone(), digest]);
                }
                _ => return Err(INVALID.into()),
            }
            Ok(0)
        };
        let result = report_agreement::drive(true, 0, 0, false, |step, index| {
            visit(step, index as usize).unwrap_or_else(|message| {
                failure = Some(message);
                -2
            })
        });
        result.map_err(|()| failure.unwrap_or_else(|| INVALID.to_owned()))?;
        Ok(observed)
    }

    fn verify(&self, root: &Path, report: &Path, targets: &[String]) -> Result<()> {
        let names = targets.join(" ");
        if names.trim().is_empty() {
            return Err("captured report has no explicit Lean target scope".into());
        }
        let full = crate::source_entry::changed::full_path(report)?;
        for suffix in capture::SUFFIXES {
            if !capture::file_exists(&capture::append_suffix(&full, suffix)) {
                return Err(format!(
                    "raw Lean report bundle is incomplete at {}{suffix}",
                    self.path.display()
                ));
            }
        }
        let bytes = full
            .metadata()
            .map_err(|e| crate::source_entry::read_error(&full, e))?
            .len();
        let budget = Duration::from_nanos(policy::scoped_verification_ticks(bytes) * 100);
        const LIMIT: usize = 64 * 1024 * 1024;
        let output = process::run_for(
            root,
            self.workspace.to_str().ok_or(INVALID)?,
            &[
                "--host-root",
                root.to_str().ok_or(INVALID)?,
                "verify-scoped",
                report.to_str().ok_or(INVALID)?,
                &names,
            ],
            &[],
            budget,
            process::Capture::Bounded(LIMIT),
            |r| process::bounded(r, LIMIT),
        )
        .map_err(|e| e.detail)?;
        if output.code != 0 {
            return Err(String::from_utf8_lossy(&output.error).trim().into());
        }
        Ok(())
    }
}

fn digest(origins: &[u8], path: &str) -> Result<String> {
    let module = super::scope::module(path);
    let row = materials::document_property(origins, &module)?;
    let token = materials::document_property(row, "report_sha256")?;
    materials::document_string(token)?.ok_or_else(|| "missing scoped report module digest".into())
}

#[cfg(test)]
mod tests;
