use crate::finding_order::valid_span;
use crate::policy::{duplicate, finding, lean_closure};
use indexmap::{IndexMap, IndexSet};
use std::collections::BTreeMap;

type Text = Vec<u16>;
type Result<T> = std::result::Result<T, ()>;

// Private, synchronous exchange with DuplicateStatementAdvisory. Module and
// declaration indices always refer to the original managed enumeration.
#[repr(i32)]
#[derive(Clone, Copy)]
enum Field {
    Changes,
    Copied,
    ChangePath,
    Present,
    Reports,
    ReportPath,
    Candidates,
    CandidatePath,
    Declarations,
    Included,
    Kind,
    Name,
    NameKey,
    Address,
}

type Read = extern "C" fn(Field, i32, i32, *mut *const u16) -> i32;
type Emit = extern "C" fn(i32, *const u16, i32) -> i32;

mod scoped;
pub(crate) use scoped::evaluate as scoped_findings;

type Sink<'a> = &'a mut dyn FnMut(usize, &[u16]) -> Result<()>;

struct Callback(Read);

impl Input for Callback {
    fn number(&self, field: Field, owner: i32, row: i32) -> Result<i32> {
        let mut unused = std::ptr::null();
        let n = (self.0)(field, owner, row, &mut unused);
        (n >= 0).then_some(n).ok_or(())
    }

    fn text(&self, field: Field, owner: i32, row: i32) -> Result<Option<Text>> {
        let mut ptr = std::ptr::null();
        let n = (self.0)(field, owner, row, &mut ptr);
        match n {
            -1 => Ok(None),
            0 => Ok(Some(Vec::new())),
            n if n > 0 && valid_span(ptr, n as usize) => {
                // SAFETY: the callback pins this field until the next read.
                Ok(Some(
                    unsafe { std::slice::from_raw_parts(ptr, n as usize) }.to_vec(),
                ))
            }
            _ => Err(()),
        }
    }
}

// Both callers use the same ordered, fallible field reads. In particular,
// coverage must not request a name key or a statement address.
trait Input {
    fn number(&self, field: Field, owner: i32, row: i32) -> Result<i32>;
    fn text(&self, field: Field, owner: i32, row: i32) -> Result<Option<Text>>;

    fn path(&self, field: Field, index: i32) -> Result<Text> {
        self.text(field, index, 0)?.ok_or(())
    }

    fn changed(&self, recheck: bool) -> Result<IndexSet<Text>> {
        let mut changed = IndexSet::new();
        if recheck {
            // Rechecking includes every report owner, even Reg.
            for i in 0..self.number(Field::Reports, 0, 0)? {
                changed.insert(self.path(Field::ReportPath, i)?);
            }
        } else {
            for i in 0..self.number(Field::Changes, 0, 0)? {
                let copied = self.number(Field::Copied, i, 0)? != 0;
                let path = if copied {
                    None
                } else {
                    Some(self.path(Field::ChangePath, i)?)
                };
                let managed = path.as_ref().is_some_and(|path| member(path, false));
                let present = managed && self.number(Field::Present, i, 0)? != 0;
                if duplicate::selected(copied, managed, present) {
                    changed.insert(path.ok_or(())?);
                }
            }
        }
        Ok(changed)
    }

    fn authored(&self, owner: i32, row: i32) -> Result<Option<(Kind, Text)>> {
        let included = self.number(Field::Included, owner, row)? != 0;
        let kind = if included {
            self.text(Field::Kind, owner, row)?
                .as_deref()
                .and_then(Kind::parse)
        } else {
            None
        };
        let name = if kind.is_some() {
            self.text(Field::Name, owner, row)?.ok_or(())?
        } else {
            Vec::new()
        };
        let generated = name.split(|&c| c == b'.' as u16).any(generated);
        if duplicate::authored(included, kind.is_some(), generated) {
            Ok(Some((kind.ok_or(())?, name)))
        } else {
            Ok(None)
        }
    }

    fn coverage(
        &self,
        paths: &IndexSet<Text>,
        changed: &IndexSet<Text>,
        emit: Sink<'_>,
    ) -> Result<()> {
        // Any(authored) stops at the first eligible declaration for each
        // changed owner. No address is requested during this pass.
        let mut first: Option<usize> = None;
        for path in changed {
            let Some(i) = paths.get_index_of(path) else {
                continue;
            };
            for row in 0..self.number(Field::Declarations, i as i32, 0)? {
                if self.authored(i as i32, row)?.is_some() {
                    if first.is_none_or(|old| finding::ordinal(path, &paths[old]) < 0) {
                        first = Some(i);
                    }
                    break;
                }
            }
        }
        let mut omitted = 0;
        for i in 0..self.number(Field::Candidates, 0, 0)? {
            let path = self.path(Field::CandidatePath, i)?;
            if member(&path, true) && !paths.contains(&path) {
                omitted += 1;
            }
        }
        if let Some(i) = first.filter(|_| omitted > 0) {
            let message = format!(
                "duplicate comparison covers {} reported modules; {omitted} candidate modules are outside the scoped evidence",
                paths.len()
            );
            emit(i, &message.encode_utf16().collect::<Text>())?;
        }
        Ok(())
    }

