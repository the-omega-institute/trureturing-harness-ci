use crate::finding_order::valid_span;
use crate::policy::generality::{forbidden, formal, general, import_path, push_imports};
use crate::source_entry::scoped::Finding;
use indexmap::{IndexMap, IndexSet};
use std::collections::HashMap;

type Text = Vec<u16>;
type Imports = HashMap<Text, Vec<Text>>;
type Result<T, E = ()> = std::result::Result<T, E>;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Path,
    Header,
    Report,
    Import,
}

type Read = extern "C" fn(Field, *mut *const u16) -> i32;
type Emit = extern "C" fn(i32, *const u16, i32) -> i32;

fn is_formal(path: &[u16]) -> bool {
    formal(path, &b"D5/".map(u16::from), &b".lean".map(u16::from))
}

struct Reader(Read);

impl Reader {
    fn text(&self, field: Field) -> Result<Option<Text>> {
        let mut ptr = std::ptr::null();
        match (self.0)(field, &mut ptr) {
            -1 => Ok(None),
            0 => Ok(Some(Vec::new())),
            n if n > 0 && valid_span(ptr, n as usize) => {
                // SAFETY: the managed reader pins each field until the next call.
                let units = unsafe { std::slice::from_raw_parts(ptr, n as usize) };
                Ok(Some(units.to_vec()))
            }
            _ => Err(()),
        }
    }

    fn header(&self) -> Result<u16> {
        let mut ptr = std::ptr::null();
        u16::try_from((self.0)(Field::Header, &mut ptr)).map_err(|_| ())
    }

    fn applies(&self) -> Result<bool> {
        let path = self.text(Field::Path)?.ok_or(())?;
        Ok(is_formal(&path) && general(self.header()?))
    }

    fn findings(&self, emit: Emit) -> Result<()> {
        // FormalFiles selects the snapshot or scoped report order. Preserve
        // each original index even when the header parser rejects a file.
        let mut headers = IndexMap::new();
        let mut index = 0i32;
        while let Some(path) = self.text(Field::Path)? {
            let kind = self.header()?;
            if kind != 0 {
                headers.insert(path, (index, kind));
            }
            index = index.checked_add(1).ok_or(())?;
        }

        // Import rows are eager, including rows with no usable header and
        // rows unreachable from a G file. Fail before publishing any finding.
        let mut imports = Imports::new();
        while let Some(path) = self.text(Field::Report)? {
            let mut children = Vec::new();
            while let Some(name) = self.text(Field::Import)? {
                if let Some(child) = import_path(&name) {
                    children.push(child);
                }
            }
            imports.insert(path, children);
        }
        visit(&headers, &imports, |index, _, message| {
            let length = i32::try_from(message.len()).map_err(|_| ())?;
            (emit(index, message.as_ptr(), length) == 0)
                .then_some(())
                .ok_or(())
        })
    }
}

