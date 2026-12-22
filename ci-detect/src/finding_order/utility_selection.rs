use crate::policy::utility_selection::{self as policy, Source, Step};
use std::{ptr, slice};

type Exchange = extern "C" fn(Step, i32, *mut *const u8, *mut *const u8, *mut i32) -> i32;

struct Reader(Exchange);

// SAFETY: positive lengths borrow a single pinned allocation until the
// next callback. Empty raw byte spans may have a null address.
unsafe fn view<'a, T>(p: *const T, length: i32) -> Result<&'a [T], ()> {
    let len = usize::try_from(length).map_err(|_| ())?;
    if len == 0 {
        return Ok(&[]);
    }
    if !super::valid_span(p, len) {
        return Err(());
    }
    // SAFETY: the span was checked and the managed owner keeps it pinned.
    Ok(unsafe { slice::from_raw_parts(p, len) })
}

impl Reader {
    fn flag(&self, step: Step, index: i32) -> Result<bool, ()> {
        match (self.0)(step, index, &mut ptr::null(), &mut ptr::null(), &mut 0) {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(()),
        }
    }

    fn affected(&mut self, count: i32) -> Result<bool, ()> {
        let mut step = Step::Implementation;
        loop {
            let hit = match step {
                Step::Accept => return Ok(true),
                Step::Skip => return Ok(false),
                Step::Selected | Step::Headers => {
                    policy::first(self, 0, count, step == Step::Headers)? < count
                }
                _ => self.flag(step, -1)?,
            };
            step = policy::gate(step, hit);
        }
    }
}

impl Source for Reader {
    fn test(&mut self, index: i32, headers: bool) -> Result<bool, ()> {
        let mut step = if headers { Step::Path } else { Step::Current };
        loop {
            step = match step {
                Step::Accept => return Ok(true),
                Step::Skip => return Ok(false),
                Step::Path => {
                    let mut data = ptr::null();
                    let len = (self.0)(step, index, &mut data, &mut ptr::null(), &mut 0);
                    // SAFETY: the UTF-16 path is consumed before the next exchange.
                    policy::route(unsafe { view(data.cast::<u16>(), len) }?, headers)
                }
                Step::Bytes => {
                    let (mut now, mut old, mut size) = (ptr::null(), ptr::null(), 0);
                    let len = (self.0)(step, index, &mut now, &mut old, &mut size);
                    // SAFETY: both raw bodies are pinned together for comparison.
                    unsafe { policy::compare(view(now, len)?, view(old, size)?) }
                }
                _ => policy::advance(step, self.flag(step, index)?, headers),
            };
        }
    }
}

