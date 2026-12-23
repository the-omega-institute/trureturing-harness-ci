use crate::policy::{
    finding,
    hearts_delta::{self, Step},
};
use std::{ptr, slice};

type Exchange = extern "C" fn(Step, i32, *mut *const u16) -> i32;

// The two snapshots are consulted only for the current ordered key. An
// absent or malformed candidate must not trigger even a baseline lookup.
pub(crate) fn delta(
    paths: &[&[u16]],
    kinds: &[i32],
    mut visit: impl FnMut(Step, i32) -> Result<Option<Vec<u16>>, ()>,
) -> Result<(), ()> {
    for index in hearts_delta::indices(paths, Some(kinds)) {
        visit(Step::Block, index)?;
    }
    let mut frozen = hearts_delta::indices(paths, None);
    frozen.sort_by(|&a, &b| finding::ordinal(paths[a as usize], paths[b as usize]).cmp(&0));
    for index in frozen {
        let current = visit(Step::Current, index)?;
        if hearts_delta::after_current(current.as_deref()) == Step::Baseline {
            let old = visit(Step::Baseline, index)?;
            if hearts_delta::after_baseline(current.as_deref().ok_or(())?, old.as_deref())
                == Step::Observe
            {
                visit(Step::Observe, index)?;
            }
        }
    }
    Ok(())
}

