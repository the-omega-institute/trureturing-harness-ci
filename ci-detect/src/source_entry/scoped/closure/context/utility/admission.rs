//! UtilityAdmissionRule.Evaluate. Template findings belong between the
//! information check and the first pin pass, even for an empty selection.
use super::{
    DeltaRuleContext, Step, classification, freeze, frozen_owner, process, raw_header, selection,
    test_path, validation, wide,
};
use crate::source_entry::{
    Result,
    scoped::{AuthenticatedModule, Finding, utility},
};
use indexmap::IndexMap;
use std::path::Path;

pub(super) type Files = IndexMap<String, AuthenticatedModule>;

fn pin(path: &str) -> bool {
    selection::route(&wide(path), false) == Step::FirstPinBase
}

fn observation(path: &str, decl: Option<&utility::Declaration<'_>>) -> Finding {
    let (kind, basis, target) =
        decl.map_or(("unparsed", "n/a", "n/a"), |d| (d.kind, d.basis, d.target));
    Finding::new(
        path,
        &format!(
            "UTILITY-OBSERVED module={path} kind={kind} basis={basis} target={target} semantics=unverified-by-machine"
        ),
        Some(0),
    )
}

impl DeltaRuleContext<'_> {
    pub fn utility_findings(&self, files: &Files, managed: &Path) -> Result<Vec<Finding>> {
        let mut findings = Vec::new();
        let paths = self.changes().raw();
        let mut sorted: Vec<_> = paths.keys().collect();
        sorted.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        for path in sorted {
            if test_path(self, path, true)? {
                findings.push(Finding::new(
                    path,
                    &format!("UTILITY-RATCHET module={path}"),
                    None,
                ));
            }
        }

        for path in paths.keys() {
            if !test_path(self, path, false)? || pin(path) {
                continue;
            }
            if let Some(errors) = files
                .get(path)
                .and_then(|f| f.row().information_registration_errors.as_ref())
            {
                for error in errors {
                    findings.push(Finding::new(path, error, None));
                }
            } else {
                findings.push(Finding::new(
                    path,
                    &format!("INFORMATION-REGISTRATION-EVIDENCE-MISSING module={path}"),
                    None,
                ));
            }
        }
        findings.extend(super::templates::evaluate(self, files)?);

        // Keep insertion order for the service request. A first pin upgrades
        // an existing module without moving it or checking information twice.
        let mut modules: IndexMap<&str, bool> = IndexMap::new();
        for path in paths.keys() {
            if !test_path(self, path, false)? {
                continue;
            }
            if !pin(path) {
                modules.entry(path).or_insert(false);
            } else if let Some(module) = frozen_owner(path) {
                modules.insert(module, true);
            } else {
                findings.push(Finding::new(
                    path,
                    &format!(
                        "UTILITY-INPUT-UNKNOWN module={path} reason=invalid-frozen-state-path"
                    ),
                    None,
                ));
            }
        }

        let mut decisions = freeze::evaluate(self.current, &modules, files, managed)?;
        modules.sort_by(|a, _, b, _| a.encode_utf16().cmp(b.encode_utf16()));
        for (path, _) in modules {
            classification::evaluate(self, path, &mut findings)?;
            let Some(header) = self
                .current
                .files
                .get(path)
                .map(|f| process::strict(f.bytes()))
                .transpose()?
                .and_then(|s| raw_header(s, false))
            else {
                findings.push(observation(path, None));
                findings.push(Finding::new(
                    path,
                    &format!("UTILITY-MISSING module={path}"),
                    None,
                ));
                continue;
            };
            let parsed = header.and_then(utility::admission);
            let error = if let Some(reply) = decisions.remove(path) {
                reply
            } else if let Some(d) = &parsed {
                validation::changed(self.current, files, path, d)?
            } else {
                let code = if matches!(header, None | Some("EDIT-ME")) {
                    "MISSING"
                } else {
                    "SYNTAX"
                };
                Some(format!("UTILITY-{code} module={path}"))
            };
            findings.push(observation(path, parsed.as_ref()));
            if let Some(message) = error {
                findings.push(Finding::new(path, &message, None));
            }
        }
        Ok(findings)
    }
}
