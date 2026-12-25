#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// File names, the three platform labels and the managed publish layout are
// supplied by the build. These decisions consume their actual byte slices.
pub enum Selection {
    Reject,
    Include,
    Skip,
}

// ASCII bytes of the literal directory name "runtimes".
pub open spec fn runtime_root() -> Seq<u8> {
    seq![114u8, 117, 110, 116, 105, 109, 101, 115]
}

pub fn select_member(first: &[u8], second: Option<&[u8]>, selected: &[u8]) -> (result: Selection)
    ensures
        (result is Reject) == (first@ == runtime_root() && second.is_none()),
        (result is Include) == (first@ != runtime_root() ||
            (second matches Some(name) && name@ == selected@)),
        (result is Skip) == (first@ == runtime_root() &&
            (second matches Some(name) && name@ != selected@)),
{
    let runtimes = [114u8, 117, 110, 116, 105, 109, 101, 115];
    assert(runtimes@ =~= runtime_root());
    if !super::report_bytes_equal(first, &runtimes) {
        return Selection::Include;
    }
    match second {
        None => Selection::Reject,
        Some(name) => if super::report_bytes_equal(name, selected) {
            Selection::Include
        } else {
            Selection::Skip
        },
    }
}

pub fn contains(paths: &[&[u8]], name: &[u8]) -> (found: bool)
    ensures found == (exists|i: int| 0 <= i < paths.len()
        && (#[trigger] paths@[i])@ == name@),
{
    let mut i = 0;
    while i < paths.len()
        invariant i <= paths.len(),
            forall|j: int| 0 <= j < i ==> (#[trigger] paths@[j])@ != name@,
        decreases paths.len() - i,
    {
        if super::report_bytes_equal(paths[i], name) {
            return true;
        }
        i += 1;
    }
    false
}

pub enum Inventory {
    Legacy,
    Missing(usize),
    Ready,
}

pub fn inventory(legacy_absent: &[bool], present: &[bool]) -> (result: Inventory)
    ensures
        (result is Legacy) == (exists|i: int| 0 <= i < legacy_absent.len()
            && !#[trigger] legacy_absent@[i]),
        (result is Ready) == ((forall|i: int| 0 <= i < legacy_absent.len() ==> #[trigger] legacy_absent@[i])
            && (forall|i: int| 0 <= i < present.len() ==> #[trigger] present@[i])),
        match result {
            Inventory::Missing(j) => j < present.len() && !present@[j as int]
                && (forall|i: int| 0 <= i < j ==> #[trigger] present@[i]),
            _ => true,
        },
{
    if super::first_missing_input(legacy_absent).is_some() {
        Inventory::Legacy
    } else if let Some(i) = super::first_missing_input(present) {
        Inventory::Missing(i)
    } else {
        Inventory::Ready
    }
}

pub fn member_mode(executables: &[&[u8]], name: &[u8]) -> (mode: u32)
    ensures mode == (if exists|i: int| 0 <= i < executables.len()
        && (#[trigger] executables@[i])@ == name@ { 493u32 } else { 420u32 }),
{
    if contains(executables, name) { 0o755 } else { 0o644 }
}

pub fn selected_program(regular: bool, mode: u32, already_seen: bool) -> (accept: bool)
    ensures accept == (regular && mode & 73u32 != 0 && !already_seen),
{
    regular && mode & 0o111 != 0 && !already_seen
}

pub fn digest_matches(actual: &[u8], expected: &[u8]) -> (ok: bool)
    ensures ok == (actual@ == expected@ && expected.len() == 64
        && forall|i: int| 0 <= i < expected.len() ==> (48 <= #[trigger] expected@[i] <= 57
            || 97 <= expected@[i] <= 102)),
{
    super::release_hex(expected, true) && super::report_bytes_equal(actual, expected)
}

// The initial inventory uses byte splitlines. Successor inventories use wc -l.
pub open spec fn rows_in(data: Seq<u8>, n: nat, split: bool) -> nat
    recommends n <= data.len()
    decreases n
{
    if n == 0 { 0 }
    else {
        rows_in(data, (n - 1) as nat, split)
        + if data[n-1] == 10 || (split && (n == data.len() || (data[n-1] == 13 && data[n as int] != 10))) { 1nat } else { 0nat }
    }
}

pub fn row_count(data: &[u8], split: bool) -> (count: usize)
    ensures count == rows_in(data@, data.len() as nat, split),
{
    let mut i = 0;
    let mut count = 0usize;
    while i < data.len()
        invariant count <= i <= data.len(), count == rows_in(data@, i as nat, split),
        decreases data.len() - i,
    {
        if data[i] == 10 || (split && (i+1 == data.len() || (data[i] == 13 && data[i+1] != 10))) {
            count += 1;
        }
        i += 1;
        proof { reveal_with_fuel(rows_in, 2); }
    }
    count
}

pub fn history_matches(count: usize, rows: usize, actual: &[u8], expected: &[u8]) -> (ok: bool)
    ensures ok == (count == rows && actual@ == expected@ && expected.len() == 64
        && forall|i: int| 0 <= i < expected.len() ==> (48 <= #[trigger] expected@[i] <= 57
            || 97 <= expected@[i] <= 102)),
{
    count == rows && digest_matches(actual, expected)
}
}
