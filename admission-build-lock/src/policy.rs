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

#[derive(Debug, PartialEq, Eq)]
pub enum Assertion {
    Passed,
    ZeroStatus,
    Entered,
}

// The status assertion precedes the substring assertion, even if both fail.
pub fn judge(status: i32, output: &[u8], marker: &[u8]) -> (result: Assertion)
    ensures
        (result == Assertion::ZeroStatus) == (status == 0),
        (result == Assertion::Entered) == (status != 0 &&
            exists|i: int| at(output@, marker@, i)),
        (result == Assertion::Passed) == (status != 0 &&
            forall|i: int| !at(output@, marker@, i)),
{
    if status == 0 {
        return Assertion::ZeroStatus;
    }
    let mut i = 0;
    while marker.len() <= output.len() - i
        invariant
            status != 0,
            i <= output.len(),
            forall|k: int| k < i ==> !at(output@, marker@, k),
        decreases output.len() - i,
    {
        if matches_at(output, marker, i) {
            assert(at(output@, marker@, i as int));
            return Assertion::Entered;
        }
        assert(marker.len() > 0);
        i += 1;
    }
    Assertion::Passed
}

// CPython 3.14 waits for a third byte after ED A0..BF. Rust already
// rejects that pair. Neither decoder accepts a surrogate at EOF.
pub fn defer_utf8_error(eof: bool, incomplete: bool, suffix: &[u8]) -> (defer: bool)
    ensures defer == (!eof && (incomplete ||
        (suffix.len() == 2 && suffix@[0] == 237 && 160 <= suffix@[1] <= 191))),
{
    !eof && (incomplete || (suffix.len() == 2 && suffix[0] == 0xed &&
        suffix[1] >= 0xa0 && suffix[1] <= 0xbf))
}

// A prefix without the line terminator never acknowledges a phase.
pub fn exact_line(expected: &[u8], actual: &[u8]) -> (ok: bool)
    ensures ok == (actual.len() == expected.len() && at(actual@, expected@, 0)),
{
    actual.len() == expected.len() && matches_at(actual, expected, 0)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Probe {
    Passed,
    UnexpectedlyFree,
    Error,
}

// The first probe is assertRaises(BlockingIOError). After the last wait
// the same nonblocking flock must succeed. Other errors never count as busy.
pub fn probe(expect_held: bool, errno: Option<i32>, again: i32, already: i32, in_progress: i32)
    -> (result: Probe)
    ensures
        (result == Probe::Passed) == (
            (expect_held && (errno == Some(again) || errno == Some(already) ||
                errno == Some(in_progress))) || (!expect_held && errno.is_none())),
        (result == Probe::UnexpectedlyFree) == (expect_held && errno.is_none()),
        (result == Probe::Error) == (errno.is_some() &&
            (!expect_held || (errno != Some(again) && errno != Some(already) &&
                errno != Some(in_progress)))),
{
    match errno {
        None => if expect_held { Probe::UnexpectedlyFree } else { Probe::Passed },
        Some(n) => if expect_held && (n == again || n == already || n == in_progress) {
            Probe::Passed
        } else {
            Probe::Error
        },
    }
}

#[derive(Clone, Copy)]
pub enum Completion {
    Success,
    FailedBuild,
    Terminated,
}

// A signal request must succeed before testing its observed leader status.
// Only that branch accepts an arbitrary nonzero status.
pub fn accepts_status(expected: Completion, status: i32) -> (accepted: bool)
    ensures accepted == (
        (expected == Completion::Success && status == 0)
        || (expected == Completion::FailedBuild && status == 23)
        || (expected == Completion::Terminated && status != 0)),
{
    match expected {
        Completion::Success => status == 0,
        Completion::FailedBuild => status == 23,
        Completion::Terminated => status != 0,
    }
}

#[derive(Clone, Copy)]
pub enum Targets {
    All,
    RootAndReg,
    Root,
}

// Each phase needs its own lock observation, reply and (except after the
// last one) the next producer acknowledgement.
pub fn phases(targets: Targets) -> (count: usize)
    ensures
        (count == 4) == (targets == Targets::All),
        (count == 2) == (targets == Targets::RootAndReg),
        (count == 1) == (targets == Targets::Root),
{
    match targets {
        Targets::All => 4,
        Targets::RootAndReg => 2,
        Targets::Root => 1,
    }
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

// A cached leader status never excuses a group error. Only ESRCH is benign.
pub fn should_reap(kill_errno: Option<i32>, esrch: i32) -> (reap: bool)
    ensures reap == (kill_errno.is_none() || kill_errno == Some(esrch)),
{
    match kill_errno {
        None => true,
        Some(errno) => errno == esrch,
    }
}

#[derive(PartialEq, Eq)]
pub enum ReaderCheck {
    WrongSource,
    CopiedProducts,
    Passed,
}

// The product assertion is reachable only after the pinned source matches.
pub fn reader_check(source_matches: bool, has_products: bool) -> (result: ReaderCheck)
    ensures
        (result == ReaderCheck::WrongSource) == !source_matches,
        (result == ReaderCheck::CopiedProducts) == (source_matches && has_products),
        (result == ReaderCheck::Passed) == (source_matches && !has_products),
{
    if !source_matches {
        ReaderCheck::WrongSource
    } else if has_products {
        ReaderCheck::CopiedProducts
    } else {
        ReaderCheck::Passed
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