    fn evaluate(&self, changed: &IndexSet<Text>, scoped: bool, emit: Sink<'_>) -> Result<()> {
        let mut paths = IndexSet::new();
        for i in 0..self.number(Field::Reports, 0, 0)? {
            paths.insert(self.path(Field::ReportPath, i)?);
        }
        if scoped {
            self.coverage(&paths, changed, emit)?;
        }

        let mut groups = BTreeMap::<(Kind, Text), Group>::new();
        for owner in 0..paths.len() as i32 {
            for row in 0..self.number(Field::Declarations, owner, 0)? {
                if let Some((kind, name)) = self.authored(owner, row)? {
                    let key = self.text(Field::NameKey, owner, row)?;
                    let address = self.text(Field::Address, owner, row)?.ok_or(())?;
                    groups
                        .entry((kind, address))
                        .or_default()
                        .entry((owner as usize, key))
                        .or_insert(name);
                }
            }
        }
        for ((kind, _), group) in groups {
            collision(kind, group, &paths, changed, emit)?;
        }
        Ok(())
    }
}

fn starts(text: &[u16], ascii: &str) -> bool {
    text.iter()
        .copied()
        .take(ascii.len())
        .eq(ascii.encode_utf16())
}

fn member(path: &[u16], include_reg: bool) -> bool {
    lean_closure::report_member(
        path.iter().copied().eq("Trureturing.lean".encode_utf16()),
        starts(path, "D5/"),
        include_reg && starts(path, "Reg/"),
        path.ends_with(&b".lean".map(u16::from)),
    )
}

fn generated(part: &[u16]) -> bool {
    let exact = ["eq_def", "congr_simp", "casesOn", "recOn"]
        .iter()
        .any(|marker| part.iter().copied().eq(marker.encode_utf16()));
    let numeric = ["eq_", "match_"]
        .iter()
        .any(|prefix| starts(part, prefix) && duplicate::numbered(&part[prefix.len()..]));
    duplicate::generated(part, exact, numeric)
}

// Variant order is the ordinal order of the three supported spellings.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Kind {
    Def,
    Opaque,
    Theorem,
}

impl Kind {
    fn parse(value: &[u16]) -> Option<Self> {
        [
            ("def", Self::Def),
            ("opaque", Self::Opaque),
            ("theorem", Self::Theorem),
        ]
        .into_iter()
        .find(|(s, _)| value.iter().copied().eq(s.encode_utf16()))
        .map(|(_, kind)| kind)
    }
}

// IndexMap retains the first (path, NameKey) before the stable display sort.
type Group = IndexMap<(usize, Option<Text>), Text>;

fn collision(
    kind: Kind,
    group: Group,
    paths: &IndexSet<Text>,
    changed: &IndexSet<Text>,
    emit: Sink<'_>,
) -> Result<()> {
    let mut members: Vec<_> = group
        .into_iter()
        .map(|((owner, _), name)| (owner, name))
        .collect();
    members.sort_by(|(a, x), (b, y)| {
        finding::ordinal(&paths[*a], &paths[*b])
            .cmp(&0)
            .then_with(|| finding::ordinal(x, y).cmp(&0))
    });
    let touched: Vec<_> = members
        .iter()
        .map(|(i, _)| changed.contains(&paths[*i]))
        .collect();
    let Some(anchor) = duplicate::anchor(&touched) else {
        return Ok(());
    };
    let (code, description) = match kind {
        Kind::Theorem => ("duplicate-statement", "elaborated statement"),
        Kind::Def => (
            "duplicate-definition",
            "elaborated def type-and-value material",
        ),
        Kind::Opaque => (
            "duplicate-definition",
            "elaborated opaque type-and-value material",
        ),
    };
    let (owner, selected) = &members[anchor];
    let mut message: Text = code.encode_utf16().collect();
    message.extend(": ".encode_utf16());
    message.extend(selected);
    message.extend(" repeats the ".encode_utf16());
    message.extend(description.encode_utf16());
    message.extend(" of ".encode_utf16());
    let mut separator = "";
    for (index, (i, name)) in members.iter().enumerate() {
        if index == anchor {
            continue;
        }
        message.extend(separator.encode_utf16());
        message.extend(&paths[*i]);
        message.push(b':' as u16);
        message.extend(name);
        separator = ", ";
    }
    emit(*owner, &message)
}

