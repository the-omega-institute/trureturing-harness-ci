//! SL-025 reads only the original candidate's file keys. The changed paths
//! select the delta pass elsewhere and do not define its enumeration.
use super::{CheckedScope, DeltaRuleContext, Result, Snapshot};
use crate::{
    finding_order::blueprint_stems,
    git_release,
    policy::blueprint::StemStep,
    source_entry::scoped::{Finding, bootstrap},
};

#[cfg(test)]
mod tests;

const INVALID_QUERY: &str = "invalid native Blueprint skeleton query";
const INVALID_RESULT: &str = "invalid native Blueprint skeleton result";

impl CheckedScope {
    pub fn blueprint_current(&self) -> Result<Vec<Finding>> {
        findings(&self.inputs.current, None, bootstrap::is_protected)
    }
}

impl DeltaRuleContext<'_> {
    pub fn blueprint_delta(&self) -> Result<Vec<Finding>> {
        findings(self.current, Some(self), bootstrap::is_protected)
    }
}

fn findings(
    current: &Snapshot,
    delta: Option<&DeltaRuleContext<'_>>,
    mut protected: impl FnMut(&str) -> Result<bool>,
) -> Result<Vec<Finding>> {
    let names: Vec<Vec<u16>> = current
        .files
        .keys()
        .map(|s| s.encode_utf16().collect())
        .collect();
    let paths: Vec<_> = names.iter().map(Vec::as_slice).collect();
    let mut rows = Vec::new();
    let mut respond = |step: StemStep, index: usize, length: usize| -> Result<bool> {
        let (name, _) = current.files.get_index(index).ok_or(INVALID_QUERY)?;
        // The issued driver passes a UTF-16 stem length, never a byte offset.
        let markdown = || -> Result<String> {
            let stem = paths[index].get(..length).ok_or(INVALID_QUERY)?;
            Ok(String::from_utf16(stem).map_err(|_| INVALID_QUERY)? + ".md")
        };
        match step {
            StemStep::Protected => {
                if delta.is_none() && !git_release::valid(name) {
                    return Err("Invalid repository path. (Parameter 'value')".into());
                }
                protected(name)
            }
            StemStep::MarkdownAffected => {
                Ok(delta.ok_or(INVALID_QUERY)?.base_fact_affected(&markdown()?))
            }
            StemStep::SourceAffected => Ok(delta.ok_or(INVALID_QUERY)?.base_fact_affected(name)),
            StemStep::Paired => {
                let path = markdown()?;
                Ok(git_release::valid(&path) && current.files.contains_key(&path))
            }
            StemStep::InBaseline => Ok(git_release::valid(name)
                && delta
                    .ok_or(INVALID_QUERY)?
                    .baseline
                    .files
                    .contains_key(name)),
            // An implementation recheck alone cannot exempt candidate-only growth.
            StemStep::Changed => Ok(delta
                .ok_or(INVALID_QUERY)?
                .changes()
                .raw()
                .contains_key(name)),
            StemStep::ProtectedGrowth => Ok(git_release::valid(name) && protected(name)?),
            StemStep::MissingSource | StemStep::MissingProjection => {
                let message = if step == StemStep::MissingSource {
                    "Blueprint markdown has no matching .scribe.cs source"
                } else {
                    "Blueprint Scribe source has no matching .md projection"
                };
                rows.push(Finding::new(name, message, None));
                Ok(false)
            }
            StemStep::Skip => Err(INVALID_QUERY.into()),
        }
    };
    // Both drivers stop on the first failed query. Preserve its diagnostic
    // ahead of the driver's status and never publish a partial result.
    let mut failure = None;
    let mut visit =
        |step, index, length| respond(step, index, length).map_err(|error| failure = Some(error));
    let result = if delta.is_some() {
        blueprint_stems::delta(&paths, &mut visit)
    } else {
        blueprint_stems::current(&paths, &mut visit)
    };
    result.map_err(|()| failure.unwrap_or_else(|| INVALID_RESULT.into()))?;
    Ok(rows)
}
