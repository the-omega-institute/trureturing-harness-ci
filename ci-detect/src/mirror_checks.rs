use crate::finding_order::valid_span;
use crate::policy::{
    lean_closure::nonblank,
    mirror::{self, Check, Mirror},
};

type Result<T> = std::result::Result<T, ()>;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Next,
    Header,
    Blueprint,
    Evidence,
    Parse,
    Present,
}

type Read = extern "C" fn(Field, *mut *const u16) -> i32;
type Emit = extern "C" fn(*const u16, i32) -> i32;

struct Reader {
    read: Read,
    emit: Emit,
}

impl Reader {
    fn flag(&self, field: Field) -> Result<bool> {
        let mut ptr = std::ptr::null();
        match (self.read)(field, &mut ptr) {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(()),
        }
    }

    fn text(&self, field: Field) -> Result<Option<Vec<u16>>> {
        let mut ptr = std::ptr::null();
        match (self.read)(field, &mut ptr) {
            -1 if field == Field::Parse => Ok(None),
            0 => Ok(Some(Vec::new())),
            n if n > 0 && valid_span(ptr, n as usize) => {
                // SAFETY: the synchronous reader pins this string until the next read.
                Ok(Some(
                    unsafe { std::slice::from_raw_parts(ptr, n as usize) }.to_vec(),
                ))
            }
            _ => Err(()),
        }
    }

    fn check(&self, column: Mirror) -> Result<()> {
        let field = match column {
            Mirror::Blueprint => Field::Blueprint,
            Mirror::Evidence => Field::Evidence,
        };
        let value = self.text(field)?.ok_or(())?;
        let Some(message) = message(
            column,
            &value,
            || self.text(Field::Parse),
            |_| self.flag(Field::Present),
        )?
        else {
            return Ok(());
        };
        let size = i32::try_from(message.len()).map_err(|_| ())?;
        ((self.emit)(message.as_ptr(), size) == 0)
            .then_some(())
            .ok_or(())
    }

    fn evaluate(&self) -> Result<()> {
        while self.flag(Field::Next)? {
            for column in mirror::checks(self.flag(Field::Header)?) {
                self.check(column)?;
            }
        }
        Ok(())
    }
}

// Both readers ask for a GID only after the family check, and look up
// the resolved path only after a successful parse.
pub(crate) fn message(
    column: Mirror,
    value: &[u16],
    mut parse: impl FnMut() -> Result<Option<Vec<u16>>>,
    mut present: impl FnMut(&[u16]) -> Result<bool>,
) -> Result<Option<Vec<u16>>> {
    let (family, label, missing) = match column {
        Mirror::Blueprint => (b"D5/B/", "mirror-B", "missing mirror "),
        Mirror::Evidence => (b"D5/E/", "mirror-E", "missing evidence mirror "),
    };
    let start = b"none(waiver:".map(u16::from);
    let mut step = mirror::classify(value, &start, &family.map(u16::from));
    let mut path = None;
    let message: Vec<u16> = loop {
        let hit = match step {
            Check::Reason => nonblank(&value[start.len()..value.len() - 1]),
            Check::Parse => {
                path = parse()?;
                path.is_some()
            }
            Check::Lookup => present(path.as_deref().ok_or(())?)?,
            Check::Accept => return Ok(None),
            Check::EmptyReason => {
                break format!("{label} waiver has no reason")
                    .encode_utf16()
                    .collect();
            }
            Check::Invalid => {
                break format!("{label} must be a full GID or explicit waiver")
                    .encode_utf16()
                    .collect();
            }
            Check::Missing => break missing.encode_utf16().chain(path.ok_or(())?).collect(),
        };
        step = mirror::answer(step, hit);
    };
    Ok(Some(message))
}

