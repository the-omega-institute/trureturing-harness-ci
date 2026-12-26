//! First part of the delta rule pass, after topology and Bootstrap.
use super::{CheckedScope, Delta, Output, Path, Result, Snapshot, reports};
use crate::{coordinates, gid::semantic_path::frozen_owner, policy, source_entry::materials};
use std::collections::HashSet;

mod affected;
mod anchors;
mod badges;
mod blueprint;
mod content;
mod hearts;
mod hearts_delta;
mod judge;
mod literature;
mod manifests;
mod module_state;
mod narrative;
mod utility;
pub use affected::DeltaRule;
pub use judge::scan_candidate_surface;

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

    /// SL-001 evaluates all D5 import edges before the independent Reg boundary.
    pub fn registration_import_direction(
        &self,
        files: &indexmap::IndexMap<String, super::AuthenticatedModule>,
        root: &Path,
        managed: &Path,
    ) -> Result<Vec<super::Finding>> {
        use crate::source_entry::{process, reg::imports};
        let mut rows = crate::lean_closure::scoped_registration_imports(
            &self.baseline.files,
            &self.current.files,
            files,
            |file| file.bytes(),
            |bytes| imports::strict(process::strict(bytes)?),
            |file| &file.row().imports,
        )?;
        rows.extend(crate::source_entry::reg::evaluate(
            self.baseline,
            self.current,
            root,
            managed,
        )?);
        Ok(rows)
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
    /// SL-026 calls ScribeLegacyConstructorScanner.Count on selected Text only.
    /// The eight counts use ScribeLegacyConstructor order and belong to this file.
    pub fn scribe_legacy_constructor_budget(
        &self,
        mut count: impl FnMut(&str) -> Result<[i32; 8]>,
    ) -> Result<Vec<super::Finding>> {
        let files = &self.inputs.current.files;
        crate::finding_order::scoped_constructor_budget(files.keys(), |path| {
            if !files.contains_key(path) {
                return Ok(None);
            }
            let text = crate::source_entry::process::strict(files[path].bytes())?;
            count(text).map(Some)
        })
    }

    /// SL-012 uses the original snapshot, independent of scoped evidence.
    pub fn current_headers(&self) -> Result<Vec<super::Finding>> {
        use crate::{gid, source_entry::scoped::utility::header_gid};

        let files: Vec<_> = self
            .inputs
            .current
            .files
            .iter()
            .filter(|(path, _)| {
                policy::module_state::scope(&path.encode_utf16().collect::<Vec<_>>())
            })
            .collect();
        let mut rows = Vec::new();
        let mut failure = None;
        gid::evaluate_headers(
            files.len(),
            |i| Ok(files[i].0.encode_utf16().collect()),
            |i| header_gid(files[i].1.bytes()).map_err(|error| failure = Some(error)),
            |gid| Ok(gid.encode_utf16().collect()),
            |_, units| {
                let value = String::from_utf16(units).map_err(|_| ())?;
                Ok(gid::target_path(&value).is_some())
            },
            |i, message| {
                rows.push(super::Finding {
                    path: Some(files[i].0.encode_utf16().collect()),
                    message: Some(message.to_vec()),
                    effect: None,
                });
                Ok(())
            },
        )
        .map_err(|()| failure.unwrap_or_else(|| "invalid native canonical header result".into()))?;
        Ok(rows)
    }

    /// SL-004 inspects the original candidate, even with an empty scoped
    /// report. Mirrors reads File.Text, not the bounded header prefix.
    pub fn current_mirrors(&self) -> Result<Vec<super::Finding>> {
        use crate::{
            gid, git_release,
            policy::mirror::{self, Mirror},
            source_entry::{process, scoped::utility::mirror_fields},
        };

        const INVALID: &str = "invalid native mirror result";
        let current = &self.inputs.current;
        let mut rows = Vec::new();
        for (path, file) in &current.files {
            if !policy::module_state::scope(&path.encode_utf16().collect::<Vec<_>>()) {
                continue;
            }
            let header = mirror_fields(process::strict(file.bytes())?);
            for column in mirror::checks(header.is_some()) {
                let (blueprint, evidence) = header.ok_or(INVALID)?;
                let value = match column {
                    Mirror::Blueprint => blueprint,
                    Mirror::Evidence => evidence,
                };
                let message = gid::mirror_message(
                    column,
                    &value.encode_utf16().collect::<Vec<_>>(),
                    || Ok(gid::target_path(value).map(|p| p.encode_utf16().collect())),
                    |units| {
                        let target = String::from_utf16(units).map_err(|_| ())?;
                        Ok(git_release::valid(&target) && current.files.contains_key(&target))
                    },
                )
                .map_err(|()| INVALID)?;
                if let Some(message) = message {
                    rows.push(super::Finding {
                        path: Some(path.encode_utf16().collect()),
                        message: Some(message),
                        effect: None,
                    });
                }
            }
        }
        Ok(rows)
    }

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
