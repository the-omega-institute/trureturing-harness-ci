//! Shared current and delta prerequisites. The original snapshot owns policy
//! and closure validation. Inspector supplements belong only to report loading.
use super::{
    AuthenticatedModule, Delta, Inputs, LeanPlan, Module, Options, Output, Reports, Result,
    bootstrap::Profile, manifest, reports, snapshot::Snapshot, timed,
};
use crate::policy::lean_closure;
use indexmap::{IndexMap, IndexSet};
use std::path::Path;

mod catalog;
pub use catalog::{Canonical, Finding, ScribeFailure, Verification};
mod context;
mod formula;
mod ledger;
mod structured;
pub use context::{DeltaRule, DeltaRuleContext};

/// A successful scope still needs the current or delta rule pass.
pub struct CheckedScope {
    inputs: Inputs,
    plan: LeanPlan,
    files: IndexMap<String, AuthenticatedModule>,
    policy: manifest::Policy,
    profile: Option<Profile>,
}

impl CheckedScope {
    /// SL-001 reads imports from the report and resolves targets in the current snapshot.
    pub fn current_stratum_imports(&self) -> Result<Vec<Finding>> {
        crate::finding_order::scoped_stratum_imports(
            &self.files,
            |file| &file.row().imports,
            |path| self.inputs.current.files.contains_key(path),
        )
    }

    /// SL-010 reads current headers in authenticated report order.
    pub fn current_generality(&self) -> Result<Vec<Finding>> {
        crate::lean_closure::scoped_generality(
            &self.files,
            |path| {
                let file = self.inputs.current.files.get(path).ok_or_else(|| {
                    format!("The given key '{path}' was not present in the dictionary.")
                })?;
                super::utility::generality(file.bytes())
            },
            |file| &file.row().imports,
        )
    }

    pub fn delta(&self) -> Option<Delta<'_>> {
        Some(
            self.profile
                .as_ref()?
                .view(&self.inputs.prepared.as_ref()?.changes),
        )
    }
    pub fn inputs(&self) -> &Inputs {
        &self.inputs
    }
    pub fn plan(&self) -> &LeanPlan {
        &self.plan
    }
    pub fn files(&self) -> &IndexMap<String, AuthenticatedModule> {
        &self.files
    }
    pub fn policy(&self) -> &manifest::Policy {
        &self.policy
    }
}

impl Options<'_> {
    /// The launcher filters the configured workspace. Scribe callbacks see the
    /// exact repository read used for propagation, including deleted paths.
    pub fn check_scope(
        &self,
        root: &Path,
        managed: &Path,
        workspace: Option<&Path>,
        select: impl FnOnce(&Inputs, &IndexSet<String>) -> Result<IndexMap<String, Vec<String>>>,
        local: impl FnOnce(&Inputs) -> Result<bool>,
        fixtures: impl FnOnce(&Inputs) -> Result<Vec<String>>,
    ) -> std::result::Result<CheckedScope, Output> {
        let inputs = self.read_repository(root, managed)?;
        let plan = inputs.plan(
            root,
            |paths| select(&inputs, paths),
            || local(&inputs),
            || fixtures(&inputs),
        )?;
        let reports = Reports {
            root,
            managed,
            workspace,
            manifest: self.reports,
            targets: &plan.targets,
        };
        let files = reports.read_loaded(&inputs)?;
        let policy = check_policy(
            &inputs,
            files.iter().map(|(path, file)| (path.as_str(), file.row())),
        )?;
        let profile = if self.delta {
            super::topology::check(&inputs, managed)?;
            let prepared = inputs
                .prepared
                .as_ref()
                .ok_or_else(|| inputs.failure("missing protected comparison".into()))?;
            Some(Profile::evaluate(&prepared.changes).map_err(|e| inputs.failure(e))?)
        } else {
            None
        };
        Ok(CheckedScope {
            inputs,
            plan,
            files,
            policy,
            profile,
        })
    }
}

fn check_policy<'a>(
    inputs: &Inputs,
    rows: impl Iterator<Item = (&'a str, &'a Module)>,
) -> std::result::Result<manifest::Policy, Output> {
    let snapshot = &inputs.current;
    let policy = timed("policy-load", || manifest::load(snapshot), |_| false)
        .map_err(|e| inputs.failure(e))?;
    timed("lean-closure", || validate(snapshot, rows), |_| false).map_err(|e| inputs.failure(e))?;
    Ok(policy)
}

fn nonblank(value: &str) -> bool {
    lean_closure::nonblank(&value.encode_utf16().collect::<Vec<_>>())
}

fn address(value: &str) -> bool {
    lean_closure::address(&value.encode_utf16().collect::<Vec<_>>())
}

fn validate<'a>(
    snapshot: &Snapshot,
    rows: impl Iterator<Item = (&'a str, &'a Module)>,
) -> Result<()> {
    // Scoped reports enumerate their own keys. No other module in the
    // snapshot can cause a missing-report failure in this pass.
    for (path, row) in rows {
        if !reports::member(path) {
            continue;
        }
        let file = snapshot.files.get(path);
        let available = file.is_some_and(|f| f.body.is_some());
        match lean_closure::prerequisites(file.is_some(), true, available) {
            0 => (),
            1 => {
                return Err(format!(
                    "Lean environment report source is missing for {path}."
                ));
            }
            3 => return Err(format!("Lean source bytes are unavailable for {path}.")),
            _ => return Err("invalid native Lean prerequisite result".into()),
        }
        // Statement IDs are required by the scoped decoder. Material reads
        // and axiom allowlisting are separate operations.
        if !row.imports.iter().all(|s| nonblank(s))
            || !row.declarations.iter().all(|d| {
                nonblank(&d.name)
                    && nonblank(&d.name_key)
                    && nonblank(&d.kind)
                    && address(&d.type_sha256)
                    && address(&d.statement_id)
                    && d.axioms.iter().all(|s| nonblank(s))
            })
        {
            return Err(format!("Lean environment report is malformed for {path}."));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
