use crate::policy::anchor::{self, Action, Kind, Scope};
use indexmap::IndexSet;
use std::{ptr, slice};

type Result<T> = std::result::Result<T, ()>;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Header,
    Affected,
    Parse,
    Start,
    Target,
    Import,
    Contains,
    Undecidable,
    Unreachable,
}

type Read = extern "C" fn(Field, i32, i32, *mut *const u16) -> i32;
type Lookup = extern "C" fn(*const u16, i32) -> i32;

struct Reader {
    read: Read,
    lookup: Lookup,
}

impl AnchorReader<()> for Reader {
    fn number(&mut self, field: Field, file: i32, index: i32) -> Result<i32> {
        let mut ignored = ptr::null();
        let n = (self.read)(field, file, index, &mut ignored);
        (n >= 0).then_some(n).ok_or(())
    }

    fn text(&mut self, field: Field, file: i32, index: i32) -> Result<Option<Vec<u16>>> {
        let mut data = ptr::null();
        match (self.read)(field, file, index, &mut data) {
            -1 if field == Field::Import => Ok(None),
            n if n >= 0 && super::valid_span(data, n as usize) => {
                // SAFETY: the caller pins these units until the next callback.
                Ok(Some(
                    unsafe { slice::from_raw_parts(data, n as usize) }.to_vec(),
                ))
            }
            _ => Err(()),
        }
    }

    fn lookup(&mut self, module: &[u16]) -> Result<i32> {
        Ok((self.lookup)(module.as_ptr(), module.len() as i32))
    }

    fn invalid() {}
}

// Both readers observe the same ordered headers and lazy import lookups.
pub(crate) trait AnchorReader<E> {
    fn number(&mut self, field: Field, file: i32, index: i32) -> std::result::Result<i32, E>;
    fn text(
        &mut self,
        field: Field,
        file: i32,
        index: i32,
    ) -> std::result::Result<Option<Vec<u16>>, E>;
    fn lookup(&mut self, module: &[u16]) -> std::result::Result<i32, E>;
    fn invalid() -> E;

    fn flag(&mut self, field: Field, file: i32, index: i32) -> std::result::Result<bool, E> {
        match self.number(field, file, index)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Self::invalid()),
        }
    }

    fn reachable(&mut self, file: i32, index: i32) -> std::result::Result<bool, E> {
        let start = self
            .text(Field::Start, file, index)?
            .ok_or_else(Self::invalid)?;
        let target = self
            .text(Field::Target, file, index)?
            .ok_or_else(Self::invalid)?;
        let mut pending = vec![start];
        let mut visited = IndexSet::new();
        while let Some(module) = anchor::take(&mut pending) {
            let (slot, first) = visited.insert_full(module);
            if !first {
                continue;
            }
            let module = &visited[slot];
            let count = self.lookup(module)?;
            match count {
                -1 => continue,
                n if n < 0 => return Err(Self::invalid()),
                _ => {}
            }
            for row in 0..count {
                let import = self.text(Field::Import, file, row)?;
                if import.as_deref().is_some_and(|s| anchor::hit(s, &target)) {
                    return Ok(true);
                }
                // A null import compares unequal and then reaches the original
                // dictionary lookup, which owns the argument exception.
                if self.flag(Field::Contains, file, row)? {
                    let child = import.ok_or_else(Self::invalid)?;
                    let seen = visited.contains(&child);
                    anchor::follow(&mut pending, child, seen);
                }
            }
        }
        Ok(false)
    }

    fn evaluate(&mut self, paths: &[&[u16]], all: bool) -> std::result::Result<(), E> {
        for file in super::ordered(paths, 0) {
            let count = self.number(Field::Header, file, 0)?;
            let mut scope = anchor::scope(count as usize, all, None);
            if scope == Scope::Probe {
                let affected = self.flag(Field::Affected, file, 0)?;
                scope = anchor::scope(count as usize, all, Some(affected));
            }
            if scope != Scope::Check {
                continue;
            }
            for index in 0..count {
                let kind = match self.number(Field::Parse, file, index)? {
                    0 => Kind::Invalid,
                    1 => Kind::LakeModule,
                    2 => Kind::MathlibModule,
                    3 => Kind::MathlibDeclaration,
                    4 => Kind::Other,
                    _ => return Err(Self::invalid()),
                };
                let mut action = anchor::judge(kind, None);
                if action == Action::Search {
                    action = anchor::judge(kind, Some(self.reachable(file, index)?));
                }
                let field = match action {
                    Action::Skip => continue,
                    Action::Undecidable => Field::Undecidable,
                    Action::Unreachable => Field::Unreachable,
                    Action::Search => return Err(Self::invalid()),
                };
                if self.number(field, file, index)? != 0 {
                    return Err(Self::invalid());
                }
            }
        }
        Ok(())
    }
}

