use crate::policy::{
    finding,
    module_state::{self, Step},
};

type Exchange = extern "C" fn(Step, i32) -> i32;

pub(crate) fn run(
    paths: &[&[u16]],
    affected: bool,
    mut query: impl FnMut(Step, i32) -> i32,
) -> Result<bool, ()> {
    let mut flag = |step, index| match query(step, index) {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(()),
    };
    let mut candidates = Vec::new();
    for (index, &path) in paths.iter().enumerate() {
        // The ABI count bounds all original change indices.
        let index = index as i32;
        let added = flag(Step::Added, index)?;
        let formal = added && module_state::scope(path);
        let select =
            |current, baseline| module_state::select(affected, added, formal, current, baseline);
        let mut step = select(None, None);
        if step == Step::Current {
            let current = flag(step, index)?;
            step = select(Some(current), None);
            if step == Step::Baseline {
                step = select(Some(current), Some(flag(step, index)?));
            }
        }
        match step {
            Step::Hit => return Ok(true),
            Step::Collect => candidates.push((index, path)),
            Step::Skip => (),
            _ => return Err(()),
        }
    }

    candidates.sort_by(|a, b| finding::ordinal(a.1, b.1).cmp(&0));
    for (index, path) in candidates {
        let step = module_state::inspect(path);
        if step == Step::Skip {
            continue;
        }
        let state = query(step, index);
        if !(0..=4).contains(&state) {
            return Err(());
        }
        let mut step = module_state::decision(state, None, None);
        while matches!(step, Step::Canonical | Step::Present) {
            let hit = match query(step, index) {
                0 => false,
                1 => true,
                _ => return Err(()),
            };
            step = if step == Step::Canonical {
                module_state::decision(state, Some(hit), None)
            } else {
                module_state::decision(state, Some(true), Some(hit))
            };
        }
        match step {
            Step::Skip => (),
            Step::Invalid | Step::Missing if query(step, index) == 0 => (),
            _ => return Err(()),
        }
    }
    Ok(false)
}

/// # Safety
/// The caller pins both tables and all UTF-16 names for this synchronous
/// invocation. The callback receives only original change indices and must not unwind.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_module_state_v1(
    mode: i32,
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    exchange: Option<Exchange>,
) -> i32 {
    std::panic::catch_unwind(|| {
        // SAFETY: the views are used only within the caller's pin lifetime.
        let paths = unsafe { super::paths(names, lengths, count) }?;
        match (mode, exchange) {
            (0, None) if count == 1 => Ok(module_state::scope(paths[0])),
            (1 | 2, Some(visit)) => run(&paths, mode == 1, |step, index| visit(step, index)),
            _ => Err(()),
        }
    })
    .ok()
    .and_then(Result::ok)
    .map(i32::from)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_failure_stops_before_the_next_candidate() {
        let name: Vec<u16> = "D5/S0/Carrier/Probe.lean".encode_utf16().collect();
        assert!(run(&[&name], false, |_step, _| -1).is_err());

        let mut emitted = false;
        let result = run(&[&name], false, |step, _| match step {
            Step::Added | Step::Current => 1,
            Step::Baseline | Step::Canonical => 0,
            Step::Invalid => {
                emitted = true;
                0
            }
            _ => 0,
        });
        assert_eq!(result, Ok(false));
        assert!(emitted);
    }

    #[test]
    fn scope_and_decision_keep_frontier_and_closed_boundaries() {
        let closed: Vec<u16> = "D5/S0/Carrier/Probe.lean".encode_utf16().collect();
        let frontier: Vec<u16> = "D5/X_Frontier/Probe.lean".encode_utf16().collect();
        assert!(module_state::scope(&closed));
        assert!(module_state::scope(&frontier));
        assert_eq!(module_state::inspect(&frontier), Step::Skip);
        assert_eq!(module_state::decision(0, Some(false), None), Step::Invalid);
        assert_eq!(
            module_state::decision(0, Some(true), Some(false)),
            Step::Missing
        );
        assert_eq!(module_state::decision(1, None, None), Step::Skip);
    }
}
