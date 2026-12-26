#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub open spec fn at(output: Seq<u8>, marker: Seq<u8>, i: int) -> bool {
    0 <= i && i + marker.len() <= output.len()
        && forall|j: int| 0 <= j < marker.len() ==> #[trigger] output[i + j] == marker[j]
}

fn matches_at(output: &[u8], marker: &[u8], i: usize) -> (found: bool)
    requires i + marker.len() <= output.len(),
    ensures found == at(output@, marker@, i as int),
{
    let mut j = 0;
    while j < marker.len()
        invariant
            i + marker.len() <= output.len(), j <= marker.len(),
            forall|k: int| 0 <= k < j ==> #[trigger] output@[i + k] == marker@[k],
        decreases marker.len() - j,
    {
        if output[i + j] != marker[j] {
            assert(!at(output@, marker@, i as int));
            return false;
        }
        j += 1;
    }
    true
}

// Encode U+DC00 + byte as a WTF-8 triple. The last two octets recover
// the original byte, including each distinct invalid Unix filename byte.
pub fn escaped_byte(byte: u8) -> (out: (u8, u8, u8))
    ensures
        out.0 == 0xed,
        out.1 as int == 0xb0 + byte as int / 64,
        out.2 as int == 0x80 + byte as int % 64,
        (out.1 as int - 0xb0) * 64 + (out.2 as int - 0x80) == byte as int,
{
    (0xed, 0xb0 + byte / 64, 0x80 + byte % 64)
}

pub fn exact(actual: &[u8], expected: &[u8]) -> (ok: bool)
    ensures ok == (actual.len() == expected.len() && at(actual@, expected@, 0)),
{
    actual.len() == expected.len() && matches_at(actual, expected, 0)
}

