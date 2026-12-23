//! Current SL-008. Authorization is checked before collecting the pins.
//! Only the selected report supplies candidate kernel facts.
use super::{
    CheckedScope, Result, Snapshot,
    module_state::{self, State},
};
use crate::{
    finding_order::run_frozen,
    gid::semantic_path::frozen_owner,
    policy::{
        frozen::{self, Step},
        hearts_delta,
    },
    source_entry::{
        frozen_record::{Record, module_pin},
        process,
        scoped::{AuthenticatedModule, Finding},
    },
};
use indexmap::IndexMap;
use std::collections::HashMap;

mod authorization;
#[cfg(test)]
mod tests;

const INVALID: &str = "invalid native frozen state result";
const INVALID_HEARTS: &str = "invalid native Hearts result";

impl CheckedScope {
    pub fn current_hearts(&self) -> Result<Vec<Finding>> {
        findings(&self.inputs.current, &self.files)
    }
}

// The shared driver rejects negative callback replies. Preserve the first
// exception ahead of its status, as in IssuedFrozen.Run.
fn run(
    authorization: bool,
    paths: &[&[u16]],
    mut visit: impl FnMut(Step, i32) -> Result<i32>,
) -> Result<i32> {
    let invalid = if authorization {
        INVALID_HEARTS
    } else {
        INVALID
    };
    i32::try_from(paths.len()).map_err(|_| invalid)?;
    let mut failure = None;
    run_frozen(authorization, paths, |step, i| match visit(step, i) {
        Ok(answer) => answer,
        Err(error) => {
            failure = Some(error);
            -1
        }
    })
    .map_err(|()| failure.unwrap_or_else(|| invalid.into()))
}

fn findings(
    current: &Snapshot,
    files: &IndexMap<String, AuthenticatedModule>,
) -> Result<Vec<Finding>> {
    let mut rows = Vec::new();
    let mut ledger_error = None;
    let status = run(true, &[], |step, _| match step {
        Step::Authorization => {
            if let Some(file) = current.files.get(authorization::PATH) {
                ledger_error = authorization::check(process::strict(file.bytes())?).err();
            }
            Ok(i32::from(ledger_error.is_none()))
        }
        Step::BadAuthorization => {
            rows.push(Finding::new(
                authorization::PATH,
                ledger_error.ok_or(INVALID_HEARTS)?,
                None,
            ));
            Ok(1)
        }
        _ => Err(INVALID_HEARTS.into()),
    })?;
    match status {
        0 if !rows.is_empty() => return Ok(rows),
        1 => (),
        _ => return Err(INVALID_HEARTS.into()),
    }

    let pins: Vec<_> = current
        .files
        .iter()
        .filter(|(p, _)| hearts_delta::under_frozen_root(&p.encode_utf16().collect::<Vec<_>>()))
        .collect();
    let names: Vec<Vec<u16>> = pins
        .iter()
        .map(|(p, _)| p.encode_utf16().collect())
        .collect();
    let paths: Vec<_> = names.iter().map(Vec::as_slice).collect();
    let mut states = HashMap::new();
    let mut owner = None;
    let mut loaded = None;
    let mut report = None;
    let mut error = None;
    let mut actual = None;
    let status = run(false, &paths, |step, index| {
        if step == Step::Resolve {
            module_state::resolve(current, files, |p, state| {
                states.insert(p, state);
            })?;
            return Ok(1);
        }
        let &(path, file) = pins.get(index as usize).ok_or(INVALID)?;
        let module = || owner.ok_or(INVALID);
        let record = || loaded.as_ref().ok_or(INVALID);
        let live = || report.ok_or(INVALID);
        let message = match step {
            Step::Path => {
                owner = frozen_owner(path);
                return Ok(i32::from(owner.is_some()));
            }
            Step::Record => match Record::current(path, file.bytes())? {
                Ok(value) => {
                    loaded = Some(value);
                    return Ok(1);
                }
                Err(message) => {
                    error = Some(message);
                    return Ok(0);
                }
            },
            Step::Module => return Ok(i32::from(current.files.contains_key(module()?))),
            Step::Scoped => return Ok(1),
            Step::Owner => return Ok(i32::from(files.contains_key(module()?))),
            Step::State => {
                return Ok(match states.get(module()?) {
                    None => 0,
                    Some(State::Closed) => 1,
                    Some(State::Open) => 2,
                    Some(State::Tail) => 3,
                });
            }
            Step::Report => {
                report = files.get(module()?).map(AuthenticatedModule::row);
                return Ok(i32::from(report.is_some()));
            }
            Step::Inventory => return Ok(i32::from(record()?.has_inventory(live()?))),
            Step::Statements => {
                error = record()?.paired_error(live()?)?;
                return Ok(i32::from(error.is_none()));
            }
            Step::Pin => {
                let id = module_pin(module()?, live()?)?;
                let same = frozen::pin_matches(
                    &record()?.pin().encode_utf16().collect::<Vec<_>>(),
                    &id.encode_utf16().collect::<Vec<_>>(),
                );
                actual = Some(id);
                return Ok(i32::from(same));
            }
            Step::BadPath => "path must encode exactly one canonical repository Lean module".into(),
            Step::BadRecord | Step::StatementError => error.take().ok_or(INVALID)?,
            Step::MissingModule => format!("module {} does not exist", module()?),
            Step::NotClosed => {
                // TryGetValue assigns the enum default on a miss, even for Reg.
                let name = module()?;
                let state = match states.get(name) {
                    None | Some(State::Closed) => "Closed",
                    Some(State::Open) => "Open",
                    Some(State::Tail) => "Tail",
                };
                format!("module {name} has TruthState={state}, expected Closed")
            }
            Step::MissingReport => format!("module {} has no current Lean report", module()?),
            Step::InventoryMismatch => format!(
                "selector {} declaration list mismatch with current report",
                module()?
            ),
            Step::PinMismatch => format!(
                "selector {} pin mismatch: stored={} actual={}",
                module()?,
                record()?.pin(),
                actual.as_deref().ok_or(INVALID)?
            ),
            _ => return Err("invalid native frozen state step".into()),
        };
        rows.push(Finding::new(
            &format!("frozen state {path}"),
            &message,
            None,
        ));
        Ok(1)
    })?;
    if status != 0 {
        return Err(INVALID.into());
    }
    Ok(rows)
}
