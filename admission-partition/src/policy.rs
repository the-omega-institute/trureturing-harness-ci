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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case { Snapshots, Platforms, Manual, Invalid, Revision }

pub fn prefix(text: &[u8], start: &[u8]) -> (ok: bool)
    ensures ok == at(text@, start@, 0),
{
    start.len() <= text.len() && matches_at(text, start, 0)
}

fn suffix(text: &[u8], end: &[u8]) -> (ok: bool)
    ensures ok == at(text@, end@, text.len() - end.len()),
{
    end.len() <= text.len() && matches_at(text, end, text.len() - end.len())
}

pub fn revision(actual: &[u8], initial: &[u8], other: &[u8], changed: bool) -> (ok: bool)
    ensures ok == if changed {
        actual.len() == other.len() && at(actual@, other@, 0)
    } else {
        actual.len() == initial.len() && at(actual@, initial@, 0)
    },
{
    if changed { exact(actual, other) } else { exact(actual, initial) }
}

pub fn status(code: i32, invalid: bool) -> (ok: bool)
    ensures ok == if invalid { code == 2 } else { code == 0 },
{
    code == if invalid { 2 } else { 0 }
}

pub fn reject_invalid(code: i32, stdout: &[u8]) -> (ok: bool)
    ensures ok == (code == 2 && stdout.len() == 0),
{
    status(code, true) && stdout.is_empty()
}

// Only the four lowercase ASCII bytes spelling true enable a CLI write.
pub fn save(value: &[u8]) -> (ok: bool)
    ensures ok == (value.len() == 4 && value@[0] == 116 && value@[1] == 114
        && value@[2] == 117 && value@[3] == 101),
{
    value.len() == 4 && value[0] == 116 && value[1] == 114 && value[2] == 117 && value[3] == 101
}

// In these six assertions the reference is marked protected. The seventh
// (upgraded) row must contain save_allowed but the source does not assert it.
pub fn snapshot_write(push: bool, succeeded: bool, observed: bool) -> (ok: bool)
    ensures
        (push && succeeded) ==> ok == observed,
        (!push || !succeeded) ==> ok == !observed,
{
    observed == (push && succeeded)
}

// Applied separately, in order, to save_allowed and project_save_allowed.
// A single defect can affect more than one environment variable.
pub fn manual(overrides: usize, observed: bool) -> (ok: bool)
    ensures ok == (if overrides == 0 { observed } else { !observed }),
{
    observed == (overrides == 0)
}

pub fn layer_prefix(first: &[u8], second: &[u8], rev: &[u8]) -> (ok: bool)
    ensures ok == (first.len() == second.len() && at(first@, second@, 0)
        && exists|i: int| at(first@, rev@, i)),
{
    exact(first, second) && contains(first, rev)
}

pub fn separate(a: &[u8], b: &[u8]) -> (ok: bool)
    ensures ok == (a.len() != b.len() || !at(a@, b@, 0)),
{
    !exact(a,b)
}

pub fn run_keys(first: &[u8], second: &[u8], run1: &[u8], run2: &[u8]) -> (ok: bool)
    ensures ok == (at(first@,run1@,first.len()-run1.len())
        && at(second@,run2@,second.len()-run2.len())
        && (first.len() != second.len() || !at(first@,second@,0))),
{
    suffix(first,run1) && suffix(second,run2) && separate(first,second)
}

// The caller constructs the expected bytes from the pinned revision,
// generation and platform. Missing fields are reported by the observer.
pub fn platform_field(string: bool, value: &[u8], expected: &[u8]) -> (ok: bool)
    ensures ok == (string && value.len() == expected.len() && at(value@,expected@,0)),
{
    string && exact(value, expected)
}
}