/// # Safety
/// The caller pins both path tables and all their UTF-16 strings throughout.
/// Read lends one string until the next callback. Lookup borrows a module
/// only during that call. Both callbacks are synchronous and must not unwind.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_anchor_references_v1(
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    all: i32,
    read: Option<Read>,
    lookup: Option<Lookup>,
) -> i32 {
    let (Some(read), Some(lookup)) = (read, lookup) else {
        return -1;
    };
    if !matches!(all, 0 | 1) {
        return -1;
    }
    let result = std::panic::catch_unwind(|| {
        // SAFETY: each path stays pinned until the synchronous evaluation returns.
        let paths = unsafe { super::paths(names, lengths, count) }?;
        Reader { read, lookup }.evaluate(&paths, all == 1)
    });
    if matches!(result, Ok(Ok(()))) { 0 } else { -1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Read(Field, i32, i32),
        Open(String),
    }

    #[derive(Default)]
    struct Script {
        calls: Vec<Call>,
        text: Vec<u16>,
        fail: Option<usize>,
    }

    thread_local! { static SCRIPT: RefCell<Script> = RefCell::default(); }

    extern "C" fn read(field: Field, file: i32, index: i32, out: *mut *const u16) -> i32 {
        SCRIPT.with_borrow_mut(|s| {
            s.calls.push(Call::Read(field, file, index));
            if s.fail == Some(s.calls.len()) {
                return -2;
            }
            let value = match field {
                Field::Header => return if file == 2 { 0 } else { 3 },
                Field::Affected => return i32::from(file == 1),
                Field::Parse => return [0, 3, 1].get(index as usize).copied().unwrap_or(-2),
                Field::Start => "D5.A",
                Field::Target => "Mathlib.M",
                Field::Import => {
                    if index == 0 {
                        "D5.A"
                    } else {
                        "Mathlib.M"
                    }
                }
                Field::Contains => return 1,
                Field::Undecidable | Field::Unreachable => return 0,
            };
            s.text = value.encode_utf16().collect();
            // SAFETY: one writable slot, backed by text until the next callback.
            unsafe { *out = s.text.as_ptr() };
            s.text.len() as i32
        })
    }

    extern "C" fn lookup(name: *const u16, count: i32) -> i32 {
        // SAFETY: the reader lends this module to the callback.
        let units = unsafe { slice::from_raw_parts(name, count as usize) };
        SCRIPT.with_borrow_mut(|s| {
            s.calls.push(Call::Open(String::from_utf16_lossy(units)));
            if s.fail == Some(s.calls.len()) { -2 } else { 3 }
        })
    }

    fn run(fail: Option<usize>) -> (i32, Vec<Call>) {
        SCRIPT.set(Script {
            fail,
            ..Script::default()
        });
        let paths = ["D5/\u{e000}.lean", "D5/\u{10000}.lean", "D5/A.lean"]
            .map(|s| s.encode_utf16().collect::<Vec<_>>());
        let names = paths.each_ref().map(|s| s.as_ptr());
        let lengths = paths.each_ref().map(|s| s.len() as i32);
        // SAFETY: the tables and their owned strings outlive the call.
        let result = unsafe {
            trureturing_anchor_references_v1(
                names.as_ptr(),
                lengths.as_ptr(),
                3,
                0,
                Some(read),
                Some(lookup),
            )
        };
        (result, SCRIPT.take().calls)
    }

    #[test]
    fn ordinal_header_impact_and_first_hit_stop_at_each_failed_exchange() {
        use Call::{Open, Read};
        use Field::*;
        let expected = vec![
            Read(Header, 2, 0),
            Read(Header, 1, 0),
            Read(Affected, 1, 0),
            Read(Parse, 1, 0),
            Read(Parse, 1, 1),
            Read(Undecidable, 1, 1),
            Read(Parse, 1, 2),
            Read(Start, 1, 2),
            Read(Target, 1, 2),
            Open("D5.A".into()),
            Read(Import, 1, 0),
            Read(Contains, 1, 0),
            Read(Import, 1, 1),
            Read(Header, 0, 0),
            Read(Affected, 0, 0),
        ];
        for i in 1..=expected.len() {
            let (status, calls) = run(Some(i));
            assert_eq!(status, -1);
            assert_eq!(calls, expected[..i]);
        }
        assert_eq!(run(None), (0, expected));
    }

    #[test]
    fn all_skips_impact_but_only_modules_search() {
        assert_eq!(anchor::scope(0, true, None), Scope::Skip);
        assert_eq!(anchor::scope(1, true, None), Scope::Check);
        assert_eq!(anchor::judge(Kind::Other, None), Action::Undecidable);
        for kind in [Kind::LakeModule, Kind::MathlibModule] {
            assert_eq!(anchor::judge(kind, None), Action::Search);
            assert_eq!(anchor::judge(kind, Some(false)), Action::Unreachable);
            assert_eq!(anchor::judge(kind, Some(true)), Action::Skip);
        }
        assert!(!anchor::hit(&[0xd800], &[0xd801]));
    }
}
