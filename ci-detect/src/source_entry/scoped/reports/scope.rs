//! Derive the expected files from the projected repository, never from
//! imports or module names supplied in the report body.
use super::super::utility;
use super::{Inputs, Result, Sources, policy, registration};
use crate::source_entry::reg::imports;
use indexmap::{IndexMap, IndexSet};
use std::collections::{HashMap, HashSet};

pub struct ReportScope<'a> {
    /// Repository paths in StringComparer.Ordinal order.
    pub targets: Vec<String>,
    /// Only report modules are required rows. Registered dependencies may
    /// contribute more imports without becoming report rows themselves.
    pub paths: IndexSet<String>,
    files: IndexMap<&'a str, Option<&'a [u8]>>,
}

pub(in super::super) fn member(path: &str) -> bool {
    policy::lean_closure::report_member(
        path == "Trureturing.lean",
        path.starts_with("D5/"),
        path.starts_with("Reg/"),
        path.ends_with(".lean"),
    )
}

// LeanImportClosure.ModuleName does not strip the programming src/ prefix.
pub(super) fn module(path: &str) -> String {
    let stem = path
        .strip_prefix("tools/lean-inspector/")
        .or_else(|| path.strip_prefix("tools/lean-inspector-interface/"))
        .unwrap_or(path);
    stem.strip_suffix(".lean").unwrap_or(stem).replace('/', ".")
}

impl<'a> ReportScope<'a> {
    pub(super) fn project(
        inputs: &'a Inputs,
        extra: &'a Sources,
        roots: &[String],
    ) -> Result<Self> {
        let current = inputs
            .current
            .files
            .iter()
            .map(|(p, file)| (p.as_str(), file.body.as_deref()));
        let additional = extra
            .iter()
            .map(|(p, body)| (p.as_str(), Some(body.as_ref())));
        Self::create(current.chain(additional).collect(), roots)
    }

    /// None represents an inventory-only entry in the current snapshot.
    pub fn create(files: IndexMap<&'a str, Option<&'a [u8]>>, roots: &[String]) -> Result<Self> {
        use policy::lean_plan::{ReportImport, report_import};
        let mut targets = Vec::new();
        for root in roots {
            let path = format!("{}.lean", root.replace('.', "/"));
            if !policy::repository_path(&path.encode_utf16().collect::<Vec<_>>()) {
                return Err("Invalid repository path. (Parameter 'value')".into());
            }
            targets.push(path);
        }
        targets.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        targets.dedup();
        if targets.is_empty() {
            return Err(
                "scoped Lean report targets must be nonempty (Parameter 'requestedTargets')".into(),
            );
        }

        let dependencies = registration::select(&files)?;
        let mut modules = HashMap::new();
        for &path in files.keys() {
            if member(path) || dependencies.contains(path) {
                let name = module(path);
                if modules.insert(name.clone(), path).is_some() {
                    return Err(format!(
                        "An item with the same key has already been added. Key: {name}"
                    ));
                }
            }
        }

        let mut pending = Vec::new();
        for target in &targets {
            if !member(target) || !files.contains_key(target.as_str()) {
                return Err(format!(
                    "scoped Lean report target does not exist or is not a report module: {target}"
                ));
            }
            pending.push(target.clone());
        }
        let roots: HashSet<_> = targets.iter().collect();
        let mut paths = IndexSet::new();
        let mut visited = HashSet::new();
        while let Some(path) = pending.pop() {
            if !visited.insert(path.clone()) {
                continue;
            }
            if member(&path) {
                paths.insert(path.clone());
            }
            let Some(body) = files[path.as_str()] else {
                return Err(format!(
                    "scoped Lean report source bytes are unavailable: {path}"
                ));
            };
            let text = std::str::from_utf8(body)
                .map_err(|_| format!("Repository file must be strict UTF-8: {path}."))?;
            for reference in utility::paths(text, roots.contains(&path)) {
                if !files.contains_key(reference.as_str()) {
                    return Err(format!(
                        "scoped Lean report utility input source is missing: {reference}"
                    ));
                }
                pending.push(reference);
            }
            for import in imports::strict(text)? {
                let dependency = modules.get(&import);
                let owned = import == "Trureturing"
                    || import.starts_with("D5.")
                    || import.starts_with("Reg.");
                match report_import(dependency.is_some(), owned) {
                    ReportImport::Follow => {
                        pending.push((*dependency.ok_or(super::INVALID)?).to_owned())
                    }
                    ReportImport::Missing => {
                        return Err(format!(
                            "scoped Lean report import closure is missing module {import} imported by {path}"
                        ));
                    }
                    ReportImport::External => (),
                }
            }
        }
        Ok(Self {
            targets,
            paths,
            files,
        })
    }

    pub fn source(&self, path: &str) -> Option<&'a [u8]> {
        self.files.get(path).copied().flatten()
    }
}

#[cfg(test)]
mod tests;
