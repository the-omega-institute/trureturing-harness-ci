use crate::finding_order::valid_span;
use crate::policy::canonical_headers;
use std::{collections::HashMap, ptr, slice};

type Result<T> = std::result::Result<T, ()>;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Path = 0,
    Header = 1,
    Gid = 2,
    Parse = 3,
}

type Read = extern "C" fn(Field, i32, *mut *const u16) -> i32;
type Emit = extern "C" fn(i32, *const u16, i32) -> i32;

struct Reader {
    count: usize,
    read: Read,
    emit: Emit,
}

impl Reader {
    fn text(&self, field: Field, index: usize) -> Result<Vec<u16>> {
        let index = i32::try_from(index).map_err(|_| ())?;
        let mut ptr = ptr::null();
        let length = (self.read)(field, index, &mut ptr);
        if length < 0 || !valid_span(ptr, length as usize) {
            return Err(());
        }
        // SAFETY: The synchronous callback keeps its string alive until the next read.
        Ok(unsafe { slice::from_raw_parts(ptr, length as usize) }.to_vec())
    }

    fn flag(&self, field: Field, index: usize) -> Result<bool> {
        let index = i32::try_from(index).map_err(|_| ())?;
        let mut ignored = ptr::null();
        match (self.read)(field, index, &mut ignored) {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(()),
        }
    }

    fn emit(&self, index: usize, message: &[u16]) -> Result<()> {
        let index = i32::try_from(index).map_err(|_| ())?;
        let length = i32::try_from(message.len()).map_err(|_| ())?;
        ((self.emit)(index, message.as_ptr(), length) == 0)
            .then_some(())
            .ok_or(())
    }

    fn evaluate(&self) -> Result<()> {
        evaluate(
            self.count,
            |i| self.text(Field::Path, i),
            |i| Ok(self.flag(Field::Header, i)?.then_some(i)),
            |i| self.text(Field::Gid, i),
            |i, _| self.flag(Field::Parse, i),
            |i, message| self.emit(i, message),
        )
    }
}

// Both callers enumerate the selected files before reading any header. A
// present header with an empty trimmed GID still participates in counting.
pub(crate) fn evaluate<H>(
    count: usize,
    read_path: impl Fn(usize) -> Result<Vec<u16>>,
    mut read_header: impl FnMut(usize) -> Result<Option<H>>,
    read_gid: impl Fn(H) -> Result<Vec<u16>>,
    parse: impl Fn(usize, &[u16]) -> Result<bool>,
    mut emit: impl FnMut(usize, &[u16]) -> Result<()>,
) -> Result<()> {
    let mut records: Vec<(usize, Vec<u16>, Vec<u16>)> = Vec::new();
    let mut counts: HashMap<Vec<u16>, usize> = HashMap::new();
    let invalid = "expected the canonical Lean header at byte zero (six-line legacy header or seven-line header with utility)";
    for index in 0..count {
        let path = read_path(index)?;
        let header = read_header(index)?;
        if canonical_headers::first(header.is_some()) {
            emit(index, &invalid.encode_utf16().collect::<Vec<_>>())?;
            continue;
        }
        let gid = read_gid(header.ok_or(())?)?;
        *counts.entry(gid.clone()).or_default() += 1;
        records.push((index, path, gid));
    }

    for (index, path, gid) in &records {
        // FormalFiles already selected the .lean suffix. The reference
        // takes the stem before consulting counts or the shared parser.
        let expected = &path[..path.len().checked_sub(5).ok_or(())?];
        let count = *counts.get(gid).ok_or(())?;
        let parsed = canonical_headers::needs_parse(count) && parse(*index, gid)?;
        if canonical_headers::second(count, parsed, gid, expected) {
            let mut message = Vec::new();
            append_ascii(&mut message, "GID '");
            message.extend(gid);
            append_ascii(&mut message, "' does not match '");
            message.extend(expected);
            append_ascii(&mut message, "'");
            emit(*index, &message)?;
        }
    }
    Ok(())
}

fn append_ascii(output: &mut Vec<u16>, text: &str) {
    output.extend(text.encode_utf16());
}

