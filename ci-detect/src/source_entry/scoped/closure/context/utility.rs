//! SL-031 applicability. The dispatcher handles implementation rechecks.
use super::{DeltaRuleContext, Snapshot};
use crate::source_entry::scoped::utility::{ordinary_prefix, raw_header};
use crate::{
    gid::semantic_path::frozen_owner,
    policy::{
        self,
        utility_selection::{self as selection, Step},
    },
    source_entry::process,
};

mod admission;
mod classification;
mod freeze;
mod templates;
mod validation;

const INVALID: &str = "invalid native utility selection result";

pub(super) fn affected(ctx: &DeltaRuleContext<'_>) -> Result<bool, String> {
    let count = i32::try_from(ctx.changes().raw().len()).map_err(|_| INVALID)?;
    let mut reader = Reader { ctx, error: None };
    let mut step = Step::Template;
    loop {
        let hit = match step {
            Step::Template => changed_producers(ctx),
            Step::Selected | Step::Headers => {
                selection::first(&mut reader, 0, count, step == Step::Headers)
                    .map_err(|()| reader.error.take().unwrap_or_else(|| INVALID.into()))?
                    < count
            }
            Step::Accept => return Ok(true),
            Step::Skip => return Ok(false),
            _ => return Err(INVALID.into()),
        };
        step = selection::gate(step, hit);
    }
}

fn bytes_changed(ctx: &DeltaRuleContext<'_>, path: &str) -> bool {
    ctx.current.files.get(path).is_some_and(|now| {
        ctx.baseline
            .files
            .get(path)
            .is_none_or(|old| !policy::report_bytes_equal(now.bytes(), old.bytes()))
    })
}

// ChangedProducers(...).Any() uses the raw comparison, including copy sources.
// D5 producers include byte edits to already frozen modules. Only first pins
// of canonical, present D5 owners contribute via a state path.
fn reg(path: &str) -> bool {
    policy::generality::formal(
        &wide(path),
        &b"Reg/".map(u16::from),
        &b".lean".map(u16::from),
    )
}

fn producer<'a>(ctx: &DeltaRuleContext<'_>, path: &'a str) -> Option<&'a str> {
    let pin = frozen_owner(path);
    let owner = pin.unwrap_or(path);
    let d5 = policy::module_state::scope(&wide(owner));
    let registered = reg(path);
    let selected = policy::template_binding::producer(
        pin.is_some(),
        !ctx.baseline.files.contains_key(path) && ctx.current.files.contains_key(path),
        ctx.current.files.contains_key(owner),
        d5,
        registered,
        pin.is_none() && (d5 || registered) && bytes_changed(ctx, path),
    );
    selected.then_some(owner)
}

fn changed_producers(ctx: &DeltaRuleContext<'_>) -> bool {
    ctx.changes()
        .raw()
        .keys()
        .any(|path| producer(ctx, path).is_some())
}

struct Reader<'a> {
    ctx: &'a DeltaRuleContext<'a>,
    error: Option<String>,
}

impl selection::Source for Reader<'_> {
    fn test(&mut self, index: i32, headers: bool) -> Result<bool, ()> {
        let (path, _) = self
            .ctx
            .changes()
            .raw()
            .get_index(index as usize)
            .ok_or(())?;
        test_path(self.ctx, path, headers).map_err(|e| self.error = Some(e))
    }
}

fn test_path(ctx: &DeltaRuleContext<'_>, path: &str, headers: bool) -> Result<bool, String> {
    let current = &ctx.current.files;
    let base = &ctx.baseline.files;
    let mut state = None;
    let mut step = if headers { Step::Path } else { Step::Current };
    loop {
        let hit = match step {
            Step::Accept => return Ok(true),
            Step::Skip => return Ok(false),
            Step::Current => current.contains_key(path),
            Step::Path => {
                step = selection::route(&wide(path), headers);
                continue;
            }
            Step::FirstPinBase | Step::Previous => base.contains_key(path),
            Step::Bytes => {
                step = selection::compare(current[path].bytes(), base[path].bytes());
                continue;
            }
            Step::Canonical => {
                let pin = format!("Golden/Frozen/state/{path}.json");
                state = (frozen_owner(&pin) == Some(path)).then_some(pin);
                state.is_some()
            }
            Step::Pinned => base.contains_key(state.as_deref().ok_or(INVALID)?),
            Step::Header => changed_header(ctx.current, ctx.baseline, path)?,
            _ => return Err(INVALID.into()),
        };
        step = selection::advance(step, hit, headers);
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

fn read(bytes: &[u8], allow_wrapped: bool) -> Result<Option<Option<&str>>, String> {
    let ordinary = raw_header(process::strict(ordinary_prefix(bytes))?, false);
    if ordinary.is_none() && allow_wrapped {
        return Ok(raw_header(process::strict(bytes)?, true));
    }
    Ok(ordinary)
}

fn changed_header(current: &Snapshot, baseline: &Snapshot, path: &str) -> Result<bool, String> {
    let Some(file) = current.files.get(path) else {
        return Ok(false);
    };
    let now = read(file.bytes(), false)?;
    let old = match baseline.files.get(path) {
        Some(file) => read(file.bytes(), now.is_some())?,
        None => None,
    };
    Ok(old != now)
}

#[cfg(test)]
mod tests;
