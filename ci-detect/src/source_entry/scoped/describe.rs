//! SL-023 consumes the records of a successful Scribe verification.
//! Verification owns selection, projection, node ordering and uniqueness.
use super::{Finding, Result};
use crate::{
    finding_order::blueprint_stems,
    policy::{blueprint, lean_closure},
};

/// Borrow the UTF-16 fields of a ScribeDescribeLatexRecord in emission order.
/// HasValidLatex is independent of whether the formula must be Lean-derived.
pub struct DescribeLatexRecord<'a> {
    pub node_id: &'a [u16],
    pub definition_path: &'a [u16],
    pub kind: Option<&'a [u16]>,
    pub has_valid_latex: bool,
    pub formula_provenance: Option<&'a [u16]>,
    pub projection_failure_reason: Option<&'a [u16]>,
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