/// # Safety
/// The caller pins each UTF-16 path, both tables and the delta kinds
/// for the synchronous call. A positive reader length lends a readable
/// statement ID until the next callback or return. No callback may unwind.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_hearts_delta_v1(
    mode: i32,
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    kinds: *const i32,
    exchange: Option<Exchange>,
) -> i32 {
    std::panic::catch_unwind(|| {
        // SAFETY: all path views stay inside the caller's pin lifetime.
        let paths = unsafe { super::paths(names, lengths, count) }?;
        match (mode, exchange) {
            (0, None) if count == 1 => Ok(i32::from(hearts_delta::scoped(paths[0]))),
            (1, Some(ask)) => {
                if !hearts_delta::needs_producer(&paths) {
                    return Ok(1);
                }
                match ask(Step::Producer, -1, &mut ptr::null()) {
                    value @ 0..=1 => Ok(value),
                    _ => Err(()),
                }
            }
            (2, Some(ask)) => {
                let kinds = if count == 0 {
                    &[][..]
                } else if super::valid_span(kinds, paths.len()) {
                    // SAFETY: one signed change kind per pinned path.
                    unsafe { slice::from_raw_parts(kinds, paths.len()) }
                } else {
                    return Err(());
                };
                delta(&paths, kinds, |step, index| {
                    let mut id = ptr::null();
                    let reply = ask(step, index, &mut id);
                    match step {
                        Step::Current | Step::Baseline => match reply {
                            -1 => Ok(None),
                            n if n > 0 && super::valid_span(id, n as usize) => {
                                // SAFETY: copy before another callback can release the handle.
                                Ok(Some(
                                    unsafe { slice::from_raw_parts(id, n as usize) }.to_vec(),
                                ))
                            }
                            _ => Err(()),
                        },
                        Step::Block | Step::Observe if reply == 0 => Ok(None),
                        _ => Err(()),
                    }
                })?;
                Ok(0)
            }
            _ => Err(()),
        }
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::{Baseline, Block, Current, Observe};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn scope_and_direct_selection_have_distinct_boundaries() {
        for (name, scope, direct) in [
            ("D5/X_Frontier/Hearts.lean", true, true),
            ("D5/X_Frontier/HeartsAuthorizations.md", false, true),
            ("D5/X_Frontier/HeartsAuthorizations.md/x", false, false),
            ("D5/X_Frontier/Hearts.Lean", false, false),
            ("D5/X_Frontier/hearts.lean", false, true),
            ("D5/.lean", false, true),
            ("D5/X.lean\0", false, false),
            ("D5X/Foo.lean", false, false),
            ("Golden/Frozen/state", false, false),
            ("Golden/Frozen/state/", true, true),
            ("Golden/Frozen/state/a.txt", true, true),
            ("Golden/Frozen/State/X.lean.json", false, false),
            ("Golden/Frozen/stateful/X.lean.json", false, false),
        ] {
            let path = wide(name);
            assert_eq!(hearts_delta::scoped(&path), scope, "{name}");
            assert_eq!(
                !hearts_delta::needs_producer(&[&wide("unrelated"), &path]),
                direct,
                "{name}"
            );
        }
        assert!(hearts_delta::needs_producer(&[]));
    }

    #[test]
    fn entries_then_ordinal_keys_late_errors_and_first_failure() {
        let heart = wide("D5/X_Frontier/Hearts.lean");
        let mut high = wide("Golden/Frozen/state/");
        high.push(0xd800);
        let last = wide("Golden/Frozen/state/\u{e000}");
        let names: &[&[u16]] = &[
            &last,
            &heart,
            &heart,
            &high,
            &heart,
            &heart,
            &heart,
            &wide("Golden/Frozen/state/A"),
            &wide("Golden/Frozen/state/B"),
        ];
        let kinds = [2, 2, 0, 3, -1, 1, 3, 0, i32::MAX];
        let expected = [
            (Block, 1),
            (Block, 5),
            (Current, 7),
            (Current, 8),
            (Baseline, 8),
            (Current, 3),
            (Baseline, 3),
            (Observe, 3),
            (Current, 0),
            (Baseline, 0),
        ];
        for stop in 0..=expected.len() {
            let mut trace = Vec::new();
            let result = delta(names, &kinds, |step, index| {
                trace.push((step, index));
                if trace.len() > stop {
                    return Err(());
                }
                Ok(match (step, index) {
                    (Current, 7) | (Baseline, 8) => None,
                    (Current, 3) => Some(vec![0xd800]),
                    (Current | Baseline, _) => Some(vec![0xdc00]),
                    _ => None,
                })
            });
            assert_eq!(result.is_ok(), stop == expected.len());
            assert_eq!(trace, &expected[..(stop + 1).min(expected.len())]);
        }
    }

    #[test]
    fn producer_is_lazy_and_invalid_spans_and_reader_failures_do_not_escape() {
        extern "C" fn fail(_: Step, _: i32, _: *mut *const u16) -> i32 {
            -2
        }
        extern "C" fn yes(_: Step, _: i32, _: *mut *const u16) -> i32 {
            1
        }
        let key = wide("Golden/Frozen/state/A.lean.json");
        let p = key.as_ptr();
        let n = key.len() as i32;
        let call = |mode, data, size, count, kinds, cb| unsafe {
            trureturing_hearts_delta_v1(mode, data, size, count, kinds, cb)
        };
        let empty = ptr::null();
        assert_eq!(call(1, ptr::null(), empty, 0, empty, Some(fail)), -1);
        assert_eq!(call(1, ptr::null(), empty, 0, empty, Some(yes)), 1);
        assert_eq!(call(1, &p, &n, 1, empty, Some(fail)), 1);
        assert_eq!(call(0, &p, &-1, 1, empty, None), -1);
        assert_eq!(call(0, &ptr::null(), &n, 1, empty, None), -1);
        assert_eq!(call(2, &p, &n, 1, empty, Some(yes)), -1);
        assert_eq!(call(2, &p, &n, 1, &1, Some(yes)), -1);
        assert_eq!(call(2, &p, &n, 1, &1, Some(fail)), -1);
        assert_eq!(call(2, &p, &n, 1, &1, None), -1);
        assert_eq!(call(2, ptr::null(), empty, 0, empty, Some(fail)), 0);
        assert_eq!(call(0, &p, &n, 1, empty, None), 1);
    }
}
