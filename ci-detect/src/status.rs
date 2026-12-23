use crate::{
    finding_order::valid_span,
    policy::status::{Clause, Pattern, Step, badge, next, scope},
};
use std::{ptr, slice, sync::LazyLock};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

// For these literals the CLR CultureInvariant equivalence classes are ASCII
// letter pairs or singletons. Never normalize or decode the incoming UTF-16.
static BADGES: LazyLock<Pattern> = LazyLock::new(|| {
    let chinese = ["已证", "承典", "条件", "开放"];
    Pattern {
        english: Clause {
            label: units("status"),
            values: ["proven", "admitted", "conditional", "open"]
                .map(units)
                .into(),
        },
        chinese: Clause {
            label: units("状态"),
            values: chinese.map(units).into(),
        },
        bracketed: chinese.map(|word| units(&format!("〔{word}〕"))).into(),
    }
});

/// # Safety
/// The caller pins one readable UTF-16 span for this synchronous invocation.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_status_scope_v1(path: *const u16, length: i32) -> i32 {
    if length < 0 || !valid_span(path, length as usize) {
        return -1;
    }
    // SAFETY: the validated path is borrowed only during the call.
    std::panic::catch_unwind(|| {
        i32::from(scope(unsafe {
            slice::from_raw_parts(path, length as usize)
        }))
    })
    .unwrap_or(-1)
}

type Capture = extern "C" fn(i32) -> i32;

/// # Safety
/// The caller pins the complete UTF-16 text until return. Capture takes
/// only an offset, executes synchronously and must not unwind.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_task_codes_v1(
    data: *const u16,
    length: i32,
    capture: Option<Capture>,
) -> i32 {
    let Some(capture) = capture else { return -1 };
    if length < 0 || !valid_span(data, length as usize) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: the caller lends the pinned text for this invocation.
        let text = unsafe { slice::from_raw_parts(data, length as usize) };
        let mut start = 0;
        while let Some(code) = crate::policy::status::next_task(text, start) {
            if capture(code as i32) != 0 {
                return -1;
            }
            start = code + 8;
        }
        0
    })
    .unwrap_or(-1)
}

/// Follow the same Path → Text → Emit transitions as the installed callback.
/// The snapshot decoder is lazy. Out-of-scope keys never request a body.
pub(crate) fn has_badge<'a, E>(
    path: &str,
    text: impl FnOnce() -> Result<&'a str, E>,
) -> Result<bool, E> {
    if next(Step::Path, scope(&units(path))) != Step::Text {
        return Ok(false);
    }
    Ok(next(Step::Text, badge(&units(text()?), &BADGES)) == Step::Emit)
}

type Exchange = extern "C" fn(Step, i32, *mut *const u16) -> i32;