fn send(emit: Emit, owner: usize, message: &[u16]) -> Result<()> {
    let n = i32::try_from(message.len()).map_err(|_| ())?;
    (emit(owner as i32, message.as_ptr(), n) == 0)
        .then_some(())
        .ok_or(())
}

/// # Safety
/// Read returns a count, a flag or a UTF-16 length (-1 for null, -2 on
/// failure). Each nonempty buffer must remain readable until the next read
/// or return. Emit copies the message synchronously. Neither retains pointers.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_duplicate_advisory_v1(
    evaluate: i32,
    recheck: i32,
    scoped: i32,
    read: Option<Read>,
    emit: Option<Emit>,
) -> i32 {
    let (Some(read), Some(emit)) = (read, emit) else {
        return -1;
    };
    if !matches!(evaluate | recheck | scoped, 0 | 1) {
        return -1;
    }
    std::panic::catch_unwind(|| -> Result<i32> {
        let input = Callback(read);
        let changed = input.changed(recheck != 0)?;
        if evaluate != 0 {
            input.evaluate(&changed, scoped != 0, &mut |owner, message| {
                send(emit, owner, message)
            })?;
        }
        Ok(i32::from(!changed.is_empty()))
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_components_have_exact_ascii_boundaries() {
        for name in [
            "_",
            "eq_def",
            "eq_0",
            "eq_01_40",
            "match_1_8",
            "congr_simp",
            "casesOn",
            "recOn",
            "instA",
            "instZ_1",
        ] {
            assert!(generated(&name.encode_utf16().collect::<Text>()), "{name}");
        }
        for name in [
            "",
            "eq_",
            "eq__1",
            "eq_1_",
            "eq_1__2",
            "eq_１",
            "match_1_tail",
            "match_1_٢",
            "casesOnPurpose",
            "recOnPurpose",
            "inst",
            "instΔ",
            "insta",
        ] {
            assert!(!generated(&name.encode_utf16().collect::<Text>()), "{name}");
        }
    }

    #[test]
    fn reg_only_counts_for_report_coverage() {
        for (path, managed, reported) in [
            ("D5/A.lean", true, true),
            ("Trureturing.lean", true, true),
            ("Reg/A.lean", false, true),
            ("Reg.lean", false, false),
            ("D5/A.LEAN", false, false),
            ("tools/A.lean", false, false),
        ] {
            let text = path.encode_utf16().collect::<Text>();
            assert_eq!(member(&text, false), managed);
            assert_eq!(member(&text, true), reported);
        }
    }

    #[test]
    fn groups_require_two_distinct_members_and_use_the_first_change() {
        for size in 0..=7 {
            for mask in 0..(1 << size) {
                let flags: Vec<_> = (0..size).map(|i| mask & (1 << i) != 0).collect();
                let expected = flags.iter().position(|v| *v).filter(|_| size >= 2);
                assert_eq!(duplicate::anchor(&flags), expected);
            }
        }
    }

    #[test]
    fn failed_address_stops_the_reader_and_affect_check_never_reads_it() {
        use std::cell::RefCell;
        thread_local! { static TRACE: RefCell<Vec<Field>> = const { RefCell::new(Vec::new()) }; }
        extern "C" fn read(field: Field, _: i32, _: i32, output: *mut *const u16) -> i32 {
            TRACE.with(|trace| trace.borrow_mut().push(field));
            let value: &'static [u16] = match field {
                Field::Reports | Field::Included => return 1,
                Field::ReportPath | Field::Name | Field::NameKey => &[65],
                Field::Declarations => return 2,
                Field::Kind => &[100, 101, 102],
                _ => return -2,
            };
            // SAFETY: the reader provides its own output slot for each call.
            unsafe { *output = value.as_ptr() };
            value.len() as i32
        }
        extern "C" fn emit(_: i32, _: *const u16, _: i32) -> i32 {
            -2
        }
        let run = |mode| {
            // SAFETY: read returns static slices and emit retains no data.
            unsafe { trureturing_duplicate_advisory_v1(mode, 1, 0, Some(read), Some(emit)) }
        };
        assert_eq!(run(0), 1);
        assert!(matches!(
            TRACE.take().as_slice(),
            [Field::Reports, Field::ReportPath]
        ));
        assert_eq!(run(1), -1);
        let events = TRACE.take();
        assert!(matches!(events.last(), Some(Field::Address)));
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Field::Included))
                .count(),
            1
        );
        assert_eq!(run(0), 1);
        assert_eq!(run(2), -1);
    }
}
