//! The installed library assembles the same count requests consumed by run and
//! run_delta. Material selection and the bounded evaluator process stay with the host.
use super::{Change, Counts, Delta, Directory, Row};
use crate::{capacity_facts, finding_order::valid_span, policy};
use serde::Serialize;
use serde_json::ser::{CharEscape, Formatter};
use std::{collections::HashMap, io, slice};

// Match the default System.Text.Json string encoding on the evaluator pipe.
struct RequestFormat;

impl Formatter for RequestFormat {
    fn write_string_fragment<W: io::Write + ?Sized>(
        &mut self,
        out: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        for unit in fragment.encode_utf16() {
            if policy::stage_json::escape_width(unit) == 1 {
                out.write_all(&[unit as u8])?;
            } else {
                write!(out, "\\u{unit:04X}")?;
            }
        }
        Ok(())
    }

    fn write_char_escape<W: io::Write + ?Sized>(
        &mut self,
        out: &mut W,
        escape: CharEscape,
    ) -> io::Result<()> {
        match escape {
            CharEscape::Quote => out.write_all(br"\u0022"),
            CharEscape::AsciiControl(c) => write!(out, "\\u{c:04X}"),
            other => serde_json::ser::CompactFormatter.write_char_escape(out, other),
        }
    }
}

fn encode(value: &impl Serialize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes,
            RequestFormat,
        ))
        .ok()?;
    Some(bytes)
}

pub(crate) fn current(
    [soft, hard, tolerance]: [u32; 3],
    paths: &[&[u16]],
    materials: &[&[u16]],
    mut lines: impl FnMut(usize) -> Option<u32>,
) -> Option<Vec<u8>> {
    let inputs: Vec<_> = materials
        .iter()
        .map(|p| (capacity_facts::exclusions(p), None))
        .collect();
    let mut artifacts = Vec::new();
    for (row, body) in policy::capacity_inputs(false, &inputs) {
        artifacts.push(Row {
            path: String::from_utf16_lossy(materials[row]),
            count: lines(body?)?,
        });
    }
    let directories = capacity_facts::groups(paths, None, false)
        .into_iter()
        .map(|(path, group)| Row {
            path: String::from_utf16_lossy(path),
            count: group.count as u32,
        })
        .collect();
    encode(&Counts {
        soft,
        hard,
        tolerance,
        artifacts,
        directories,
    })
}

pub(crate) fn delta(
    [document, limit, tolerance]: [u32; 3],
    paths: &[&[u16]],
    baseline: &[&[u16]],
    entries: &[&[u16]],
    kinds: &[i32],
    mut lines: impl FnMut(usize) -> Option<u32>,
) -> Option<Vec<u8>> {
    let files: HashMap<_, _> = paths
        .iter()
        .copied()
        .enumerate()
        .map(|(i, p)| (p, i))
        .collect();
    let inputs: Vec<_> = entries.iter().map(|p| (0, files.get(p).copied())).collect();
    let mut changes = Vec::new();
    for (row, body) in policy::capacity_inputs(true, &inputs) {
        // RawChangeKind.ToString also forwards unnamed values to the evaluator.
        let kind = match kinds[row] {
            0 => "Added".to_owned(),
            1 => "Modified".to_owned(),
            2 => "Deleted".to_owned(),
            3 => "Copied".to_owned(),
            other => other.to_string(),
        };
        changes.push(Change {
            path: String::from_utf16_lossy(entries[row]),
            kind,
            lines: match body {
                Some(index) => Some(lines(index)?),
                None => None,
            },
        });
    }
    let directories = capacity_facts::groups(paths, Some(baseline), false)
        .into_iter()
        .map(|(path, group)| Directory {
            path: String::from_utf16_lossy(path),
            present: group.present,
        })
        .collect();
    encode(&Delta {
        document,
        limit: limit as usize,
        tolerance: tolerance as usize,
        changes,
        directories,
    })
}

// SAFETY: The caller pins the table and each individual allocation for 'a.
unsafe fn table<'a, T>(ptr: *const T, n: i32) -> Option<&'a [T]> {
    if n == 0 {
        return Some(&[]);
    }
    let size = usize::try_from(n).ok()?;
    if !valid_span(ptr, size) {
        return None;
    }
    // SAFETY: The caller guarantees the checked span is initialized and pinned.
    Some(unsafe { slice::from_raw_parts(ptr, size) })
}

