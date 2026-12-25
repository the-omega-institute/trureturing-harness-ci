//! Shared current and delta prerequisites. The original snapshot owns policy
//! and closure validation. Retained Inspector sources affect planning only.
use super::{
    AuthenticatedModule, Delta, Inputs, LeanPlan, Module, Options, Output, Reports, Result,
    ScribeEmission, bootstrap::Profile, manifest, reports, snapshot::Snapshot, timed,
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
pub use context::{DeltaRule, DeltaRuleContext, scan_candidate_surface};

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

/// One synchronous Scribe invocation. Selection captures the original inputs
/// for the two optional projection calls. Verification may read authenticated
/// material only during its call. The resulting records belong to Rust.
pub trait ScopedScribe {
    fn select(
        &self,
        inputs: &Inputs,
        paths: &IndexSet<String>,
    ) -> Result<IndexMap<String, Vec<String>>>;
    fn projection_affected(&self) -> Result<bool>;
    fn fixture_roots(&self) -> Result<Vec<String>>;
    fn verify(
        &self,
        request: Verification<'_>,
    ) -> std::result::Result<Vec<ScribeEmission>, ScribeFailure>;
    fn count(&self, source: &str) -> Result<[i32; 8]>;
    fn scan(&self, source: &str) -> Result<Vec<Vec<u16>>>;
}

impl Inputs {
    fn after_release(&self, output: Output, status: i32) -> Output {
        if crate::policy::dispatch::scribe_release_failed(output.exit, status) {
            self.failure("Scribe session release failed".into())
        } else {
            output
        }
    }
}

impl Options<'_> {
    /// Use the same Scribe session from planning through the selected rule pass.
    pub fn check_with_scribe(
        &self,
        root: &Path,
        managed: &Path,
        workspace: Option<&Path>,
        scribe: &impl ScopedScribe,
    ) -> Output {
        self.check_releasing(root, managed, workspace, scribe, || 0)
    }

    pub(in crate::source_entry) fn check_releasing(
        &self,
        root: &Path,
        managed: &Path,
        workspace: Option<&Path>,
        scribe: &impl ScopedScribe,
        release: impl FnOnce() -> i32,
    ) -> Output {
        let workspace = workspace.filter(|path| super::installed_report_workspace(path));
        // The launcher enables Inspector handoff for the installed session.
        // Keep the caller's environment and low-level options intact.
        let installed = Options {
            installed_handoff: true,
            base: self.base.as_deref().map(Into::into),
            ..*self
        };
        let scope = match installed.check_scope(
            root,
            managed,
            workspace,
            |inputs, paths| scribe.select(inputs, paths),
            |_| scribe.projection_affected(),
            |_| scribe.fixture_roots(),
        ) {
            Ok(scope) => scope,
            Err(output) => {
                // A refusal during planning or authentication owns the first error.
                release();
                return output;
            }
        };
        let output = scope.run_verified(
            managed,
            |request| scribe.verify(request),
            |emissions| {
                let rows: Vec<_> = emissions.iter().map(ScribeEmission::record).collect();
                scope.current_rules(managed, Some(&rows), |source| scribe.count(source))
            },
            |source| scribe.scan(source),
        );
        scope.inputs.after_release(output, release())
    }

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
