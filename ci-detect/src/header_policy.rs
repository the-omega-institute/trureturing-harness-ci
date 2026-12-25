#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub enum Header {
    FirstLine,
    Unclosed,
    Length,
    Utility,
    Keys,
    Valid,
}

// The first closing marker is one-based. Zero denotes an unterminated header.
pub fn diagnose(gid: bool, end: usize, utility: bool, keys: bool) -> (finding: Header)
    ensures
        (finding is FirstLine) == !gid,
        (finding is Unclosed) == (gid && end == 0),
        (finding is Length) == (gid && end != 0 && end != 6 && end != 7),
        (finding is Utility) == (gid && end == 7 && !utility),
        (finding is Keys) == (gid && (end == 6 || (end == 7 && utility)) && !keys),
        (finding is Valid) == (gid && (end == 6 || (end == 7 && utility)) && keys),
{
    if !gid { Header::FirstLine }
    else if end == 0 { Header::Unclosed }
    else if end != 6 && end != 7 { Header::Length }
    else if end == 7 && !utility { Header::Utility }
    else if !keys { Header::Keys }
    else { Header::Valid }
}

pub open spec fn lf_count(text: Seq<u8>, n: nat) -> nat
    decreases n
{
    if n == 0 { 0 }
    else { lf_count(text, (n - 1) as nat) + (if text[n - 1] == 10 { 1nat } else { 0nat }) }
}

// CountArtifactLines counts a final unterminated line, including on empty input.
pub fn artifact_lines(text: &[u8]) -> (count: usize)
    requires text.len() < usize::MAX,
    ensures count == lf_count(text@, text.len() as nat)
        + (if text.len() > 0 && text@[text.len() - 1] == 10 { 0int } else { 1int }),
        count <= text.len() + 1,
{
    let mut i = 0;
    let mut lines = 0usize;
    while i < text.len()
        invariant lines <= i <= text.len(), text.len() < usize::MAX,
            lines == lf_count(text@, i as nat),
        decreases text.len() - i,
    {
        if text[i] == 10 { lines += 1; }
        proof { reveal_with_fuel(lf_count, 2); }
        i += 1;
    }
    if i > 0 && text[i - 1] == 10 { lines } else { lines + 1 }
}

// Only --dirs reserves a slot for a future addition.
pub fn exceeds(used: usize, limit: usize, adding: bool) -> (blocked: bool)
    ensures blocked == (used as int + (if adding { 1int } else { 0int }) > limit as int),
{
    if adding { used >= limit } else { used > limit }
}

pub fn forbidden(general: bool, internal: bool, experimental: bool) -> (blocked: bool)
    ensures blocked == (general && (internal || experimental)),
{
    general && (internal || experimental)
}

// The full Library fixture must exercise a refusal, not a usage or process error.
pub fn selftest_passes(full: bool, status: i32, matches: bool) -> (passed: bool)
    ensures passed == (matches && ((full && status == 1) || (!full && status == 0))),
{
    matches && status == (if full { 1 } else { 0 })
}

pub fn batch_exit(previous: u8, accepted: bool) -> (code: u8)
    ensures
        (code == 0) == (previous == 0 && accepted),
        (code == 1) == (previous != 0 || !accepted),
{
    if previous == 0 && accepted { 0 } else { 1 }
}

}
