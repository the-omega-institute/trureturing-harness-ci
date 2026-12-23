use crate::policy::frozen::{Step, accepts, advance, pin_matches, start, take};

type Exchange = extern "C" fn(Step, i32) -> i32;

pub(crate) fn evaluate(
    authorization: bool,
    paths: &[&[u16]],
    mut visit: impl FnMut(Step, i32) -> i32,
) -> Result<i32, ()> {
    let order = super::ordered(paths, 0);
    let mut step = start(authorization, order.len());
    let (mut used, mut index) = (0, -1);
    loop {
        match step {
            Step::Done => return Ok(0),
            Step::Select => return Ok(1),
            Step::Next => {
                let Some(item) = take(&order, used) else {
                    return Ok(0);
                };
                (used, index) = item;
                step = Step::Path;
            }
            _ => {
                let answer = visit(step, index);
                if !accepts(step, answer) {
                    return Err(());
                }
                step = advance(step, answer);
            }
        }
    }
}

/// # Safety
/// The caller pins both tables and all UTF-16 paths until return. The
/// callback is synchronous and must not unwind. No managed handle escapes.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_frozen_current_v1(
    phase: i32,
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    exchange: Option<Exchange>,
) -> i32 {
    std::panic::catch_unwind(|| {
        // The Pin callback borrows the same transport for two original IDs.
        // That phase cannot invoke any managed callback.
        if !matches!(
            (phase, count, exchange),
            (0, 0.., Some(_)) | (1, 0, Some(_)) | (2, 2, None)
        ) {
            return Err(());
        }
        // SAFETY: all borrowed spans are pinned for this call.
        let paths = unsafe { super::paths(names, lengths, count) }?;
        match exchange {
            Some(visit) => evaluate(phase == 1, &paths, |step, index| visit(step, index)),
            None => Ok(i32::from(pin_matches(paths[0], paths[1]))),
        }
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::Step::*;
    use super::*;

    #[test]
    fn pin_phase_compares_the_entire_original_pair_and_accepts_no_other_shape() {
        let stored = [65u16, 0, 66];
        let compare = |actual: &[u16], count| {
            let data = [stored.as_ptr(), actual.as_ptr()];
            let lengths = [stored.len() as i32, actual.len() as i32];
            // SAFETY: both slices and their tables live for the entire call.
            unsafe {
                trureturing_frozen_current_v1(2, data.as_ptr(), lengths.as_ptr(), count, None)
            }
        };
        assert_eq!(compare(&stored, 2), 1);
        assert_eq!(compare(&[65, 0, 67], 2), 0);
        assert_eq!(compare(&[65, 0], 2), 0);
        assert_eq!(compare(&stored, 1), -1);
    }

    #[test]
    fn authorization_precedes_selection_and_empty_selection_never_resolves() {
        for (answer, status, expected) in [
            (0, 0, vec![Authorization, BadAuthorization]),
            (1, 1, vec![Authorization]),
        ] {
            let mut calls = Vec::new();
            let result = evaluate(true, &[], |step, index| {
                assert_eq!(index, -1);
                calls.push(step);
                if step == Authorization { answer } else { 1 }
            });
            assert_eq!(result, Ok(status));
            assert_eq!(calls, expected);
        }
        assert_eq!(evaluate(false, &[], |_, _| panic!()), Ok(0));
    }

    #[test]
    fn stable_ordinal_pins_resolve_once_and_stop_at_the_first_failed_gate() {
        let names = [vec![0xe000], vec![0xd800, 0xdc00], vec![65], vec![65]];
        let mut calls = Vec::new();
        let result = evaluate(false, &names.each_ref().map(Vec::as_slice), |step, i| {
            calls.push((i, step));
            i32::from(!matches!(
                (i, step),
                (2, Path) | (3, Record) | (1, Module) | (0, Owner)
            ))
        });
        assert_eq!(result, Ok(0));
        assert_eq!(
            calls,
            [
                (-1, Resolve),
                (2, Path),
                (2, BadPath),
                (3, Path),
                (3, Record),
                (3, BadRecord),
                (1, Path),
                (1, Record),
                (1, Module),
                (1, MissingModule),
                (0, Path),
                (0, Record),
                (0, Module),
                (0, Scoped),
                (0, Owner),
            ]
        );
    }

    #[test]
    fn missing_state_is_distinct_from_closed_and_full_skips_owner_lookup() {
        for state in 0..=4 {
            let mut calls = Vec::new();
            let result = evaluate(false, &[&[]], |step, _| {
                calls.push(step);
                match step {
                    Scoped | Report => 0,
                    State => state,
                    _ => 1,
                }
            });
            assert_eq!(result, Ok(0));
            let mut expected = vec![Resolve, Path, Record, Module, Scoped, State];
            if state == 1 {
                expected.extend([Report, MissingReport]);
            } else {
                expected.push(NotClosed);
            }
            assert_eq!(calls, expected);
        }
    }

    #[test]
    fn all_three_findings_accumulate_and_callback_failure_never_reaches_the_next_probe() {
        let expected = [
            Resolve,
            Path,
            Record,
            Module,
            Scoped,
            Owner,
            State,
            Report,
            Inventory,
            InventoryMismatch,
            Statements,
            StatementError,
            Pin,
            PinMismatch,
        ];
        for failure in 0..=expected.len() {
            let mut calls = Vec::new();
            let result = evaluate(false, &[&[]], |step, _| {
                calls.push(step);
                if calls.len() == failure + 1 {
                    return -1;
                }
                i32::from(!matches!(step, Inventory | Statements | Pin))
            });
            assert_eq!(
                result,
                if failure == expected.len() {
                    Ok(0)
                } else {
                    Err(())
                }
            );
            assert_eq!(calls, expected[..(failure + 1).min(expected.len())]);
        }
    }
}
