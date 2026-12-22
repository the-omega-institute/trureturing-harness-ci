use crate::finding_order::valid_span;
use crate::policy::generality::formal;
use crate::policy::registration::{OwnerStep, block_debt, forbidden, scoped_step};
use indexmap::IndexMap;
use std::collections::BTreeMap;

type Text = Vec<u16>;
type Edge = (Text, Text);
type Result<T> = std::result::Result<T, ()>;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    BasePath,
    BaseImport,
    ReportPath,
    ReportImport,
    Scoped,
    Current,
    Covered,
    Equal,
}

type Read = extern "C" fn(Field, i32, *mut *const u16) -> i32;
type Emit = extern "C" fn(i32, *const u16, i32, i32) -> i32;

fn registration(name: &[u16]) -> bool {
    forbidden(
        name,
        &[
            &b"LeanInformationAudit".map(u16::from),
            &b"LeanInformationAuditAnalysis".map(u16::from),
            &b"LeanInformationAuditInterface".map(u16::from),
            &b"Reg".map(u16::from),
        ],
    )
}

struct Reader(Read);

impl Reader {
    fn text(&self, field: Field, index: i32) -> Result<Option<Text>> {
        let mut ptr = std::ptr::null();
        match (self.0)(field, index, &mut ptr) {
            -1 => Ok(None),
            0 => Ok(Some(Vec::new())),
            n if n > 0 && valid_span(ptr, n as usize) => {
                // SAFETY: the managed reader pins this field until the next call.
                let units = unsafe { std::slice::from_raw_parts(ptr, n as usize) };
                Ok(Some(units.to_vec()))
            }
            _ => Err(()),
        }
    }

    fn fact(&self, field: Field, owner: i32) -> Result<bool> {
        let mut ptr = std::ptr::null();
        match (self.0)(field, owner, &mut ptr) {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(()),
        }
    }

    // Path handles count every row, including skipped report rows. Only
    // FormalFiles entries reach us from the protected source parser.
    fn edges(&self, base: bool, next: &mut i32, mut add: impl FnMut(Edge, i32)) -> Result<()> {
        let (path_field, import_field) = if base {
            (Field::BasePath, Field::BaseImport)
        } else {
            (Field::ReportPath, Field::ReportImport)
        };
        while let Some(path) = self.text(path_field, *next)? {
            let source = *next;
            *next = source.checked_add(1).ok_or(())?;
            if !base && !formal(&path, &b"D5/".map(u16::from), &b".lean".map(u16::from)) {
                continue;
            }
            let mut i = 0i32;
            while let Some(module) = self.text(import_field, i)? {
                if registration(&module) {
                    add((path.clone(), module), source);
                }
                i = i.checked_add(1).ok_or(())?;
            }
        }
        Ok(())
    }

    fn inherit(&self, owner: i32) -> Result<bool> {
        let mut step = OwnerStep::Current;
        loop {
            let field = match step {
                OwnerStep::Current => Field::Current,
                OwnerStep::Covered => Field::Covered,
                OwnerStep::Equal => Field::Equal,
                OwnerStep::Inherit => return Ok(true),
                OwnerStep::Skip => return Ok(false),
            };
            step = scoped_step(step, self.fact(field, owner)?);
        }
    }

    fn findings(&self, emit: Emit) -> Result<()> {
        let mut next = 0;
        let mut baseline = IndexMap::new();
        self.edges(true, &mut next, |edge, source| {
            baseline.entry(edge).or_insert(source);
        })?;
        let mut candidate = BTreeMap::new();
        self.edges(false, &mut next, |edge, source| {
            candidate.entry(edge).or_insert(source);
        })?;
        if self.fact(Field::Scoped, 0)? {
            for (edge, &owner) in &baseline {
                if self.inherit(owner)? {
                    candidate.entry(edge.clone()).or_insert(owner);
                }
            }
        }

        // Empty and nonempty baselines both ban every new (owner, module)
        // pair, in ordinal UTF-16 order, before any owner-level diagnostics.
        for (edge, &source) in &candidate {
            if !baseline.contains_key(edge) {
                let mut message: Text = "D5 may not add forbidden import ".encode_utf16().collect();
                message.extend_from_slice(&edge.1);
                send(emit, source, &message, false)?;
            }
        }

        let mut debts = BTreeMap::new();
        for ((path, _), &source) in &baseline {
            debts.entry(path).or_insert((source, 0usize)).1 += 1;
        }
        for (path, (source, count)) in debts {
            let remaining = candidate.keys().filter(|(owner, _)| owner == path).count();
            let equal = if self.fact(Field::Current, source)? {
                Some(self.fact(Field::Equal, source)?)
            } else {
                None
            };
            if block_debt(equal, count, remaining) {
                let message: Text = "changed D5 module must strictly reduce its forbidden imports"
                    .encode_utf16()
                    .collect();
                send(emit, source, &message, false)?;
            }
            let message: Text =
                format!("registration import debt: base={count}, candidate={remaining}")
                    .encode_utf16()
                    .collect();
            send(emit, source, &message, true)?;
        }
        Ok(())
    }
}