/// # Safety
/// Each synchronous Path/Text callback supplies a pinned, readable UTF-16
/// span valid until the next callback. No borrowed data survives a step.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_status_badges_v1(count: i32, exchange: Option<Exchange>) -> i32 {
    let Some(exchange) = exchange else { return -1 };
    if count < 0 {
        return -1;
    }
    std::panic::catch_unwind(|| {
        for index in 0..count {
            let mut step = Step::Path;
            while step != Step::Done {
                let mut value = ptr::null();
                let size = exchange(step, index, &mut value);
                if step == Step::Emit {
                    if size != 0 {
                        return -1;
                    }
                    break;
                }
                if size < 0 || !valid_span(value, size as usize) {
                    return -1;
                }
                // SAFETY: the CLR holds this pin until the next exchange.
                let units = unsafe { slice::from_raw_parts(value, size as usize) };
                let hit = if step == Step::Path {
                    scope(units)
                } else {
                    badge(units, &BADGES)
                };
                step = next(step, hit);
            }
        }
        0
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn task_capture_is_ordinal_and_nonoverlapping() {
        let text = units("TASKD5-T0012TASK TASK\t\u{3000}D5-T12345TASK D5-T9999");
        let first = crate::policy::status::next_task(&text, 0).unwrap();
        assert_eq!(text[first..first + 8], units("D5-T1234"));
        let second = crate::policy::status::next_task(&text, first + 8).unwrap();
        assert_eq!(text[second..], units("D5-T9999"));
        assert_eq!(crate::policy::status::next_task(&text, second + 8), None);
        for value in [
            "TASK D5-T123",
            "task D5-T1234",
            "TASK D5-T１２３４",
            "TASK\u{200b}D5-T1234",
        ] {
            assert_eq!(crate::policy::status::next_task(&units(value), 0), None);
        }
    }

    #[test]
    fn rejected_task_capture_stops_the_scan_and_the_next_call_recovers() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn visit(_: i32) -> i32 {
            if CALLS.fetch_add(1, Ordering::Relaxed) == 0 {
                -1
            } else {
                0
            }
        }
        let text = units("TASK D5-T0012TASK D5-T0042");
        // SAFETY: text is alive and immovable during both calls.
        let run =
            || unsafe { trureturing_task_codes_v1(text.as_ptr(), text.len() as i32, Some(visit)) };
        assert_eq!(run(), -1);
        assert_eq!(CALLS.load(Ordering::Relaxed), 1);
        assert_eq!(run(), 0);
        assert_eq!(CALLS.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn clr_badges_are_unanchored_and_brackets_are_literal() {
        for value in [
            "status: proven",
            "STATUS\u{00a0}:\u{2003}ADMITTED",
            "status:\u{000b}conditional",
            "状态：已证",
            "状态\u{3000}：开放",
            "状态 \t：\u{000b}已证",
            "状态 : 条件",
            "〔承典〕",
            "prefix status: open suffix",
            "〔已证〕x",
            "status: openess",
            "status: stAtus:prOVEN",
            "\0状态：承典",
        ] {
            assert!(badge(&units(value), &BADGES), "{value:?}");
        }
        for value in [
            "",
            "status: proving",
            "status:开放",
            "状 态:已证",
            "〔 已证〕",
            "〔已证 〕",
            "status\u{001c}: open",
            "ſtatus:proven",
            "STATUS:ADMİTTED",
            "status：open",
            "status:admıtted",
            "状态：open",
            "状态：",
            "〔开放",
            "status\u{feff}:open",
        ] {
            assert!(!badge(&units(value), &BADGES), "{value:?}");
        }
        let mut text = vec![0xd800];
        text.extend(units("状态 \t：\u{000b}已证"));
        text.push(0xdc00);
        assert!(badge(&text, &BADGES));
        text[3] = 0xdc00;
        assert!(!badge(&text, &BADGES));
    }

    #[test]
    fn scope_is_an_ordinal_prefix_on_the_original_units() {
        for path in [
            "D5/x",
            "Blueprint/x",
            "Evidence/x",
            "Library/x",
            "Papers/x",
            "Chronicle/x",
        ] {
            assert!(scope(&units(path)));
        }
        for path in [
            "d5/x",
            "Blueprinted/x",
            "Other/Blueprint/x",
            "Library",
            "",
            "Reg/D5/x",
        ] {
            assert!(!scope(&units(path)));
        }
    }

    thread_local! {
        static CALLS: RefCell<Vec<(Step, i32)>> = const { RefCell::new(Vec::new()) };
    }

    extern "C" fn respond(step: Step, index: i32, output: *mut *const u16) -> i32 {
        CALLS.with_borrow_mut(|calls| calls.push((step, index)));
        static PATH: LazyLock<Vec<u16>> = LazyLock::new(|| units("Papers/p"));
        static BODY: LazyLock<Vec<u16>> = LazyLock::new(|| units("〔开放〕status:open"));
        let field = match (step, index) {
            (Step::Path, 0) | (Step::Text, 1) => &[][..],
            (Step::Path, _) => PATH.as_slice(),
            (Step::Text, 3) => return -1,
            (Step::Text, _) => BODY.as_slice(),
            (Step::Emit, _) => return 0,
            (Step::Done, _) => return -1,
        };
        // SAFETY: the native caller supplies one writable pointer slot.
        unsafe { output.write(field.as_ptr()) };
        field.len() as i32
    }

    #[test]
    fn lazy_read_and_first_failure_preserve_order_and_allow_reentry() {
        use Step::*;
        // SAFETY: respond only supplies static spans.
        let run = |count| unsafe { trureturing_status_badges_v1(count, Some(respond)) };
        for (count, expected) in [(-1, -1), (0, 0), (5, -1), (3, 0)] {
            assert_eq!(run(count), expected);
            let calls = CALLS.take();
            if count <= 0 {
                assert!(calls.is_empty());
            } else {
                let mut order = vec![
                    (Path, 0),
                    (Path, 1),
                    (Text, 1),
                    (Path, 2),
                    (Text, 2),
                    (Emit, 2),
                ];
                if count == 5 {
                    order.extend([(Path, 3), (Text, 3)]);
                }
                assert_eq!(calls, order);
            }
        }
    }

    #[test]
    fn invalid_callbacks_spans_and_emit_errors_are_rejected() {
        extern "C" fn malformed(_: Step, _: i32, _: *mut *const u16) -> i32 {
            1
        }
        extern "C" fn reject_emit(step: Step, index: i32, output: *mut *const u16) -> i32 {
            if step == Step::Emit {
                -1
            } else {
                respond(step, index, output)
            }
        }
        // SAFETY: invalid inputs must be rejected before any dereference.
        unsafe {
            assert_eq!(trureturing_status_scope_v1(ptr::null(), 1), -1);
            assert_eq!(trureturing_status_badges_v1(1, None), -1);
            assert_eq!(trureturing_status_badges_v1(1, Some(malformed)), -1);
            assert_eq!(trureturing_status_badges_v1(4, Some(reject_emit)), -1);
        }
        assert_eq!(CALLS.take().last(), Some(&(Step::Text, 2)));
    }
}
