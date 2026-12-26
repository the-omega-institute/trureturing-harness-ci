//! Delta checks read the original current snapshot. The author preflight
//! supplies working text independently and shares only the text scanner.
//! Neither shell words nor workflow documents are executed.
use super::{DeltaRuleContext, Result, Snapshot};
use crate::{
    finding_order::judge_inputs::materialize,
    gid::semantic_path,
    policy::judge_inputs::Step,
    source_entry::{process, scoped::Finding},
};

mod arguments;
mod author;
pub use author::scan_candidate_surface;
mod shell;
#[cfg(test)]
mod tests;
mod yaml;

const SUFFIX: &str = " (SL-030, CLAUDE.md rule 19: base data enters the candidate judge through its snapshot reader)";
const INVALID: &str = "invalid native judge inputs result";

impl DeltaRuleContext<'_> {
    pub fn judge_surface_revision_materialization(&self) -> Result<Vec<Finding>> {
        findings(
            self.current,
            |path| semantic_path::historical(path) >= 2,
            |path| self.base_fact_affected(path),
        )
    }
}

fn scan_text(step: Step, text: &str) -> Result<Vec<Vec<u16>>> {
    let mut messages = Vec::new();
    match step {
        Step::Yaml => yaml::scan(text, &mut messages)?,
        Step::Shell => shell::scan(text, 1, &mut messages)?,
        _ => return Err(INVALID.into()),
    }
    Ok(messages)
}

fn findings(
    snapshot: &Snapshot,
    opaque: impl Fn(&str) -> bool,
    affected: impl Fn(&str) -> bool,
) -> Result<Vec<Finding>> {
    i32::try_from(snapshot.files.len()).map_err(|_| INVALID)?;
    let paths: Vec<Vec<_>> = snapshot
        .files
        .keys()
        .map(|s| s.encode_utf16().collect())
        .collect();
    let names: Vec<_> = paths.iter().map(Vec::as_slice).collect();
    let mut rows = Vec::new();
    let mut failure = None;
    let mut answer = |step: Step, i: i32| -> Result<i32> {
        let (path, entry) = snapshot
            .files
            .get_index(i as usize)
            .ok_or("invalid native judge inputs query")?;
        match step {
            Step::Opaque => return Ok(opaque(path).into()),
            Step::Affected => return Ok(affected(path).into()),
            Step::Yaml | Step::Shell => {
                let text = process::strict(entry.bytes())?;
                let messages = scan_text(step, text)?;
                rows.extend(messages.into_iter().map(|msg| Finding {
                    path: Some(path.encode_utf16().collect()),
                    message: Some(msg),
                    effect: None,
                }));
            }
            _ => return Err("invalid native judge inputs query".into()),
        }
        Ok(0)
    };
    materialize(&names, |step, i| {
        answer(step, i).unwrap_or_else(|e| {
            failure = Some(e);
            -1
        })
    })
    .map_err(|()| failure.unwrap_or_else(|| INVALID.to_owned()))?;
    Ok(rows)
}