/// # Safety
/// Callbacks are synchronous. Read-owned UTF-16 buffers remain valid until the
/// next callback, and emit borrows its message only for the duration of the call.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_canonical_headers_v1(
    count: i32,
    read: Option<Read>,
    emit: Option<Emit>,
) -> i32 {
    let (Some(read), Some(emit)) = (read, emit) else {
        return -1;
    };
    if count < 0 {
        return -1;
    }
    match std::panic::catch_unwind(|| {
        Reader {
            count: count as usize,
            read,
            emit,
        }
        .evaluate()
    }) {
        Ok(Ok(())) => 0,
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fixture {
        calls: Vec<(Field, i32)>,
        rows: Vec<(Vec<u16>, bool, Vec<u16>, bool)>,
        messages: Vec<(i32, String)>,
        fail_at: Option<usize>,
        fail_emit: bool,
    }

    thread_local! { static DATA: RefCell<Fixture> = RefCell::default(); }

    extern "C" fn read(field: Field, index: i32, out: *mut *const u16) -> i32 {
        DATA.with_borrow_mut(|data| {
            let call = data.calls.len();
            data.calls.push((field, index));
            if data.fail_at == Some(call) {
                return -2;
            }
            let Some((path, header, gid, parsed)) = data.rows.get(index as usize) else {
                return -2;
            };
            if field == Field::Header {
                return i32::from(*header);
            }
            if field == Field::Parse {
                return i32::from(*parsed);
            }
            let units = if field == Field::Path { path } else { gid };
            // SAFETY: `out` is null only for boolean fields.
            unsafe {
                *out = units.as_ptr();
            }
            units.len() as i32
        })
    }

    extern "C" fn emit(index: i32, message: *const u16, length: i32) -> i32 {
        DATA.with_borrow_mut(|data| {
            if data.fail_emit {
                return -1;
            }
            let units = unsafe { slice::from_raw_parts(message, length as usize) };
            data.messages.push((index, String::from_utf16_lossy(units)));
            0
        })
    }

    fn run(rows: &[(&str, bool, &str, bool)]) -> Vec<(i32, String)> {
        DATA.set(Fixture {
            rows: rows
                .iter()
                .map(|(path, header, gid, parsed)| {
                    (
                        path.encode_utf16().collect(),
                        *header,
                        gid.encode_utf16().collect(),
                        *parsed,
                    )
                })
                .collect(),
            ..Fixture::default()
        });
        let status =
            unsafe { trureturing_canonical_headers_v1(rows.len() as i32, Some(read), Some(emit)) };
        assert_eq!(status, 0);
        DATA.take().messages
    }

    #[test]
    fn invalid_headers_are_emitted_before_unique_mismatches() {
        let messages = run(&[
            ("D5/S0/A/Bad.lean", false, "", false),
            ("D5/S0/A/Good.lean", true, "D5/S0/A/Wrong", true),
        ]);
        assert_eq!(messages[0].0, 0);
        assert!(
            messages[0]
                .1
                .starts_with("expected the canonical Lean header")
        );
        assert_eq!(
            messages[1],
            (
                1,
                "GID 'D5/S0/A/Wrong' does not match 'D5/S0/A/Good'".into()
            )
        );
    }

    #[test]
    fn reader_keeps_two_pass_callback_order_and_short_circuits_invalid_headers() {
        DATA.set(Fixture {
            rows: vec![
                (
                    "D5/S0/A/Bad.lean".encode_utf16().collect(),
                    false,
                    vec![],
                    false,
                ),
                (
                    "D5/S0/A/Good.lean".encode_utf16().collect(),
                    true,
                    "D5/S0/A/Wrong".encode_utf16().collect(),
                    true,
                ),
            ],
            ..Fixture::default()
        });
        assert_eq!(
            unsafe { trureturing_canonical_headers_v1(2, Some(read), Some(emit)) },
            0
        );
        let data = DATA.take();
        assert_eq!(
            data.calls,
            vec![
                (Field::Path, 0),
                (Field::Header, 0),
                (Field::Path, 1),
                (Field::Header, 1),
                (Field::Gid, 1),
                (Field::Parse, 1),
            ]
        );
    }

    #[test]
    fn duplicate_or_unparsed_gids_do_not_emit_mismatch() {
        assert!(
            run(&[
                ("D5/S0/A/One.lean", true, "D5/S0/A/Other", true),
                ("D5/S0/A/Two.lean", true, "D5/S0/A/Other", true),
                ("D5/S0/A/Three.lean", true, "bad", false),
            ])
            .is_empty()
        );
    }

    #[test]
    fn empty_and_invalid_callback_inputs_fail_closed() {
        // FormalFiles never supplies this malformed path. An invalid length
        // must not be sliced or passed to the parser.
        DATA.set(Fixture {
            rows: vec![(vec![120], true, vec![65], false)],
            ..Fixture::default()
        });
        assert_eq!(
            unsafe { trureturing_canonical_headers_v1(1, Some(read), Some(emit)) },
            -1
        );
        assert!(!DATA.take().calls.iter().any(|(f, _)| *f == Field::Parse));
        DATA.set(Fixture {
            rows: vec![("D5/A.lean".encode_utf16().collect(), true, vec![], true)],
            fail_at: Some(0),
            ..Fixture::default()
        });
        assert_eq!(
            unsafe { trureturing_canonical_headers_v1(1, Some(read), Some(emit)) },
            -1
        );
        assert_eq!(
            unsafe { trureturing_canonical_headers_v1(0, Some(read), Some(emit)) },
            0
        );
        assert_eq!(
            unsafe { trureturing_canonical_headers_v1(-1, Some(read), Some(emit)) },
            -1
        );
        assert_eq!(
            unsafe { trureturing_canonical_headers_v1(0, None, Some(emit)) },
            -1
        );
        DATA.take();
    }

    #[test]
    fn second_pass_and_emit_failures_do_not_poison_the_next_invocation() {
        DATA.set(Fixture {
            rows: vec![(
                "D5/S0/A/One.lean".encode_utf16().collect(),
                true,
                "D5/S0/A/One".encode_utf16().collect(),
                true,
            )],
            fail_at: Some(3),
            ..Fixture::default()
        });
        assert_eq!(
            unsafe { trureturing_canonical_headers_v1(1, Some(read), Some(emit)) },
            -1
        );
        DATA.take();

        DATA.set(Fixture {
            rows: vec![(
                "D5/S0/A/Bad.lean".encode_utf16().collect(),
                false,
                vec![],
                false,
            )],
            fail_emit: true,
            ..Fixture::default()
        });
        assert_eq!(
            unsafe { trureturing_canonical_headers_v1(1, Some(read), Some(emit)) },
            -1
        );
        DATA.take();
        assert!(run(&[("D5/S0/A/One.lean", true, "D5/S0/A/One", true)]).is_empty());
    }
}
