//! SL-023 consumes the records of a successful Scribe verification.
//! Verification owns selection, projection, node ordering and uniqueness.
use super::{Finding, Result};
use crate::{
    finding_order::blueprint_stems,
    policy::{blueprint, lean_closure},
};

/// Keep Scribe's UTF-16 code units and distinguish null from an empty value.
/// HasValidLatex is independent of whether the formula must be Lean-derived.
pub struct DescribeLatex<T> {
    pub node_id: T,
    pub definition_path: T,
    pub kind: Option<T>,
    pub has_valid_latex: bool,
    pub formula_provenance: Option<T>,
    pub projection_failure_reason: Option<T>,
}

pub type DescribeLatexRecord<'a> = DescribeLatex<&'a [u16]>;
pub type ScribeEmission = DescribeLatex<Vec<u16>>;

impl ScribeEmission {
    pub(super) fn record(&self) -> DescribeLatexRecord<'_> {
        DescribeLatexRecord {
            node_id: &self.node_id,
            definition_path: &self.definition_path,
            kind: self.kind.as_deref(),
            has_valid_latex: self.has_valid_latex,
            formula_provenance: self.formula_provenance.as_deref(),
            projection_failure_reason: self.projection_failure_reason.as_deref(),
        }
    }
}

fn requires_latex(kind: Option<&[u16]>) -> Result<bool> {
    let kind = kind.ok_or("Value cannot be null. (Parameter 'kind')")?;
    if !lean_closure::nonblank(kind) {
        return Err("The value cannot be an empty string or composed entirely of whitespace. (Parameter 'kind')".into());
    }
    Ok(blueprint::describe_required(
        kind,
        &b"theorem".map(u16::from),
        &b"proposition".map(u16::from),
        &b"lemma".map(u16::from),
    ))
}

/// Pass the verified DescribeLatexRecords, including an empty slice for
/// VerifiedScribeEmissions.Empty. None models an absent optional verifier.
/// A failed verification must propagate before this rule is invoked.
pub fn describe_latex(records: Option<&[DescribeLatexRecord<'_>]>) -> Result<Vec<Finding>> {
    let mut findings = Vec::new();
    for row in records.unwrap_or_default() {
        let required = requires_latex(row.kind)?;
        if let Some(message) = blueprint_stems::describe(
            row.node_id,
            row.formula_provenance.unwrap_or_default(),
            required,
            row.projection_failure_reason.is_some(),
        ) {
            i32::try_from(message.len()).map_err(|_| "invalid native Describe result")?;
            findings.push(Finding {
                path: Some(row.definition_path.to_vec()),
                message: Some(message),
                effect: Some(1), // AdmissionEffect.Block overrides the Observe descriptor.
            });
        }
    }
    Ok(findings)
}

#[cfg(test)]
mod tests;