/// # Safety
/// Both callbacks must remain callable without unwinding until return. Text
/// supplied by read lives until the next read. Emit borrows only for its call.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_mirror_checks_v1(read: Option<Read>, emit: Option<Emit>) -> i32 {
    let (Some(read), Some(emit)) = (read, emit) else {
        return -1;
    };
    match std::panic::catch_unwind(|| Reader { read, emit }.evaluate()) {
        Ok(Ok(())) => 0,
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Field::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fixture {
        inputs: Vec<(Field, i32, Vec<u16>)>,
        calls: Vec<Field>,
        messages: Vec<String>,
        fail_emit: bool,
    }

    thread_local! { static DATA: RefCell<Fixture> = RefCell::default(); }

    extern "C" fn read(field: Field, out: *mut *const u16) -> i32 {
        DATA.with_borrow_mut(|data| {
            let index = data.calls.len();
            data.calls.push(field);
            let Some((expected, result, units)) = data.inputs.get(index) else {
                return -2;
            };
            if field != *expected {
                return -2;
            }
            // SAFETY: the reader supplies one writable pointer slot. Inputs
            // are kept unchanged throughout the call.
            unsafe {
                *out = units.as_ptr();
            }
            *result
        })
    }

    extern "C" fn emit(message: *const u16, size: i32) -> i32 {
        // SAFETY: the reader owns these units through the callback.
        let units = unsafe { std::slice::from_raw_parts(message, size as usize) };
        DATA.with_borrow_mut(|data| {
            data.messages.push(String::from_utf16_lossy(units));
            if data.fail_emit { -1 } else { 0 }
        })
    }

    fn run(inputs: &[(Field, i32, &str)], fail_emit: bool, expected: i32) -> Vec<String> {
        let inputs = inputs
            .iter()
            .map(|&(field, code, value)| {
                let units: Vec<_> = value.encode_utf16().collect();
                (
                    field,
                    if value.is_empty() {
                        code
                    } else {
                        units.len() as i32
                    },
                    units,
                )
            })
            .collect();
        DATA.set(Fixture {
            inputs,
            fail_emit,
            ..Fixture::default()
        });
        // SAFETY: both test callbacks satisfy the synchronous borrowing contract.
        assert_eq!(
            unsafe { trureturing_mirror_checks_v1(Some(read), Some(emit)) },
            expected
        );
        let data = DATA.take();
        assert_eq!(
            data.calls,
            data.inputs.iter().map(|row| row.0).collect::<Vec<_>>()
        );
        data.messages
    }

    #[test]
    fn bad_header_waiver_and_wrong_family_do_not_request_gid() {
        let messages = run(
            &[
                (Next, 1, ""),
                (Header, 0, ""),
                (Next, 1, ""),
                (Header, 1, ""),
                (Blueprint, 0, "none(waiver:\u{2007}\u{0085})"),
                (Evidence, 0, "D5/B/S0/Carrier/Ring"),
                (Next, 0, ""),
            ],
            false,
            0,
        );
        assert_eq!(
            messages,
            [
                "mirror-B waiver has no reason",
                "mirror-E must be a full GID or explicit waiver",
            ]
        );
    }

    #[test]
    fn only_resolved_path_is_looked_up_and_faults_stop_at_the_call() {
        let mut inputs = [
            (Next, 1, ""),
            (Header, 1, ""),
            (Blueprint, 0, "D5/B/invalid"),
            (Parse, -1, ""),
            (Evidence, 0, "D5/E/kernels/Proof.out--json"),
            (Parse, 0, "Evidence/D5/kernels/Proof.out.json"),
            (Present, 0, ""),
            (Next, 0, ""),
        ];
        for index in 0..inputs.len() {
            let original = inputs[index];
            inputs[index] = (original.0, -2, "");
            run(&inputs[..=index], false, -1);
            inputs[index] = original;
        }
        run(&inputs[..4], true, -1);
        let messages = run(&inputs, false, 0);
        assert_eq!(
            messages,
            [
                "mirror-B must be a full GID or explicit waiver",
                "missing evidence mirror Evidence/D5/kernels/Proof.out.json",
            ]
        );
    }
}
