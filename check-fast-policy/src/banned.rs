use crate::{
    Check, assertion,
    diagnostics::{collection, quoted},
    policy,
};
use regex::Regex;
use std::{
    collections::{BTreeSet, HashSet},
    sync::LazyLock,
};

// Assertions are independent of the symbol file supplied by the caller.
const DELAYS: [&str; 8] = [
    "M:System.Threading.Thread.Sleep(System.Int32);Use an injected synchronization primitive outside deterministic tests.",
    "M:System.Threading.Thread.Sleep(System.TimeSpan);Use an injected synchronization primitive outside deterministic tests.",
    "M:System.Threading.Tasks.Task.Delay(System.Int32);Use virtual time or an injected synchronization primitive.",
    "M:System.Threading.Tasks.Task.Delay(System.Int32,System.Threading.CancellationToken);Use virtual time or an injected synchronization primitive.",
    "M:System.Threading.Tasks.Task.Delay(System.TimeSpan);Use virtual time or an injected synchronization primitive.",
    "M:System.Threading.Tasks.Task.Delay(System.TimeSpan,System.Threading.CancellationToken);Use virtual time or an injected synchronization primitive.",
    "M:System.Threading.Tasks.Task.Delay(System.TimeSpan,System.TimeProvider);Use virtual time or an injected synchronization primitive.",
    "M:System.Threading.Tasks.Task.Delay(System.TimeSpan,System.TimeProvider,System.Threading.CancellationToken);Use virtual time or an injected synchronization primitive.",
];
const STOPWATCH: &str = "T:System.Diagnostics.Stopwatch;Do not make test verdicts or diagnostics depend on machine speed.";
const MARKER: &str = "// banned-api-proof";

// File.ReadLines recognizes CR, LF and CRLF. The diagnostic comparison below
// deliberately uses Split('\n') even for files with standalone CR characters.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut remaining = text;
    std::iter::from_fn(move || {
        if remaining.is_empty() {
            return None;
        }
        let Some(end) = remaining.find(['\r', '\n']) else {
            return Some(std::mem::take(&mut remaining));
        };
        let (line, rest) = remaining.split_at(end);
        remaining = rest.strip_prefix("\r\n").unwrap_or(&rest[1..]);
        Some(line)
    })
}

pub fn marker_count(text: &str) -> Check {
    let marks = lines(text)
        .map(|line| line.contains(MARKER))
        .collect::<Vec<_>>();
    let count = policy::count_marked(&marks);
    if policy::marker_count(count) {
        Ok(())
    } else {
        Err(assertion(format!(
            "Assert.Equal() Failure: Values differ\nExpected: 27\nActual:   {count}"
        )))
    }
}

pub fn determinism(text: &str) -> Check {
    let mut set = HashSet::new();
    let entries = lines(text).filter(|s| set.insert(*s)).collect::<Vec<_>>();
    let bytes = entries.iter().map(|s| s.as_bytes()).collect::<Vec<_>>();
    let contains = |required: &str| policy::contains_entry(&bytes, required.as_bytes());
    let missing = |item: &str| {
        format!(
            "Assert.Contains() Failure: Item not found in set\nSet:       {}\nNot found: {}",
            collection(&entries, quoted),
            quoted(item)
        )
    };
    let present = DELAYS.map(contains);
    if policy::first_mismatch(&present) != DELAYS.len() {
        let count = present.iter().filter(|p| !**p).count();
        let mut message =
            format!("Assert.All() Failure: {count} out of 8 items in the collection did not pass.");
        for (i, entry) in DELAYS.iter().enumerate().filter(|(i, _)| !present[*i]) {
            let error = missing(entry).replace('\n', "\n            ");
            message.push_str(&format!(
                "\n[{i}]: Item:  {}\n     Error: {error}",
                quoted(entry)
            ));
        }
        return Err(assertion(message));
    }
    if !contains(STOPWATCH) {
        return Err(assertion(missing(STOPWATCH)));
    }
    Ok(())
}

// Same accepted diagnostic coordinates as the compiler proof validator.
static DIAGNOSTIC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"BannedApiViolations\.cs\((\d+),\d+\): error RS0030:").unwrap());

fn validate(exit: i32, output: &str, source: &str) -> bool {
    let expected = source
        .split('\n')
        .enumerate()
        .filter_map(|(i, s)| s.contains(MARKER).then_some(i + 1))
        .collect::<Vec<_>>();
    let Ok(actual) = DIAGNOSTIC
        .captures_iter(output)
        .map(|c| c[1].parse::<usize>())
        .collect::<Result<BTreeSet<_>, _>>()
    else {
        return false;
    };
    let errors_match = output
        .split('\n')
        .filter(|line| line.contains(": error "))
        .all(|line| line.contains(": error RS0030:"));
    policy::compilation_proof_matches(
        exit == 1,
        !expected.is_empty(),
        errors_match,
        policy::proof_rows_match(&expected, &actual.into_iter().collect::<Vec<_>>()),
    )
}

// These strings are the original assertion's positive and negative inputs.
// They are never reported as compiler observations.
pub fn exercise_validator(source: &str) -> Check {
    let diagnostics = source
        .split('\n')
        .enumerate()
        .filter(|(_, s)| s.contains(MARKER))
        .map(|(i, _)| {
            format!(
                "BannedApiViolations.cs({},1): error RS0030: forbidden symbol",
                i + 1
            )
        })
        .collect::<Vec<_>>();
    let output = diagnostics.join("\n");
    if !validate(1, &output, source) {
        return Err(assertion(
            "Assert.True() Failure\nExpected: True\nActual:   False",
        ));
    }
    if validate(0, &output, source)
        || validate(1, &diagnostics[1..].join("\n"), source)
        || validate(
            1,
            &format!("{output}\nproject: error MSB1009: missing project"),
            source,
        )
    {
        return Err(assertion(
            "Assert.False() Failure\nExpected: False\nActual:   True",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_coordinates_are_distinct_sorted_and_complete() {
        let source = "a // banned-api-proof\nb\nc // banned-api-proof";
        let first = "BannedApiViolations.cs(1,2): error RS0030: blocked";
        let last = "BannedApiViolations.cs(3,2): error RS0030: blocked";
        let complete = format!("{last}\n{first}\n{last}");
        assert!(validate(1, &complete, source));
        assert!(!validate(0, &complete, source));
        assert!(!validate(1, last, source));
        assert!(!validate(
            1,
            &format!("{complete}\nproject: error MSB1009: missing project"),
            source
        ));
        assert!(!validate(1, &complete.replace("(3,", "(2,"), source));
        assert!(!validate(1, "", "no markers"));
    }
}
