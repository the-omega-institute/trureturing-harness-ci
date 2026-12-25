use crate::finding_order::valid_span;
use crate::policy::bootstrap::matches;
use crate::policy::ledger::{self, Format, Route};
use crate::policy::ledger_scan::{self, ScalarReader, ScalarStep};

mod slots;
pub(crate) use slots::key;

type ReadScalar = extern "C" fn(ScalarStep, i32, i32) -> i32;

struct Embedded(ReadScalar);

impl ScalarReader for Embedded {
    fn read(&mut self, step: ScalarStep, index: usize, cursor: usize) -> i32 {
        // Both offsets are bounded by the original i32 byte count.
        (self.0)(step, index as i32, cursor as i32)
    }
}

/// # Safety
/// The caller keeps the normalized UTF-8 buffer pinned and read-only across
/// all synchronous callbacks, including recursive scans of nested strings.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_ledger_embedded_v1(
    data: *const u8,
    len: i32,
    slot: i32,
    read: Option<ReadScalar>,
) -> i32 {
    let (Some(&slot), Some(read)) = (slots::SLOTS.get(slot as usize), read) else {
        return -1;
    };
    if len < 0 || !valid_span(data, len as usize) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: the span remains valid until the scan returns.
        let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
        ledger_scan::embedded(bytes, slot, &mut Embedded(read))
    })
    .unwrap_or(-1)
}

pub(crate) fn classify(path: &[u16], resolved: bool) -> Route {
    ledger::route(
        matches(path, &b"tools/TOWER.yaml".map(u16::from), 0, false),
        resolved,
        matches(path, &b".json".map(u16::from), 2, false),
        matches(path, &b".yaml".map(u16::from), 2, false)
            || matches(path, &b".yml".map(u16::from), 2, false),
        matches(path, &b"Chronicle/".map(u16::from), 1, false),
    )
}

/// # Safety
/// The caller pins a readable UTF-16 path for this call.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_ledger_route_v1(data: *const u16, len: i32, resolved: i32) -> i32 {
    if !matches!(resolved, 0 | 1) || len < 0 || !valid_span(data, len as usize) {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: the validated path is borrowed only during this call.
        let path = unsafe { std::slice::from_raw_parts(data, len as usize) };
        classify(path, resolved == 1) as i32
    })
    .unwrap_or(-1)
}

pub(crate) fn check(text: &[u16], bom: bool, trailing: bool, cr: bool) -> (Format, usize) {
    let result = ledger::format(text, bom, trailing, cr);
    if result == Format::Whitespace {
        let end = ledger::first_trailing(text);
        if end < text.len() {
            return (result, 1 + text[..end].iter().filter(|&&c| c == 10).count());
        }
    }
    (result, 0)
}

