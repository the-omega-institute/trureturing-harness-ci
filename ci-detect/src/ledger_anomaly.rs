use crate::finding_order::valid_span;
use crate::policy::ledger::{self, Action, Field, Step};
use std::{ptr, slice};

type Exchange = extern "C" fn(Field, Step, *mut *const u16) -> i32;

// Both adapters consume one query at a time. The text reply is borrowed
// only for this step, including the empty string for a null state.
pub(crate) fn decide(mut ask: impl FnMut(Field, Step) -> Step) -> i32 {
    let order = ledger::fields();
    let mut used = 0;
    let mut next = Step::Next;
    loop {
        let (field, step) = match ledger::advance(&order, used, next) {
            Action::Finish(code) => return code,
            Action::Ask(n, field, step) => {
                used = n;
                (field, step)
            }
        };
        next = ask(field, step);
    }
}

pub(crate) fn string(step: Step, text: &[u16]) -> Step {
    ledger::string_step(
        step == Step::State,
        text,
        &b"resolved".map(u16::from),
        &b"unresolved".map(u16::from),
        &b"none".map(u16::from),
    )
}

// SAFETY: a text result is pinned until the next query or return. No
// JsonElement or string view is kept between calls.
unsafe fn classify(mut ask: impl FnMut(Field, Step, &mut *const u16) -> i32) -> i32 {
    decide(|field, step| {
        let mut data = ptr::null();
        let fact = ask(field, step, &mut data);
        match step {
            Step::Lookup => ledger::lookup(field, fact),
            Step::Text | Step::State => {
                if fact < 0 || !valid_span(data, fact as usize) {
                    return Step::Invalid;
                }
                // SAFETY: consume the pinned UTF-16 span before the next callback.
                let text = unsafe { slice::from_raw_parts(data, fact as usize) };
                string(step, text)
            }
            _ => ledger::answer(step, fact),
        }
    })
}

/// # Safety
/// The callback supplies readable pinned UTF-16 for State and Text, including
/// an empty string for absent or null state. It must not unwind across the ABI.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_ledger_anomaly_v1(exchange: Option<Exchange>) -> i32 {
    let Some(exchange) = exchange else { return -1 };
    std::panic::catch_unwind(|| {
        // SAFETY: the synchronous caller holds the current pin as specified above.
        unsafe { classify(|field, step, data| exchange(field, step, data)) }
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::{Field::*, Step::*, *};

    // Inject a fault at every query boundary and check the exact prefix.
    fn script(calls: &[(Field, Step, i32)], text: &[u16], result: i32) {
        for stop in 0..=calls.len() {
            let mut next = 0;
            // SAFETY: text remains available for the entire call.
            let actual = unsafe {
                classify(|field, step, data| {
                    let (key, query, answer) = calls[next];
                    assert_eq!((field, step), (key, query));
                    next += 1;
                    if next > stop {
                        return -1;
                    }
                    if matches!(step, State | Text) {
                        *data = text.as_ptr();
                        return text.len() as i32;
                    }
                    answer
                })
            };
            assert_eq!(next, (stop + 1).min(calls.len()));
            assert_eq!(actual, if stop < calls.len() { -1 } else { result });
        }
    }

    #[test]
    fn strict_kind_owns_state_and_misses_try_bearing_once() {
        let strict = [(Kind, Lookup, 3), (Kind, Strict, 1), (Kind, State, 0)];
        for (state, result) in [
            ("resolved", 2),
            ("unresolved", 1),
            ("", 3),
            ("Resolved", 3),
            ("resolved\0", 3),
            ("unresolved\n", 3),
        ] {
            script(&strict, &state.encode_utf16().collect::<Vec<_>>(), result);
        }
        script(
            &[(Kind, Lookup, 3), (Kind, Strict, 0), (Kind, Bearing, 1)],
            &[],
            3,
        );
        script(
            &[
                (Kind, Lookup, 3),
                (Kind, Strict, 0),
                (Kind, Bearing, 0),
                (Type, Lookup, 2),
                (Category, Lookup, 3),
                (Category, Bearing, 1),
            ],
            &[],
            3,
        );
    }

    #[test]
    fn first_hit_stops_in_key_order_without_eager_probes() {
        let mut calls = vec![(Kind, Lookup, 7)];
        for field in [Type, Category, RecordType] {
            calls.push((field, Lookup, 3));
            calls.push((field, Bearing, 1));
            script(&calls, &[], 3);
            calls.last_mut().unwrap().2 = 0;
        }
        for field in [Anomalies, Exceptions, Failures, Tensions] {
            calls.push((field, Exists, 1));
            script(&calls, &[], 3);
            calls.last_mut().unwrap().2 = 0;
        }
        for field in [Anomaly, Exception, Failure, Tension, Unresolved] {
            for kind in [4, 5] {
                calls.push((field, Lookup, kind));
                script(&calls, &[], 1);
                calls.pop();
            }
            calls.push((field, Lookup, 6));
        }
        script(&calls, &[], 0);
    }

    #[test]
    fn open_value_preserves_shapes_and_exact_utf16() {
        let mut calls = vec![
            (Kind, Lookup, 0),
            (Type, Lookup, 0),
            (Category, Lookup, 0),
            (RecordType, Lookup, 0),
            (Anomalies, Exists, 0),
            (Exceptions, Exists, 0),
            (Failures, Exists, 0),
            (Tensions, Exists, 0),
            (Anomaly, Lookup, 1),
            (Anomaly, ObjectAny, 0),
            (Exception, Lookup, 2),
            (Exception, ArrayLength, 0),
            (Failure, Lookup, 7),
            (Tension, Lookup, 0),
            (Unresolved, Lookup, 3),
            (Unresolved, Text, 0),
        ];
        for (text, result) in [
            ("", 0),
            ("none", 0),
            ("resolved", 0),
            ("NONE", 1),
            ("none\0", 1),
        ] {
            script(&calls, &text.encode_utf16().collect::<Vec<_>>(), result);
        }
        script(&calls, &[0xd800], 1);
        calls.truncate(12);
        calls.last_mut().unwrap().2 = i32::MAX;
        script(&calls, &[], 1);
        calls.truncate(10);
        calls.last_mut().unwrap().2 = 1;
        script(&calls, &[], 1);
    }

    #[test]
    fn invalid_answers_and_absent_text_fail_immediately() {
        extern "C" fn no_text(_: Field, step: Step, _: *mut *const u16) -> i32 {
            match step {
                Lookup => 3,
                Strict => 1,
                State => 8,
                _ => -1,
            }
        }
        // SAFETY: no_text returns no pointer, rejected before dereferencing.
        unsafe {
            assert_eq!(trureturing_ledger_anomaly_v1(None), -1);
            assert_eq!(trureturing_ledger_anomaly_v1(Some(no_text)), -1);
        }
        script(&[(Kind, Lookup, 8)], &[], -1);
        script(&[(Kind, Lookup, 3), (Kind, Strict, 2)], &[], -1);
    }
}
