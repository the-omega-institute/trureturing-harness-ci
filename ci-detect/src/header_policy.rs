#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Unicode White_Space plus the four information separators accepted by the
// import reader. Logical line splitting happens before token matching.
pub fn separator(c: char) -> (yes: bool)
    ensures
        yes == (9 <= c as int <= 13 || 28 <= c as int <= 32
            || c as int == 0x85 || c as int == 0xa0 || c as int == 0x1680
            || 0x2000 <= c as int <= 0x200a || c as int == 0x2028
            || c as int == 0x2029 || c as int == 0x202f
            || c as int == 0x205f || c as int == 0x3000),
{
    matches!(c as u32,
        9..=13 | 28..=32 | 0x85 | 0xa0 | 0x1680 | 0x2000..=0x200a
            | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000)
}

pub fn first_nul(raw: &[u8]) -> (at: Option<usize>)
    ensures
        at matches Some(i) ==> i < raw.len() && raw@[i as int] == 0
            && (forall|j: int| 0 <= j < i ==> raw@[j] != 0),
        at.is_none() ==> forall|j: int| 0 <= j < raw.len() ==> raw@[j] != 0,
{
    let mut i = 0;
    while i < raw.len()
        invariant i <= raw.len(), forall|j: int| 0 <= j < i ==> raw@[j] != 0,
        decreases raw.len() - i,
    {
        if raw[i] == 0 { return Some(i); }
        i += 1;
    }
    None
}

// Exact ASCII bytes of " -/" anywhere in the line.
pub open spec fn marker_at(line: Seq<u8>, i: int) -> bool {
    0 <= i && i + 2 < line.len()
        && line[i] == 0x20 && line[i + 1] == 0x2d && line[i + 2] == 0x2f
}

pub fn has_marker(line: &[u8]) -> (yes: bool)
    ensures yes == (exists|i: int| marker_at(line@, i)),
{
    let mut i = 0;
    while line.len() - i >= 3
        invariant i <= line.len(), forall|j: int| j < i ==> !marker_at(line@, j),
        decreases line.len() - i,
    {
        if line[i] == 0x20 && line[i + 1] == 0x2d && line[i + 2] == 0x2f {
            assert(marker_at(line@, i as int));
            return true;
        }
        i += 1;
    }
    false
}

// Fixed Linux x86-64 C.UTF-8 reference (GNU grep 3.12). A NUL in the
// read completing a line hides its match. Later reads cannot retract it.
// last is the zero-based byte position of the LF or final unterminated byte.
pub const REFERENCE_READ: usize = 98_304;

pub fn visible(last: usize, nul: Option<usize>, utf8: bool) -> (yes: bool)
    ensures
        nul.is_none() ==> yes == utf8,
        nul matches Some(i) ==> yes == (utf8 && last / REFERENCE_READ < i / REFERENCE_READ),
{
    utf8 && match nul {
        None => true,
        Some(i) => last / REFERENCE_READ < i / REFERENCE_READ,
    }
}

pub fn binary_notice(gid: bool, suppressed: bool) -> (emit: bool)
    ensures emit == (gid && suppressed),
{
    gid && suppressed
}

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
