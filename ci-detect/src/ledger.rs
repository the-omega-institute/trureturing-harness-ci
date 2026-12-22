use crate::finding_order::valid_span;
use crate::policy::bootstrap::matches;
use crate::policy::ledger::{self, Format, Route};

mod slots;

fn classify(path: &[u16], resolved: bool) -> Route {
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

fn check(text: &[u16], bom: bool, trailing: bool, cr: bool) -> (Format, usize) {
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
