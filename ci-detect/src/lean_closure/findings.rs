use crate::{finding_order::valid_span, policy::lean_closure as policy};
use std::collections::BTreeSet;

type Text = Vec<u16>;
// Ordinal comparison puts null before the empty string. Join renders both
// as empty fields, but membership and duplicate elimination distinguish them.
type Name = Option<Text>;
type Result<T> = std::result::Result<T, ()>;

// The caller enumerates the original report. Borrow a single field up to the
// next read and copy its UTF-16 code units without scalar conversion.
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Path,
    Error,
    Declarations,
    Kind,
    Name,
    Count,
    Axiom,
}

type Read = extern "C" fn(Field, i32, i32, i32, *mut *const u16) -> i32;
type Emit = extern "C" fn(i32, *const u16, i32) -> i32;

mod scoped;
pub(crate) use scoped::evaluate as scoped_findings;

trait Report {
    fn file(&mut self, index: i32) -> Result<impl File + '_>;
}

struct Callbacks(Read, Emit);
impl Report for Callbacks {
    fn file(&mut self, index: i32) -> Result<impl File + '_> {
        Ok(CallbackFile {
            index,
            read: self.0,
            emit: self.1,
        })
    }
}

struct CallbackFile {
    index: i32,
    read: Read,
    emit: Emit,
}

fn equals(units: &[u16], name: &str) -> bool {
    units.iter().copied().eq(name.encode_utf16())
}

impl File for CallbackFile {
    fn count(&self, field: Field, row: i32) -> Result<i32> {
        let n = (self.read)(field, self.index, row, 0, &mut std::ptr::null());
        (n >= 0).then_some(n).ok_or(())
    }

    fn text(&self, field: Field, row: i32, col: i32) -> Result<Name> {
        let mut ptr = std::ptr::null();
        let n = (self.read)(field, self.index, row, col, &mut ptr);
        match n {
            -1 => Ok(None),
            0 => Ok(Some(Vec::new())),
            n if n > 0 && valid_span(ptr, n as usize) => {
                // SAFETY: the managed callback pins the returned string until the next read.
                Ok(Some(
                    unsafe { std::slice::from_raw_parts(ptr, n as usize) }.to_vec(),
                ))
            }
            _ => Err(()),
        }
    }

    fn emit(&mut self, message: Text, size: i32) -> Result<()> {
        ((self.emit)(self.index, message.as_ptr(), size) == 0)
            .then_some(())
            .ok_or(())
    }
}

// Keep the installed reader's field order, including the first failing read.
trait File {
    fn count(&self, field: Field, row: i32) -> Result<i32>;
    fn text(&self, field: Field, row: i32, col: i32) -> Result<Name>;
    fn emit(&mut self, message: Text, size: i32) -> Result<()>;

    fn finding(&mut self, prefix: &str, names: impl IntoIterator<Item = Name>) -> Result<()> {
        let mut message = Text::from_iter(prefix.encode_utf16());
        for (i, name) in names.into_iter().enumerate() {
            if i > 0 {
                message.extend(", ".encode_utf16());
            }
            if let Some(units) = name {
                message.extend(units);
            }
        }
        let size = i32::try_from(message.len()).map_err(|_| ())?;
        self.emit(message, size)
    }

    fn sorry(&mut self) -> Result<()> {
        let mut names = Vec::new();
        for row in 0..self.count(Field::Declarations, 0)? {
            for col in 0..self.count(Field::Count, row)? {
                if self
                    .text(Field::Axiom, row, col)?
                    .is_some_and(|s| equals(&s, "sorryAx"))
                {
                    names.push(self.text(Field::Name, row, 0)?);
                    break;
                }
            }
        }
        let path = self.text(Field::Path, 0, 0)?.ok_or(())?;
        let frontier = "/X_Frontier/";
        if policy::report_sorry(
            path.windows(frontier.len()).any(|s| equals(s, frontier)),
            path.starts_with(&b"Reg/".map(u16::from)),
            !names.is_empty(),
        ) {
            // SL-002 keeps equal names belonging to different declarations.
            names.sort();
            self.finding("sorryAx occurs in declaration closure: ", names)?;
        }
        Ok(())
    }

    fn direct(&self) -> Result<BTreeSet<Name>> {
        let mut names = BTreeSet::new();
        for row in 0..self.count(Field::Declarations, 0)? {
            if self
                .text(Field::Kind, row, 0)?
                .is_some_and(|s| equals(&s, "axiom"))
            {
                names.insert(self.text(Field::Name, row, 0)?);
            }
        }
        Ok(names)
    }