unsafe fn names<'a>(data: *const *const u16, sizes: *const i32, n: i32) -> Option<Vec<&'a [u16]>> {
    // SAFETY: Both tables have n entries, and each string has its stated length.
    unsafe {
        table(data, n)?
            .iter()
            .zip(table(sizes, n)?)
            .map(|(&ptr, &len)| table(ptr, len))
            .collect()
    }
}

type Body = extern "C" fn(i32) -> i32;
type Receive = extern "C" fn(*const u8, i32) -> i32;

/// Mode 0 uses registered materials. Mode 1 uses ordered changes and appends
/// baseline paths after the candidate inventory. Each mode takes three limits.
/// # Safety
/// The host pins all input spans for this synchronous call.
/// The body callback returns the result of the native line counter. The receiver must copy the request before returning.
/// Neither callback may unwind into Rust.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_capacity_request_v1(
    mode: i32,
    limits: *const u32,
    inventory: *const *const u16,
    sizes: *const i32,
    total: i32,
    candidate: i32,
    entries: *const *const u16,
    lengths: *const i32,
    count: i32,
    kinds: *const i32,
    read: Option<Body>,
    receive: Option<Receive>,
) -> i32 {
    std::panic::catch_unwind(|| {
        if !(0..=1).contains(&mode)
            || !(0..=total).contains(&candidate)
            || (mode == 0 && total != candidate)
        {
            return None;
        }
        let read = read?;
        let receive = receive?;
        // SAFETY: The pinned input tables have the declared sizes for this call.
        let limits = unsafe { table(limits, 3) }?.try_into().ok()?;
        let files = unsafe { names(inventory, sizes, total) }?;
        let (paths, baseline) = files.split_at(candidate as usize);
        let rows = unsafe { names(entries, lengths, count) }?;
        let lines = |index: usize| {
            let count = read(i32::try_from(index).ok()?);
            (count > 0).then_some(count as u32)
        };
        let bytes = if mode == 0 {
            current(limits, paths, &rows, lines)?
        } else {
            // SAFETY: The delta caller supplies one discriminant per change.
            let kinds = unsafe { table(kinds, count) }?;
            delta(limits, paths, baseline, &rows, kinds, lines)?
        };
        let len = i32::try_from(bytes.len()).ok()?;
        (receive(bytes.as_ptr(), len) == 0).then_some(0)
    })
    .ok()
    .flatten()
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn units(path: &str) -> Vec<u16> {
        path.encode_utf16().collect()
    }

    #[test]
    fn current_uses_registered_order_but_only_counts_real_paths_once() {
        let names = ["z/a", "a/b", "z/a", "z/c", "Problems/a.md", "file.json"].map(units);
        let materials = [
            "Library/q.MD",
            "published",
            "x.toml",
            "Problems/a.md",
            "published",
        ]
        .map(units);
        let mut reads = Vec::new();
        let request = current(
            [800, 1000, 1],
            &names.each_ref().map(Vec::as_slice),
            &materials.each_ref().map(Vec::as_slice),
            |i| {
                reads.push(i);
                Some(if i == 3 { 1001 } else { 801 })
            },
        )
        .unwrap();
        assert_eq!(reads, [1, 3, 4]);
        assert_eq!(
            serde_json::from_slice::<Value>(&request).unwrap(),
            json!({
                "soft":800, "hard":1000, "tolerance":1,
                "artifacts":[{"path":"published","count":801},{"path":"Problems/a.md","count":1001},
                             {"path":"published","count":801}],
                "directories":[{"path":"z","count":2},{"path":"a","count":1},{"path":".","count":1}]
            })
        );
        let mut output = Vec::new();
        super::super::run(request.as_slice(), &mut output).unwrap();
        let findings: Vec<Value> = serde_json::from_slice(&output).unwrap();
        assert_eq!(
            findings.iter().map(|v| &v["Path"]).collect::<Vec<_>>(),
            ["published", "Problems/a.md", "published", "z"]
        );
    }

    #[test]
    fn delta_joins_before_encoding_and_does_not_read_missing_bodies() {
        let first = [0xd800u16, 47, 97];
        let second = [0xd801u16, 47, 97];
        let doc = units("Library/a.Md");
        let absent = units("Library/gone.md");
        let mut reads = Vec::new();
        let request = delta(
            [3000, 0, 192],
            &[&first, &doc, &second],
            &[&first],
            &[&second, &absent, &doc, &first],
            &[3, 2, 0, 1],
            |index| {
                reads.push(index);
                Some(3000 + index as u32)
            },
        )
        .unwrap();
        assert_eq!(reads, [2, 1, 0]);
        let parsed = serde_json::from_slice::<Value>(&request).unwrap();
        assert_eq!(
            parsed["changes"],
            json!([
                {"path":"�/a","kind":"Copied","lines":3002},
                {"path":"Library/gone.md","kind":"Deleted","lines":null},
                {"path":"Library/a.Md","kind":"Added","lines":3001},
                {"path":"�/a","kind":"Modified","lines":3000}
            ])
        );
        assert_eq!(
            parsed["directories"],
            json!([
                {"path":"�","present":[true]}, {"path":"Library","present":[false]},
                {"path":"�","present":[false]}
            ])
        );
        let mut output = Vec::new();
        super::super::run_delta(request.as_slice(), &mut output).unwrap();
        let findings: Vec<Value> = serde_json::from_slice(&output).unwrap();
        assert_eq!(findings[0]["Path"], "Library/a.Md");
        assert_eq!(findings[1]["Observe"], true);
        assert_eq!(findings[3]["Observe"], false);
    }

    #[test]
    fn body_errors_stop_immediately_and_unknown_kinds_reach_the_evaluator() {
        let paths = [&[97u16][..], &[98u16][..]];
        let mut calls = Vec::new();
        assert!(
            current([800, 1000, 192], &[], &paths, |i| {
                calls.push(i);
                None
            })
            .is_none()
        );
        assert_eq!(calls, [0]);
        calls.clear();
        assert!(
            delta([3000, 96, 192], &paths, &[], &paths, &[2, 3], |i| {
                calls.push(i);
                None
            })
            .is_none()
        );
        assert_eq!(calls, [0]);
        let req = delta(
            [3000, 96, 192],
            &[],
            &[],
            &paths,
            &[-1, 42],
            |_| unreachable!(),
        )
        .unwrap();
        assert!(super::super::run_delta(req.as_slice(), Vec::new()).is_err());
    }

    #[test]
    fn request_uses_managed_json_escapes() {
        assert_eq!(
            encode(&"\"+<&\u{1b}\n\\🐚").unwrap(),
            br#""\u0022\u002B\u003C\u0026\u001B\n\\\uD83D\uDC1A""#
        );
    }

    #[test]
    fn invalid_tables_and_failed_callbacks_never_publish_partial_output() {
        use std::ptr::null;
        extern "C" fn fail(_: i32) -> i32 {
            -1
        }
        extern "C" fn receive(_: *const u8, _: i32) -> i32 {
            0
        }
        let path = units("x");
        let call = |mode, total, current, ptr, size, kinds| unsafe {
            trureturing_capacity_request_v1(
                mode,
                [800, 1000, 192].as_ptr(),
                null(),
                null(),
                total,
                current,
                [ptr].as_ptr(),
                [size].as_ptr(),
                1,
                kinds,
                Some(fail),
                Some(receive),
            )
        };
        assert_eq!(call(2, 0, 0, path.as_ptr(), 1, null()), -1);
        assert_eq!(call(0, 1, 1, path.as_ptr(), 1, null()), -1);
        assert_eq!(call(0, 0, 0, null(), 1, null()), -1);
        assert_eq!(call(0, 0, 0, path.as_ptr(), -1, null()), -1);
        assert_eq!(call(1, 0, 0, path.as_ptr(), 1, null()), -1);
        assert_eq!(call(0, 0, 0, path.as_ptr(), 1, null()), -1);
        assert_eq!(call(1, 0, 0, path.as_ptr(), 1, [2].as_ptr()), 0);
    }
}
