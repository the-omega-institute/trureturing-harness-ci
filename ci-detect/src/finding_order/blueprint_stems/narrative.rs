use super::{Entry, Result, entry};
use crate::finding_order::valid_span;
use crate::policy::{
    blueprint::{self, Narrative},
    report_bytes_equal,
};
use indexmap::IndexSet;
use std::{
    hash::{Hash, Hasher},
    ptr, slice,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
enum Step {
    Path,
    Current,
    DeletedBytes,
    AddedBytes,
    Scan,
}

type Exchange = extern "C" fn(Step, i32, *mut *const u8, *mut i32) -> i32;

// Hashing only locates candidates. Equality compares the entire raw body.
struct Body(Vec<u8>);

impl Hash for Body {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl PartialEq for Body {
    fn eq(&self, other: &Self) -> bool {
        report_bytes_equal(&self.0, &other.0)
    }
}
impl Eq for Body {}

/// Complete both snapshot passes before scanning. Missing entries do not
/// participate in the byte groups, even when another file has an empty body.
pub(crate) fn plan<E>(
    mut rows: Vec<Narrative>,
    mut read: impl FnMut(usize, bool) -> std::result::Result<Option<Vec<u8>>, E>,
) -> std::result::Result<Vec<usize>, E> {
    let mut bodies = IndexSet::new();
    for deleted in [true, false] {
        for (i, row) in rows.iter_mut().enumerate() {
            if deleted {
                row.group = None;
            }
            if blueprint::narrative_body(*row, deleted) {
                row.group = read(i, deleted)?.map(|bytes| bodies.insert_full(Body(bytes)).0);
            }
        }
    }
    // No group is ever removed, so all assigned indices are below bodies.len().
    Ok(blueprint::narrative_plan(&rows, bodies.len()))
}

// SAFETY: each borrowed buffer stays pinned until the next callback or return.
unsafe fn run(
    mode: i32,
    count: i32,
    mut ask: impl FnMut(Step, i32, &mut *const u8, &mut i32) -> i32,
) -> Result<i32> {
    if count < 0 || !matches!(mode, 0 | 1) {
        return Err(());
    }
    let mut rows = Vec::new();
    for i in 0..count {
        let mut data = ptr::null();
        let len = usize::try_from(ask(Step::Path, i, &mut data, &mut 0)).map_err(|_| ())?;
        let path = data.cast::<u16>();
        if !valid_span(path, len) {
            return Err(());
        }
        // SAFETY: consume this pinned UTF-16 view before asking for another field.
        let source = matches!(
            entry(unsafe { slice::from_raw_parts(path, len) }),
            Some(Entry::Source(_))
        );
        if mode == 0 {
            if source {
                return Ok(1);
            }
            continue;
        }
        let mut kind = 0;
        let current = source
            && match ask(Step::Current, i, &mut data, &mut kind) {
                0 => false,
                1 => true,
                _ => return Err(()),
            };
        rows.push(Narrative {
            source,
            current,
            kind,
            group: None,
        });
    }
    if mode == 0 {
        return Ok(0);
    }

    let indices = plan(rows, |i, deleted| {
        let step = if deleted {
            Step::DeletedBytes
        } else {
            Step::AddedBytes
        };
        let mut data = ptr::null();
        match ask(step, i as i32, &mut data, &mut 0) {
            -1 => Ok(None),
            0 => Ok(Some(Vec::new())),
            n if n > 0 && valid_span(data, n as usize) => {
                // SAFETY: copy before the managed side can release its pin.
                Ok(Some(
                    unsafe { slice::from_raw_parts(data, n as usize) }.to_vec(),
                ))
            }
            _ => Err(()),
        }
    })?;
    for index in indices {
        if ask(Step::Scan, index as i32, &mut ptr::null(), &mut 0) != 0 {
            return Err(());
        }
    }
    Ok(0)
}

/// # Safety
/// The synchronous callback lends a pinned path or body until its next
/// invocation or return from this function. It cannot unwind across the ABI.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_scribe_narrative_v1(
    mode: i32,
    count: i32,
    exchange: Option<Exchange>,
) -> i32 {
    let Some(exchange) = exchange else { return -1 };
    std::panic::catch_unwind(|| {
        // SAFETY: the caller owns all buffers under the contract above.
        unsafe {
            run(mode, count, |step, i, data, kind| {
                exchange(step, i, data, kind)
            })
        }
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::{Step::*, *};

    #[test]
    fn trigger_stops_at_first_lexical_source_without_reading_files() {
        let names = [
            "Blueprint/a.md",
            "blueprint/a.scribe.cs",
            "Blueprint/x.scribe.cs",
        ]
        .map(|name| name.encode_utf16().collect::<Vec<_>>());
        let mut names = names;
        names[2][10] = 0xd800;
        let mut seen = Vec::new();
        // SAFETY: the names outlive the call, including the unpaired surrogate.
        let affected = unsafe {
            run(0, 4, |step, i, data, _| {
                seen.push((step, i));
                let name = &names[i as usize];
                *data = name.as_ptr().cast();
                name.len() as i32
            })
        };
        assert_eq!(affected, Ok(1));
        assert_eq!(seen, [(Path, 0), (Path, 1), (Path, 2)]);
    }

    #[test]
    fn snapshot_reads_finish_before_scanning_and_stop_at_first_failure() {
        let names = ["z", "b", "c", "a", "d", "e", "f", "g"].map(|stem| {
            format!("Blueprint/{stem}.scribe.cs")
                .encode_utf16()
                .collect::<Vec<_>>()
        });
        let kinds = [0, 2, 1, 3, 256, 0, 2, 0];
        let trace = [
            (Path, 0),
            (Current, 0),
            (Path, 1),
            (Current, 1),
            (Path, 2),
            (Current, 2),
            (Path, 3),
            (Current, 3),
            (Path, 4),
            (Current, 4),
            (Path, 5),
            (Current, 5),
            (Path, 6),
            (Current, 6),
            (Path, 7),
            (Current, 7),
            (DeletedBytes, 1),
            (DeletedBytes, 6),
            (AddedBytes, 0),
            (AddedBytes, 5),
            (AddedBytes, 7),
            (Scan, 2),
            (Scan, 3),
            (Scan, 4),
            (Scan, 5),
            (Scan, 6),
        ];
        for stop in 0..=trace.len() {
            let mut calls = Vec::new();
            // SAFETY: all path and body buffers outlive this invocation.
            let result = unsafe {
                run(1, names.len() as i32, |step, index, data, kind| {
                    calls.push((step, index));
                    if calls.len() == stop + 1 {
                        return -2;
                    }
                    let i = index as usize;
                    match step {
                        Path => {
                            *data = names[i].as_ptr().cast();
                            names[i].len() as i32
                        }
                        Current => {
                            *kind = kinds[i];
                            i32::from(i != 1 && i != 7)
                        }
                        DeletedBytes | AddedBytes => {
                            if i == 7 {
                                return -1;
                            }
                            *data = match i {
                                0 | 1 => b"\0\xff",
                                5 => b"\0\xfe",
                                6 => b"\0\xfd",
                                _ => unreachable!(),
                            }
                            .as_ptr();
                            2
                        }
                        Scan => 0,
                    }
                })
            };
            assert_eq!(result.is_ok(), stop == trace.len());
            assert_eq!(calls, trace[..(stop + 1).min(trace.len())]);
        }
    }

    #[test]
    fn malformed_requests_and_missing_buffers_are_rejected() {
        extern "C" fn missing(_: Step, _: i32, _: *mut *const u8, _: *mut i32) -> i32 {
            1
        }
        // SAFETY: the callback supplies no memory, rejected before dereference.
        unsafe {
            assert_eq!(trureturing_scribe_narrative_v1(0, 0, None), -1);
            for (mode, count, expected) in
                [(0, 0, 0), (1, 0, 0), (0, -1, -1), (2, 0, -1), (1, 1, -1)]
            {
                assert_eq!(
                    trureturing_scribe_narrative_v1(mode, count, Some(missing)),
                    expected
                );
            }
        }
    }
}