/// # Safety
/// The caller pins a readable UTF-16 string and supplies a distinct writable
/// line number for the duration of this call.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_ledger_format_v1(
    data: *const u16,
    len: i32,
    bom: i32,
    trailing: i32,
    cr: i32,
    line: *mut i32,
) -> i32 {
    if !matches!(bom | trailing | cr, 0 | 1)
        || len < 0
        || !valid_span(data, len as usize)
        || !valid_span(line, 1)
    {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: the caller owns both checked spans until return.
        let text = unsafe { std::slice::from_raw_parts(data, len as usize) };
        let (result, number) = check(text, bom == 1, trailing == 1, cr == 1);
        // SAFETY: the line number is bounded by the input length.
        unsafe { line.write(number as i32) };
        result as i32
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::address::Slot;
    use ScalarStep::*;

    #[test]
    fn embedded_candidates_skip_only_json_whitespace_and_require_a_nonempty_token() {
        for next in u8::MIN..=u8::MAX {
            let mut bytes = *b"{ \t\r\n?]";
            bytes[5] = next;
            assert_eq!(ledger_scan::container(&bytes, 0), next == b'"');
            bytes[0] = b'[';
            assert_eq!(
                ledger_scan::container(&bytes, 0),
                b"\"{[-tfn0123456789".contains(&next)
            );
        }
        for input in ["[", "[ \t\r\n", "{\u{b}\"x\"", "[\u{a0}1]", "{}", "[]"] {
            assert!(!ledger_scan::container(input.as_bytes(), 0));
        }
    }

    type Call = (ScalarStep, usize, usize, i32);

    struct Script<'a> {
        calls: &'a [Call],
        stop: usize,
        used: usize,
    }

    impl ScalarReader for Script<'_> {
        fn read(&mut self, step: ScalarStep, index: usize, cursor: usize) -> i32 {
            let (expected, at, from, reply) = self.calls[self.used];
            assert_eq!((step, index, cursor), (expected, at, from));
            self.used += 1;
            if self.used > self.stop { -1 } else { reply }
        }
    }

    fn replay(input: &str, slot: Slot, calls: &[Call], expected: i32) {
        for stop in 0..=calls.len() {
            let mut script = Script {
                calls,
                stop,
                used: 0,
            };
            let result = ledger_scan::embedded(input.as_bytes(), slot, &mut script);
            assert_eq!(script.used, (stop + 1).min(calls.len()));
            assert_eq!(result, if stop == calls.len() { expected } else { -1 });
        }
    }

    #[test]
    fn malformed_workflow_still_visits_adjacent_values_and_unescapes_before_stopping() {
        replay(
            "中[[1][2][t",
            Slot::WorkflowStepScalar,
            &[
                (Parse, 3, 0, 0),
                (Probe, 3, 0, 1),
                (Parse, 4, 0, 3),
                (Visit, 4, 0, 1),
                (Parse, 7, 7, 3),
                (Visit, 7, 7, 1),
                (Parse, 10, 10, 0),
                (Suffix, 12, 10, 1),
            ],
            1,
        );
    }

    #[test]
    fn workflow_exemption_follows_bearing_and_never_suppresses_schema() {
        replay(
            "[t[f",
            Slot::WorkflowStepScalar,
            &[
                (Parse, 0, 0, 0),
                (Probe, 0, 0, 0),
                (Parse, 2, 0, 0),
                (Probe, 2, 0, 0),
                (Suffix, 4, 0, 1),
                (Bearing, 4, 0, 1),
                (Schema, 4, 0, 1),
            ],
            1,
        );
        replay(
            "[t",
            Slot::Entry,
            &[(Parse, 0, 0, 0), (Suffix, 2, 0, 1), (Bearing, 2, 0, 1)],
            1,
        );
        replay(
            "{}",
            Slot::None,
            &[(Suffix, 2, 0, 1), (Bearing, 2, 0, 0), (Schema, 2, 0, 0)],
            0,
        );
    }

    #[test]
    fn empty_scalars_do_not_read_and_invalid_consumption_never_visits() {
        replay("", Slot::Entry, &[], 0);
        replay("x[1]", Slot::Entry, &[(Parse, 1, 0, 4)], -1);
        replay(
            "[1]",
            Slot::Entry,
            &[(Parse, 0, 0, 3), (Visit, 0, 0, 0)],
            -1,
        );
        replay(
            "x",
            Slot::Entry,
            &[(Suffix, 1, 0, 1), (Bearing, 1, 0, 2)],
            -1,
        );
    }

    #[test]
    fn scope_and_governance_do_not_confuse_chronicle_and_tower() {
        for (path, plain, governed) in [
            ("tools/TOWER.yaml", Route::Tower, Route::Tower),
            ("tools/tower.yaml", Route::Yaml, Route::GovernedYaml),
            ("Chronicle/X.json", Route::Json, Route::GovernedJson),
            ("Chronicle/.yml", Route::Yaml, Route::GovernedYaml),
            ("Chronicle/X.JSON", Route::Chronicle, Route::Chronicle),
            ("chronicle/X.JSON", Route::Other, Route::Other),
            ("Chronicle", Route::Other, Route::Other),
            ("X.json\0", Route::Other, Route::Other),
        ] {
            let units: Vec<_> = path.encode_utf16().collect();
            assert_eq!(classify(&units, false), plain);
            assert_eq!(classify(&units, true), governed);
        }
    }

    #[test]
    fn format_matches_the_first_split_line_or_zero() {
        let run = |s: &str, bom, trailing| {
            check(
                &s.encode_utf16().collect::<Vec<_>>(),
                bom,
                trailing,
                s.contains('\r'),
            )
        };
        assert_eq!(run(" \r", true, true), (Format::Bom, 0));
        assert_eq!(run("a\rb", false, false), (Format::Whitespace, 0));
        assert_eq!(run("a\nb\t\n \n", false, true), (Format::Whitespace, 2));
        assert_eq!(run("a\nb ", false, true), (Format::Whitespace, 2));
        assert_eq!(run("\r\n\n", false, true), (Format::Whitespace, 1));
        for value in ["", "x", "x\n\n"] {
            assert_eq!(run(value, false, false), (Format::Ending, 0));
        }
        assert_eq!(run("\n", false, false), (Format::Clean, 0));
    }
}