fn contains(text: &[u8], part: &[u8]) -> (ok: bool)
    ensures ok == exists|i: int| at(text@, part@, i),
{
    let mut i = 0;
    while part.len() <= text.len() - i
        invariant
            i <= text.len(),
            forall|k: int| k < i ==> !at(text@, part@, k),
        decreases text.len() - i,
    {
        if matches_at(text, part, i) {
            assert(at(text@, part@, i as int));
            return true;
        }
        assert(part.len() > 0);
        i += 1;
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Aggregate,
    Timing,
    Caption,
    LowerBound,
    Malformed,
    Atomic,
    Canonical,
    Io,
    Present,
}

// Integer equality follows the original comparisons. Extraction and
// normalization of JSON booleans and integral floats are runtime facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading { Integer(i64), Null, Other }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Inspect, Materials, Constant }

// Compare each field as soon as it is read. A failed earlier assertion
// takes precedence over a missing key in a later phase.
pub fn timing(phase: Phase, value: Reading) -> (ok: bool)
    ensures ok == (
        (phase == Phase::Inspect && value == Reading::Integer(40000000)) ||
        (phase == Phase::Materials && value == Reading::Integer(23)) ||
        (phase == Phase::Constant && value == Reading::Null)),
{
    match phase {
        Phase::Inspect => matches!(value, Reading::Integer(40000000)),
        Phase::Materials => matches!(value, Reading::Integer(23)),
        Phase::Constant => matches!(value, Reading::Null),
    }
}


pub fn report(case: Case, project: bool, actual: Reading) -> (ok: bool)
    ensures ok == (
        (case == Case::Aggregate && actual == Reading::Integer(6)) ||
        (case == Case::Caption && actual == Reading::Integer(if project { 1 } else { 0 })) ||
        (case == Case::LowerBound && actual == Reading::Integer(1)) ||
        (case == Case::Atomic && actual == Reading::Integer(2)) ||
        (case == Case::Present && actual == Reading::Integer(0))),
{
    let expected = match case {
        Case::Aggregate => 6,
        Case::Caption => if project { 1 } else { 0 },
        Case::LowerBound => 1,
        Case::Atomic => 2,
        Case::Present => 0,
        _ => return false,
    };
    match actual { Reading::Integer(n) => n == expected, _ => false }
}

pub fn no_programs(programs: Reading) -> (ok: bool)
    ensures ok == (programs == Reading::Integer(0)),
{
    matches!(programs, Reading::Integer(0))
}

pub fn prior(regular: bool, actual: &[u8], previous: &[u8]) -> (ok: bool)
    ensures ok == (regular && actual.len() == previous.len() && at(actual@, previous@, 0)),
{
    regular && exact(actual, previous)
}

pub fn one_replace(calls: usize) -> (ok: bool)
    ensures ok == (calls == 1),
{
    calls == 1
}

pub fn clean(entries: usize) -> (ok: bool)
    ensures ok == (entries == 0),
{
    entries == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check { Status, Diagnostic, SuccessMarker, Continue }

// An invalid row has the more specific diagnostic. File checks are reached
// only when the status and both marker assertions hold.
pub fn command(case: Case, status: i32, stdout: &[u8], stderr: &[u8],
               invalid: &[u8], unknown: &[u8], success: &[u8]) -> (result: Check)
    ensures ({
        let fault = case == Case::Malformed || case == Case::Io;
        let accepted = status == (if fault { 2i32 } else { 0i32 });
        let bad_row = exists|i: int| at(stderr@, invalid@, i);
        let bad_io = exists|i: int| at(stderr@, unknown@, i);
        let diagnostic = if case == Case::Malformed { bad_row } else { bad_io };
        let claimed = exists|i: int| at(stdout@, success@, i);
        &&& (result == Check::Status) == !accepted
        &&& (result == Check::Diagnostic) == (accepted && fault && !diagnostic)
        &&& (result == Check::SuccessMarker) == (accepted && fault && diagnostic && claimed)
        &&& (result == Check::Continue) == (accepted && (!fault || (diagnostic && !claimed)))
    }),
{
    let fault = matches!(case, Case::Malformed | Case::Io);
    if status != (if fault { 2i32 } else { 0i32 }) {
        return Check::Status;
    }
    if fault {
        let diagnostic = if matches!(case, Case::Malformed) { contains(stderr, invalid) } else { contains(stderr, unknown) };
        if !diagnostic { return Check::Diagnostic; }
        if contains(stdout, success) { return Check::SuccessMarker; }
    }
    Check::Continue
}
// Retain the first error other than a missing path component. If no
// such error occurs the caller reports the final attempted path's errno.
pub fn save_exec_error(saved: Option<i32>, errno: i32, missing: i32, not_dir: i32)
    -> (result: Option<i32>)
    ensures
        saved.is_some() ==> result == saved,
        saved.is_none() ==> (result.is_none() == (errno == missing || errno == not_dir)),
        saved.is_none() && result.is_some() ==> result == Some(errno),
{
    if saved.is_some() || errno == missing || errno == not_dir {
        saved
    } else {
        Some(errno)
    }
}
// Only the fixture user's directories on the original device qualify for
// recovery. File type, ownership and mode come from no-follow observations.
#[derive(PartialEq, Eq, Debug)]
pub enum DirectoryAccess {
    Skip,
    Traverse,
    Restore,
}

pub fn directory_access(directory: bool, same_device: bool, uid: u32, owner: u32, rwx: bool)
    -> (action: DirectoryAccess)
    ensures
        (action == DirectoryAccess::Skip) == (!directory || !same_device || uid != owner),
        (action == DirectoryAccess::Traverse) == (directory && same_device && uid == owner && rwx),
        (action == DirectoryAccess::Restore) == (directory && same_device && uid == owner && !rwx),
{
    if !directory || !same_device || uid != owner {
        DirectoryAccess::Skip
    } else if rwx {
        DirectoryAccess::Traverse
    } else {
        DirectoryAccess::Restore
    }
}

pub fn exit_code(failures: usize, errors: usize) -> (code: u8)
    ensures
        (code == 0) == (failures == 0 && errors == 0),
        (code == 1) == (failures > 0 || errors > 0),
{
    if failures > 0 || errors > 0 { 1 } else { 0 }
}

// A diagnostic stream failure overrides every ordinary runner outcome.
pub fn reported_exit(outcome: Option<u8>) -> (code: u8)
    ensures
        outcome.is_none() ==> code == 120,
        outcome.is_some() ==> code == outcome.unwrap(),
{
    outcome.unwrap_or(120)
}

pub const DASH: u8 = 45;
pub const HELP: u8 = 104;
pub const SPACE: u8 = 32;

// A recognized option or attached -h argument wins over the embedded-space
// and negative-number exceptions. Name lookup and Unicode digits are inputs.
pub fn option_value(arg: &[u8], known_name: bool, decimal: bool) -> (accepted: bool)
    ensures
        accepted == (arg.len() <= 1 || arg@[0] != DASH ||
            (!known_name && arg@[1] != HELP &&
                (decimal || exists|i: int| 0 <= i < arg.len() && arg@[i] == SPACE))),
{
    if arg.len() <= 1 || arg[0] != DASH {
        return true;
    }
    if known_name || arg[1] == HELP {
        return false;
    }
    if decimal {
        return true;
    }
    let mut i = 0;
    while i < arg.len()
        invariant
            i <= arg.len(), 1 < arg.len(), arg@[0] == DASH, arg@[1] != HELP,
            !known_name, !decimal,
            forall|k: int| 0 <= k < i ==> #[trigger] arg@[k] != SPACE,
        decreases arg.len() - i,
    {
        if arg[i] == SPACE {
            assert(arg@[i as int] == SPACE);
            return true;
        }
        i += 1;
    }
    false
}
}
