//! First part of the delta rule pass, after topology and Bootstrap.
use super::{CheckedScope, Delta, Output, Path, Result, Snapshot, reports};
use crate::{coordinates, gid::semantic_path::frozen_owner, policy, source_entry::materials};
use std::collections::HashSet;

mod affected;
mod badges;
mod blueprint;
mod utility;
pub use affected::DeltaRule;

pub struct DeltaRuleContext<'a> {
    delta: Delta<'a>,
    current: &'a Snapshot,
    baseline: &'a Snapshot,
    registered: HashSet<String>,
    implementation_changed: bool,
}

impl<'a> DeltaRuleContext<'a> {
    /// SL-003 counts the full candidate and touches directories from raw changes,
    /// including copy sources omitted from the planning manifest.
    pub fn delta_capacity(&self) -> Result<Vec<super::Finding>> {
        crate::source_entry::rules::delta_capacity(self.current, self.baseline, self.delta.raw())
    }

    pub fn changes(&self) -> &Delta<'a> {
        &self.delta
    }

    pub fn registered_inputs(&self) -> &HashSet<String> {
        &self.registered
    }

    pub fn implementation_changed(&self) -> bool {
        self.implementation_changed
    }

    /// SL-028 returns only Observe findings, in rule order.
    pub(crate) fn duplicate_advisory(
        &self,
        files: &indexmap::IndexMap<String, super::AuthenticatedModule>,
    ) -> Result<Vec<(String, String)>> {
        crate::duplicate_advisory::scoped_findings(
            self.changes().raw(),
            self.implementation_changed(),
            &self.current.files,
            files,
        )
    }

    pub fn base_fact_affected(&self, path: &str) -> bool {
        policy::base_fact_affected(
            self.implementation_changed,
            self.delta.raw().contains_key(path),
        )
    }

    /// SL-034 opts out of the general implementation recheck.
    pub fn module_state_affected(&self) -> bool {
        use policy::module_state::{self, Step};
        self.delta.raw().iter().any(|(path, &kind)| {
            module_state::select(
                true,
                kind == 0,
                module_state::scope(&path.encode_utf16().collect::<Vec<_>>()),
                Some(self.current.files.contains_key(path)),
                Some(self.baseline.files.contains_key(path)),
            ) == Step::Hit
        })
    }

    pub(super) fn create(
        delta: Delta<'a>,
        current: &'a Snapshot,
        baseline: &'a Snapshot,
        reported: impl Fn(&str) -> bool,
        managed: &Path,
    ) -> Result<Self> {
        // CreateScoped is used even without a report manifest. Inventory-only
        // files count as present here. Do not read any declaration materials.
        let evidence: Vec<_> = delta
            .raw()
            .iter()
            .map(|(path, &kind)| {
                let owner = frozen_owner(path).unwrap_or(path);
                policy::delta_evidence(
                    kind,
                    reports::member(owner),
                    current.files.contains_key(owner),
                    owner == path || current.files.contains_key(path),
                    reported(owner),
                )
            })
            .collect();
        if let Some(index) = policy::first_missing_input(&evidence) {
            let (path, _) = delta
                .raw()
                .get_index(index)
                .ok_or("invalid native evidence index")?;
            return Err(format!(
                "scoped Lean evidence is missing for changed input {path}"
            ));
        }

        let registered = materials::build_inputs(current, managed)?;
        let implementation_changed = delta.rule_inputs().any(|(path, _)| {
            coordinates::source_impact(path, 0, registered.contains(path)) & 1 != 0
        });
        Ok(Self {
            delta,
            current,
            baseline,
            registered,
            implementation_changed,
        })
    }
}

impl CheckedScope {
    pub fn current_capacity(&self, managed: &Path) -> Result<Vec<super::Finding>> {
        crate::source_entry::rules::current_capacity(&self.inputs.current, managed)
    }

    /// Construct inside the caller's rule-passes timing boundary. Current
    /// checks have no delta context and do not read the delta registration.
    pub fn delta_context(
        &self,
        managed: &Path,
    ) -> std::result::Result<Option<DeltaRuleContext<'_>>, Output> {
        self.delta()
            .map(|delta| {
                DeltaRuleContext::create(
                    delta,
                    &self.inputs.current,
                    self.inputs
                        .baseline
                        .as_ref()
                        .ok_or("missing protected snapshot")?,
                    |owner| self.files.contains_key(owner),
                    managed,
                )
            })
            .transpose()
            .map_err(|e| self.inputs.failure(e))
    }
}

#[cfg(test)]
mod duplicate_tests;