/// # Safety
/// The synchronous callback may not unwind. Path replies supply UTF-16
/// units and Bytes replies supply both byte spans, readable until the next
/// callback or return. No pointer or cursor is retained across MoveNext.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_utility_selection_v1(
    mode: i32,
    count: i32,
    exchange: Option<Exchange>,
) -> i32 {
    if count < 0 {
        return -1;
    }
    std::panic::catch_unwind(|| {
        let mut reader = Reader(exchange.ok_or(())?);
        match mode {
            0 if count == 1 => reader.test(0, false).map(i32::from),
            1 => reader.affected(count).map(i32::from),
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
    use Step::*;

    #[test]
    fn exact_lexical_routes_leave_pin_conversion_to_the_reader() {
        for (path, expected) in [
            ("Golden/Frozen/state/", FirstPinBase),
            ("Golden/Frozen/state/bad.json", FirstPinBase),
            ("Golden/Frozen/state/a.lean", FirstPinBase),
            ("Golden/Frozen/state", Skip),
            ("Golden/Frozen/stateful/a.lean", Skip),
            ("D5/.lean", Previous),
            ("D5/a/b.lean", Previous),
            ("D5/X.Lean", Skip),
            ("d5/X.lean", Skip),
            ("D5/X.lean\0", Skip),
        ] {
            let units: Vec<_> = path.encode_utf16().collect();
            assert_eq!(policy::route(&units, false), expected);
            assert_eq!(
                policy::route(&units, true),
                if expected == Previous {
                    Canonical
                } else {
                    Skip
                }
            );
        }
        let mut units = b"D5/".map(u16::from).to_vec();
        units.push(0xd800);
        units.extend(b".lean".map(u16::from));
        assert_eq!(policy::route(&units, false), Previous);
        assert_eq!(policy::advance(Canonical, false, false), Accept);
        assert_eq!(policy::advance(Canonical, false, true), Skip);
        assert_eq!(policy::compare(&[255, 0], &[255, 0]), Skip);
        assert_eq!(policy::compare(&[255, 0], &[255, 1]), Canonical);
        assert_eq!(policy::compare(&[], &[0]), Canonical);
    }

    #[test]
    fn cursor_keeps_input_order_and_defers_later_errors() {
        struct Probe(Vec<(i32, bool)>);
        impl Source for Probe {
            fn test(&mut self, i: i32, headers: bool) -> Result<bool, ()> {
                self.0.push((i, headers));
                if i == 3 { Err(()) } else { Ok(i == 1) }
            }
        }
        let mut reader = Probe(Vec::new());
        assert_eq!(policy::first(&mut reader, 0, 4, false), Ok(1));
        assert_eq!(reader.0, [(0, false), (1, false)]);
        assert_eq!(policy::first(&mut reader, 2, 4, false), Err(()));
        assert_eq!(policy::first(&mut reader, 0, 4, true), Ok(1));
        assert_eq!(policy::first(&mut reader, 4, 4, true), Ok(4));
        assert_eq!(
            &reader.0[2..],
            [(2, false), (3, false), (0, true), (1, true)]
        );
    }

    #[test]
    fn gates_stop_on_each_hit_and_propagate_the_first_callback_failure() {
        use std::cell::RefCell;
        thread_local! {
            static CALLS: RefCell<Vec<(Step,i32)>> = const { RefCell::new(Vec::new()) };
            static STOP: std::cell::Cell<(usize,i32)> = const { std::cell::Cell::new((0,0)) };
        }
        extern "C" fn reply(
            step: Step,
            i: i32,
            data: *mut *const u8,
            old: *mut *const u8,
            size: *mut i32,
        ) -> i32 {
            let n = CALLS.with_borrow_mut(|calls| {
                calls.push((step, i));
                calls.len()
            });
            let (stop, status) = STOP.get();
            if n == stop {
                return status;
            }
            match step {
                Implementation | Template => 0,
                Current | Previous | Canonical | Pinned | Header => 1,
                Path => {
                    static NAME: [u16; 9] = [68, 53, 47, 88, 46, 108, 101, 97, 110];
                    // SAFETY: the exchange provides writable slots; all buffers are static.
                    unsafe {
                        *data = NAME.as_ptr().cast();
                    }
                    NAME.len() as i32
                }
                Bytes => {
                    unsafe {
                        *data = b"now".as_ptr();
                        *old = b"old".as_ptr();
                        *size = 3;
                    }
                    3
                }
                _ => -1,
            }
        }
        let run = |stop, status| {
            STOP.set((stop, status));
            let result = unsafe { trureturing_utility_selection_v1(1, 1, Some(reply)) };
            (result, CALLS.take())
        };
        let full = [
            (Implementation, -1),
            (Template, -1),
            (Current, 0),
            (Path, 0),
            (Previous, 0),
            (Bytes, 0),
            (Canonical, 0),
            (Pinned, 0),
            (Path, 0),
            (Canonical, 0),
            (Pinned, 0),
            (Header, 0),
        ];
        for end in 1..=full.len() {
            assert_eq!(run(end, -1), (-1, full[..end].to_vec()));
            assert_eq!(run(0, 0), (1, full.to_vec()));
        }
        for (end, status) in [(1, 1), (2, 1), (8, 0), (12, 1)] {
            assert_eq!(run(end, status), (1, full[..end].to_vec()));
        }
        assert_eq!(run(12, 0), (0, full.to_vec()));
    }

    #[test]
    fn invalid_transactions_fail_and_an_empty_pass_recovers() {
        extern "C" fn bad(
            step: Step,
            _: i32,
            _: *mut *const u8,
            _: *mut *const u8,
            _: *mut i32,
        ) -> i32 {
            match step {
                Current | Path => 1,
                _ => -1,
            }
        }
        extern "C" fn empty(
            _: Step,
            _: i32,
            _: *mut *const u8,
            _: *mut *const u8,
            _: *mut i32,
        ) -> i32 {
            0
        }
        let call = |m, n, cb| unsafe { trureturing_utility_selection_v1(m, n, cb) };
        assert_eq!(call(0, 1, None), -1);
        assert_eq!(call(0, 1, Some(bad)), -1);
        assert_eq!(call(0, 0, Some(bad)), -1);
        assert_eq!(call(0, 2, Some(bad)), -1);
        assert_eq!(call(1, -1, Some(empty)), -1);
        assert_eq!(call(1, 0, Some(bad)), -1);
        assert_eq!(call(2, 0, Some(empty)), -1);
        assert_eq!(call(1, 0, Some(empty)), 0);
        assert_eq!(call(0, 1, Some(empty)), 0);
    }
}