// Both callers publish only after the complete header and report passes.
fn visit<T: Copy, E>(
    headers: &IndexMap<Text, (T, u16)>,
    imports: &Imports,
    mut emit: impl FnMut(T, &[u16], Text) -> Result<(), E>,
) -> Result<(), E> {
    for (source, &(index, kind)) in headers {
        if !general(kind) {
            continue;
        }
        for target in closure(source, imports) {
            let Some(&(_, kind)) = headers.get(target) else {
                continue;
            };
            if forbidden(kind) {
                let mut message: Text = "G artifact imports ".encode_utf16().collect();
                message.push(kind);
                message.extend(" fact ".encode_utf16());
                message.extend_from_slice(target);
                emit(index, source, message)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn scoped<M>(
    files: &IndexMap<String, M>,
    mut header: impl FnMut(&str) -> Result<u16, String>,
    imports_of: impl Fn(&M) -> &[String],
) -> Result<Vec<Finding>, String> {
    let mut headers = IndexMap::new();
    for name in files.keys() {
        let path: Text = name.encode_utf16().collect();
        if is_formal(&path) {
            let kind = header(name)?;
            if kind != 0 {
                headers.insert(path, ((), kind));
            }
        }
    }
    let mut imports = Imports::new();
    for (path, file) in files {
        let children = imports_of(file)
            .iter()
            .filter_map(|s| import_path(&s.encode_utf16().collect::<Text>()))
            .collect();
        imports.insert(path.encode_utf16().collect(), children);
    }
    let mut rows = Vec::new();
    visit(&headers, &imports, |(), source, message| {
        rows.push(Finding {
            path: Some(source.to_vec()),
            message: Some(message),
            effect: None,
        });
        Ok(())
    })
    .map(|()| rows)
}

// The original HashSet enumerates first insertions. A target with no
// parsed header can still have children, and a cycle may revisit the root.
fn closure<'a>(source: &[u16], imports: &'a Imports) -> IndexSet<&'a [u16]> {
    let mut seen = IndexSet::new();
    let mut stack = Vec::new();
    if let Some(children) = imports.get(source) {
        push_imports(&mut stack, children);
    }
    while let Some(target) = stack.pop() {
        if !seen.insert(target) {
            continue;
        }
        if let Some(children) = imports.get(target) {
            push_imports(&mut stack, children);
        }
    }
    seen
}

/// # Safety
/// Callbacks are synchronous and must not unwind. The reader lends UTF-16
/// through the current read interval. Emit must copy the message before return.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_generality_v1(read: Option<Read>, emit: Option<Emit>) -> i32 {
    std::panic::catch_unwind(|| {
        let reader = Reader(read.ok_or(())?);
        if let Some(emit) = emit {
            reader.findings(emit).map(|()| 0)
        } else {
            reader.applies().map(i32::from)
        }
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Field::*;
    use std::cell::Cell;

    fn units(text: &str) -> Text {
        text.encode_utf16().collect()
    }

    #[test]
    fn only_exact_d5_imports_are_projected_without_normalization() {
        for name in ["", "D5", "d5.M", "Reg.D5.M", "D5/M", "D50.M"] {
            assert_eq!(import_path(&units(name)), None);
        }
        assert_eq!(import_path(&units("D5.")), Some(units("D5/.lean")));
        let mut name = units("D5..A.𝒳/");
        name.push(0xd800);
        let mut path = units("D5//A/𝒳/");
        path.push(0xd800);
        path.extend(units(".lean"));
        assert_eq!(import_path(&name), Some(path));
    }

    #[test]
    fn closure_is_lifo_per_source_with_first_insertion_order() {
        let graph = Imports::from([
            (units("A"), vec![units("B"), units("C"), units("C")]),
            (units("C"), vec![units("A"), units("B"), units("D")]),
            (units("B"), vec![units("D")]),
        ]);
        let order = |source| {
            closure(&units(source), &graph)
                .into_iter()
                .map(|target| String::from_utf16(target).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(order("A"), ["C", "D", "B", "A"]);
        assert_eq!(order("B"), ["D"]);
        assert!(order("D").is_empty());
    }

    #[test]
    fn scoped_headers_precede_all_rows_and_invalid_headers_still_bridge_imports() {
        let files = IndexMap::from([
            ("Reg/X.lean".into(), vec![]),
            ("D5/A.lean".into(), vec!["D5.Middle".into()]),
            ("D5/Middle.lean".into(), vec!["D5.I".into(), "D5.E".into()]),
            ("D5/I.lean".into(), vec!["D5.A".into()]),
            ("D5/E.lean".into(), vec![]),
            ("D5/X.LEAN".into(), vec![]),
        ]);
        let mut read = Vec::new();
        let header = |p: &str| match p {
            "D5/A.lean" => Ok(71),
            "D5/Middle.lean" => Ok(0),
            "D5/I.lean" => Ok(73),
            "D5/E.lean" => Ok(69),
            _ => panic!("unexpected header {p}"),
        };
        let fault = scoped(
            &files,
            |p| {
                read.push(p.to_owned());
                if p == "D5/E.lean" {
                    Err("header".into())
                } else {
                    header(p)
                }
            },
            |_| panic!("imports before header error"),
        );
        assert_eq!(fault.unwrap_err(), "header");
        assert_eq!(
            read,
            ["D5/A.lean", "D5/Middle.lean", "D5/I.lean", "D5/E.lean"]
        );
        let count = Cell::new(0);
        let rows = scoped(&files, header, |imports| {
            count.set(count.get() + 1);
            imports
        })
        .unwrap();
        assert_eq!(count.get(), files.len());
        assert_eq!(rows.len(), 2);
        for (row, expected) in rows.iter().zip(["E fact D5/E.lean", "I fact D5/I.lean"]) {
            assert_eq!(row.path, Some(units("D5/A.lean")));
            assert_eq!(
                row.message,
                Some(units(&format!("G artifact imports {expected}")))
            );
            assert_eq!(row.effect, None);
        }
    }

    #[test]
    fn read_failures_precede_emission_and_failed_emit_stops_the_pass() {
        thread_local! {
            static CURSOR: Cell<usize> = const { Cell::new(0) };
            static FAIL: Cell<usize> = const { Cell::new(0) };
            static CALLS: Cell<usize> = const { Cell::new(0) };
        }
        static A: [u16; 9] = [68, 53, 47, 65, 46, 108, 101, 97, 110];
        static B: [u16; 9] = [68, 53, 47, 66, 46, 108, 101, 97, 110];
        static C: [u16; 9] = [68, 53, 47, 67, 46, 108, 101, 97, 110];
        extern "C" fn read(field: Field, value: *mut *const u16) -> i32 {
            let i = CURSOR.get();
            CURSOR.set(i + 1);
            if i == FAIL.get() {
                return -2;
            }
            let text: &'static [u16] = match (i, field) {
                (0, Path) | (7, Report) => &A,
                (2, Path) => &B,
                (4, Path) => &C,
                (1, Header) => return 71,
                (3, Header) => return 73,
                (5, Header) => return 69,
                (8, Import) => &[68, 53, 46, 66],
                (9, Import) => &[68, 53, 46, 67],
                (6, Path) | (10, Import) | (11, Report) => return -1,
                _ => return -2,
            };
            // SAFETY: one writable slot is provided for this static input.
            unsafe {
                *value = text.as_ptr();
            }
            text.len() as i32
        }
        extern "C" fn emit(_: i32, _: *const u16, _: i32) -> i32 {
            CALLS.set(CALLS.get() + 1);
            if FAIL.get() == 12 { -1 } else { 0 }
        }
        for fail in 0..=13 {
            FAIL.set(fail);
            CURSOR.set(0);
            CALLS.set(0);
            // SAFETY: the test callbacks are synchronous and use only static inputs.
            let result = unsafe { trureturing_generality_v1(Some(read), Some(emit)) };
            assert_eq!(result, if fail == 13 { 0 } else { -1 });
            assert_eq!(CURSOR.get(), (fail + 1).min(12));
            assert_eq!(CALLS.get(), fail.saturating_sub(11));
        }
    }
}