    fn axioms(&mut self, owner: bool, registered: &BTreeSet<Name>) -> Result<()> {
        let error = self.text(Field::Error, 0, 0)?.unwrap_or_default();
        let mut direct = BTreeSet::new();
        let mut extra = BTreeSet::new();
        if error.is_empty() {
            direct = self.direct()?;
            for row in 0..self.count(Field::Declarations, 0)? {
                for col in 0..self.count(Field::Count, row)? {
                    let name = self.text(Field::Axiom, row, col)?;
                    let units = name.as_deref().unwrap_or_default();
                    let standard = ["propext", "Classical.choice", "Quot.sound"]
                        .iter()
                        .any(|s| equals(units, s));
                    if policy::unexpected(
                        equals(units, "sorryAx"),
                        direct.contains(&name),
                        registered.contains(&name),
                        standard,
                    ) {
                        extra.insert(name);
                    }
                }
            }
        }
        for code in policy::axiom_findings(
            !error.is_empty(),
            owner,
            !direct.is_empty(),
            !extra.is_empty(),
        ) {
            match code {
                1 => self.finding(
                    "Lean environment inspection failed: ",
                    [Some(error.clone())],
                )?,
                2 => self.finding(
                    "axiom declarations are confined to AxiomDebt.lean: ",
                    std::mem::take(&mut direct),
                )?,
                3 => self.finding(
                    "unregistered transitive axiom closure: ",
                    std::mem::take(&mut extra),
                )?,
                _ => return Err(()),
            }
        }
        Ok(())
    }
}

fn evaluate(rule: i32, count: i32, owner: i32, read: Read, emit: Emit) -> Result<()> {
    visit(rule, count, owner, &mut Callbacks(read, emit))
}

fn visit(rule: i32, count: i32, owner: i32, report: &mut impl Report) -> Result<()> {
    let registered = if rule == 20 && owner >= 0 {
        report.file(owner)?.direct()?
    } else {
        BTreeSet::new()
    };
    for index in 0..count {
        if rule == 2 {
            report.file(index)?.sorry()?;
        } else {
            report.file(index)?.axioms(index == owner, &registered)?;
        }
    }
    Ok(())
}

/// # Safety
/// The callbacks are synchronous. Read returns a pinned UTF-16 span in one
/// allocation until the next read. Emit consumes the message before returning.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_proof_findings_v1(
    rule: i32,
    count: i32,
    owner: i32,
    scoped: i32,
    registered: i32,
    read: Option<Read>,
    emit: Option<Emit>,
) -> i32 {
    let (Some(read), Some(emit)) = (read, emit) else {
        return -1;
    };
    if !matches!(rule, 2 | 20)
        || count < 0
        || owner < -1
        || owner >= count
        || !matches!(scoped, 0 | 1)
        || !matches!(registered, 0 | 1)
    {
        return -1;
    }
    if rule == 20 && policy::missing_owner(scoped == 1, count > 0, registered == 1, owner >= 0) {
        return 1;
    }
    match evaluate(rule, count, owner, read, emit) {
        Ok(()) => 0,
        Err(()) => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn failing(_: Field, _: i32, _: i32, _: i32, _: *mut *const u16) -> i32 {
        -1
    }

    extern "C" fn reject(_: i32, _: *const u16, _: i32) -> i32 {
        -1
    }

    #[test]
    fn owner_precedes_reads_and_zero_files_require_nothing() {
        let run = |id, count, owner, scoped, registered| unsafe {
            trureturing_proof_findings_v1(
                id,
                count,
                owner,
                scoped,
                registered,
                Some(failing),
                Some(reject),
            )
        };
        assert_eq!(run(20, 0, -1, 1, 1), 0);
        assert_eq!(run(20, 1, -1, 1, 1), 1);
        for args in [(2, -1, 1, 1), (20, -1, 0, 1), (20, -1, 1, 0), (20, 0, 1, 1)] {
            assert_eq!(run(args.0, 1, args.1, args.2, args.3), -1);
        }
        assert_eq!(run(20, 1, 1, 0, 0), -1);
        assert_eq!(run(2, -1, -1, 0, 0), -1);
        assert_eq!(run(3, 0, -1, 0, 0), -1);
    }

    #[test]
    fn inspection_error_short_circuits_declarations_and_propagates_emit_failures() {
        extern "C" fn inspection(
            field: Field,
            _: i32,
            _: i32,
            _: i32,
            out: *mut *const u16,
        ) -> i32 {
            static ERROR: [u16; 3] = [88, 0, 89];
            if field != Field::Error {
                return -1;
            }
            // SAFETY: File::text passes a local, writable pointer slot.
            unsafe { *out = ERROR.as_ptr() };
            3
        }
        extern "C" fn accept(file: i32, text: *const u16, len: i32) -> i32 {
            // SAFETY: File::finding supplies its live message for this call.
            let units = unsafe { std::slice::from_raw_parts(text, len as usize) };
            if file == 0 && equals(units, "Lean environment inspection failed: X\0Y") {
                0
            } else {
                -1
            }
        }
        assert!(evaluate(20, 1, -1, inspection, accept).is_ok());
        assert!(evaluate(20, 1, -1, inspection, reject).is_err());
    }
}