fn send(emit: Emit, source: i32, message: &[u16], observe: bool) -> Result<()> {
    let len = i32::try_from(message.len()).map_err(|_| ())?;
    if emit(source, message.as_ptr(), len, i32::from(observe)) == 0 {
        Ok(())
    } else {
        Err(())
    }
}

/// # Safety
/// Callbacks are synchronous and must not unwind. The reader lends a pinned
/// UTF-16 span until the next read. Emit copies the message before returning.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_registration_imports_v1(
    read: Option<Read>,
    emit: Option<Emit>,
) -> i32 {
    std::panic::catch_unwind(|| Reader(read.ok_or(())?).findings(emit.ok_or(())?))
        .ok()
        .and_then(Result::ok)
        .map_or(-1, |()| 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Field::*;
    use std::cell::Cell;

    #[test]
    fn only_exact_roots_or_dot_descendants_contribute_edges() {
        for root in [
            "Reg",
            "LeanInformationAudit",
            "LeanInformationAuditAnalysis",
            "LeanInformationAuditInterface",
        ] {
            for suffix in ["", ".", "..", ".𝒳"] {
                assert!(registration(
                    &format!("{root}{suffix}").encode_utf16().collect::<Text>()
                ));
            }
            for suffix in ["X", "/", "．A", "\0.A"] {
                assert!(!registration(
                    &format!("{root}{suffix}").encode_utf16().collect::<Text>()
                ));
            }
        }
        assert!(!registration(&"reg.A".encode_utf16().collect::<Text>()));
    }

    #[test]
    fn scoped_owners_short_circuit_and_deletion_cannot_block() {
        use OwnerStep::*;
        assert_eq!(scoped_step(Current, false), Skip);
        assert_eq!(scoped_step(Covered, true), Skip);
        assert_eq!(scoped_step(Equal, false), Skip);
        assert!(!block_debt(None, 1, 2));
        assert!(!block_debt(Some(true), 1, 2));
        assert!(!block_debt(Some(false), 2, 1));
        assert!(block_debt(Some(false), 2, 2));
    }

    #[test]
    fn scoped_reads_once_per_distinct_edge_then_again_for_debt_and_stops_at_each_failure() {
        thread_local! {
            static CURSOR: Cell<usize> = const { Cell::new(0) };
            static FAIL: Cell<usize> = const { Cell::new(0) };
        }
        fn advance() -> usize {
            let i = CURSOR.get();
            CURSOR.set(i + 1);
            i
        }
        extern "C" fn read(field: Field, index: i32, value: *mut *const u16) -> i32 {
            let i = advance();
            if i == FAIL.get() {
                return -2;
            }
            let text: &'static [u16] = match (i, field, index) {
                (0, BasePath, 0) => &[68, 53, 47, 65, 46, 108, 101, 97, 110],
                (1, BaseImport, 0) | (2, BaseImport, 1) => &[82, 101, 103, 46, 65],
                (3, BaseImport, 2) => &[82, 101, 103, 46, 66],
                (4, BaseImport, 3) | (5, BasePath, 1) => return -1,
                (6, ReportPath, 1) => &[68, 53, 47, 66, 46, 108, 101, 97, 110],
                (7, ReportImport, 0) => &[82, 101, 103, 46, 0xd800],
                (8, ReportImport, 1) | (9, ReportPath, 2) => return -1,
                (10, Scoped, 0) | (11 | 14 | 18, Current, 0) | (13 | 16 | 19, Equal, 0) => {
                    return 1;
                }
                (12 | 15, Covered, 0) => return 0,
                _ => return -2,
            };
            // SAFETY: the reader provides a writable pointer slot for these static spans.
            unsafe {
                *value = text.as_ptr();
            }
            text.len() as i32
        }
        extern "C" fn emit(source: i32, ptr: *const u16, len: i32, observe: i32) -> i32 {
            let i = advance();
            if i == FAIL.get() {
                return -1;
            }
            // SAFETY: send lends a nonempty message for this synchronous callback.
            let units = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            match (i, source, observe) {
                (17, 1, 0) if units.last() == Some(&0xd800) => 0,
                (20, 0, 1)
                    if units
                        .iter()
                        .copied()
                        .eq("registration import debt: base=2, candidate=2".encode_utf16()) =>
                {
                    0
                }
                _ => -1,
            }
        }
        for fail in 0..=21 {
            CURSOR.set(0);
            FAIL.set(fail);
            // SAFETY: the callbacks lend static spans and copy no pointers out.
            let result = unsafe { trureturing_registration_imports_v1(Some(read), Some(emit)) };
            assert_eq!(result, if fail == 21 { 0 } else { -1 });
            assert_eq!(CURSOR.get(), (fail + 1).min(21));
        }
    }
}
