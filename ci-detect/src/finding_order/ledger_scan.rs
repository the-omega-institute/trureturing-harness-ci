use crate::policy::ledger_scan::{self as scan, Options, Step};

type Visit = extern "C" fn(Step, i32) -> i32;

// Each callback sees only the current node. The CLR owns the elements,
// locations and enumerators. Their stack unwinds there on any failure.
pub(crate) fn walk(options: Options, mut visit: impl FnMut(Step, i32) -> i32) -> Result<(), ()> {
    let mut stack = Vec::new();
    let mut current = scan::root();
    loop {
        if current.step == Step::Next {
            current.step = scan::property(current.index, current.count, current.classification);
        }
        let answer = visit(current.step, current.index);
        let next = scan::record(current, answer, options);
        current = match next.step {
            Step::Invalid => return Err(()),
            Step::Skip => scan::sibling(current).ok_or(())?,
            Step::Descend => scan::descend(&mut stack, scan::sibling(current).ok_or(())?),
            Step::Resume => match scan::resume(&mut stack) {
                Some(parent) => parent,
                None => return Ok(()),
            },
            _ => next,
        };
    }
}

// The synchronous callback returns a negative value on failure. The nested
// string reader may start another scan with independent options and stack.
#[unsafe(no_mangle)]
extern "C" fn trureturing_ledger_scan_v1(
    anomalies: i32,
    strings: i32,
    order: i32,
    visit: Option<Visit>,
) -> i32 {
    let Some(visit) = visit else { return -1 };
    if !matches!(anomalies | strings | order, 0 | 1) {
        return -1;
    }
    let options = Options {
        anomalies: anomalies == 1,
        strings: strings == 1,
        order: order == 1,
    };
    match std::panic::catch_unwind(|| walk(options, |step, index| visit(step, index))) {
        Ok(Ok(())) => 0,
        _ => -1,
    }
}

/// # Safety
/// The caller pins both tables and every UTF-16 property name for this call.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_ledger_key_order_v1(
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
) -> i32 {
    std::panic::catch_unwind(|| {
        // SAFETY: all borrowed spans are pinned until this call returns.
        let keys = unsafe { super::paths(names, lengths, count) }?;
        Ok::<_, ()>(i32::from(scan::ordered(&keys)))
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::{Step::*, *};

    const ALL: Options = Options {
        anomalies: true,
        strings: true,
        order: true,
    };

    fn replay(options: Options, calls: &[(Step, i32, i32)]) {
        for stop in 0..=calls.len() {
            let mut used = 0;
            let result = walk(options, |step, index| {
                let (expected, at, reply) = calls[used];
                assert_eq!((step, index), (expected, at));
                used += 1;
                if used > stop { -1 } else { reply }
            });
            assert_eq!(result.is_ok(), stop == calls.len());
            assert_eq!(used, (stop + 1).min(calls.len()));
        }
    }

    #[test]
    fn ordinal_order_preserves_equal_keys_and_original_utf16_units() {
        let keys: &[&[u16]] = &[
            &[],
            &[0],
            &[0],
            &[0, 0],
            &[0xd800],
            &[0xd800, 0xdc00],
            &[0xe000],
        ];
        assert!(scan::ordered(keys));
        assert!(!scan::ordered(&[keys[6], keys[5]]));
        assert!(!scan::ordered(&[keys[3], keys[1]]));
        assert!(scan::ordered(&[]));
    }

    #[test]
    fn node_stops_resume_the_next_array_element_even_after_parent_schema_skips() {
        replay(
            ALL,
            &[
                (Kind, 0, 1),
                (Properties, 0, 3),
                (Order, 0, 1),
                (Classify, 0, 1),
                (CaseId, 0, 0),
                (Case, 0, 1),
                (Text, 0, 1),
                (Pattern, 0, 1),
                (Task, 0, 0),
                (Unledgered, 0, 1),
                (Schema, 0, 1),
                (Schema, 1, 0),
                (Property, 1, 1),
                (Kind, 0, 2),
                (Array, 0, 1),
                (More, 0, 1),
                (Element, 0, 1),
                (Kind, 0, 1),
                (Properties, 0, 2),
                (Order, 0, 0),
                (Unsorted, 0, 1),
                (Leave, 0, 1),
                (More, 1, 1),
                (Element, 1, 1),
                (Kind, 0, 1),
                (Properties, 0, 1),
                (Order, 0, 1),
                (Classify, 0, 3),
                (Unknown, 0, 1),
                (Leave, 0, 1),
                (More, 2, 1),
                (Element, 2, 1),
                (Kind, 0, 3),
                (String, 0, 1),
                (Leave, 0, 1),
                (More, 3, 0),
                (Leave, 3, 1),
                (Schema, 2, 1),
                (Leave, 3, 1),
            ],
        );
    }

    #[test]
    fn present_null_never_falls_back_and_closed_only_skips_schema_keys() {
        replay(
            Options {
                order: false,
                ..ALL
            },
            &[
                (Kind, 0, 1),
                (Properties, 0, 1),
                (Classify, 0, 1),
                (CaseId, 0, 1),
                (Text, 0, 0),
                (Unledgered, 0, 1),
                (Schema, 0, 0),
                (Property, 0, 1),
                (Kind, 0, 1),
                (Properties, 0, 1),
                (Classify, 0, 2),
                (Schema, 0, 1),
                (Leave, 1, 1),
                (Leave, 1, 1),
            ],
        );
    }

    #[test]
    fn disabled_probes_are_never_called_and_a_failed_acknowledgement_stops() {
        let options = Options {
            anomalies: false,
            strings: false,
            order: false,
        };
        replay(
            options,
            &[
                (Kind, 0, 1),
                (Properties, 0, 1),
                (Property, 0, 1),
                (Kind, 0, 3),
                (Leave, 0, 1),
                (Leave, 1, 1),
            ],
        );
        assert_eq!(
            walk(options, |step, _| match step {
                Kind => 2,
                Array => 0,
                _ => panic!(),
            }),
            Err(())
        );
    }
}
