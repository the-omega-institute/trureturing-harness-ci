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

fn exact(actual: &[u8], expected: &[u8]) -> (ok: bool)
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
    Absent,
    Diagnostic,
    Invalid,
    Fallback,
    Arguments,
    Runnable,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    Status,
    Stdout,
    Stderr,
    ReadArguments,
    Passed,
}

pub open spec fn fallback(case: Case) -> bool {
    case == Case::Absent || case == Case::Diagnostic || case == Case::Fallback
}

// The absent-directory check alone requires the entire diagnostic line.
// The expected strings and normalized process streams come from the fixture.
pub fn decide(case: Case, status: i32, stdout: &[u8], stderr: &[u8],
              producer_line: &[u8], diagnostic: &[u8]) -> (result: Check)
    ensures
        (result == Check::Status) == (status != (if case == Case::Invalid { 2i32 } else { 0i32 })),
        (result == Check::Stdout) == (status == 0 &&
            ((fallback(case) && stdout.len() != 0) ||
            (case == Case::Runnable && !(stdout.len() == producer_line.len()
                && at(stdout@, producer_line@, 0))))),
        (result == Check::Stderr) == (status == 0 && fallback(case) && stdout.len() == 0 &&
            (if case == Case::Absent {
                !(stderr.len() == diagnostic.len() && at(stderr@, diagnostic@, 0))
            } else { !(exists|i: int| at(stderr@, diagnostic@, i)) })),
        (result == Check::ReadArguments) == (status == 0 && case == Case::Arguments),
        (result == Check::Passed) == (
            (case == Case::Invalid && status == 2) ||
            (case == Case::Runnable && status == 0 && stdout.len() == producer_line.len()
                && at(stdout@, producer_line@, 0)) ||
            (fallback(case) && status == 0 && stdout.len() == 0 &&
                (if case == Case::Absent {
                    stderr.len() == diagnostic.len() && at(stderr@, diagnostic@, 0)
                } else { exists|i: int| at(stderr@, diagnostic@, i) }))),
{
    if status != (if matches!(case, Case::Invalid) { 2i32 } else { 0i32 }) {
        return Check::Status;
    }
    match case {
        Case::Invalid => Check::Passed,
        Case::Arguments => Check::ReadArguments,
        Case::Runnable => {
            if exact(stdout, producer_line) { Check::Passed } else { Check::Stdout }
        }
        Case::Absent | Case::Diagnostic | Case::Fallback => {
            if !stdout.is_empty() {
                Check::Stdout
            } else {
                let valid = if matches!(case, Case::Absent) {
                    exact(stderr, diagnostic)
                } else {
                    contains(stderr, diagnostic)
                };
                if valid { Check::Passed } else { Check::Stderr }
            }
        }
    }
}

pub fn single_argument(count: usize, first: &[u8], producer: &[u8]) -> (accepted: bool)
    ensures accepted == (count == 1 && first.len() == producer.len() && at(first@, producer@, 0)),
{
    count == 1 && exact(first, producer)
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
