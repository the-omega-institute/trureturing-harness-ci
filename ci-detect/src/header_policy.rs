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

// The input is the valid UTF-8 prefix after the import separators.
// A decoded non-module character ends the token, including a literal U+FFFD.
pub open spec fn module_byte(b: u8) -> bool {
    65 <= b <= 90 || 97 <= b <= 122 || 48 <= b <= 57 || b == 95 || b == 46
}

pub open spec fn possible_d5(bytes: Seq<u8>) -> bool {
    (bytes.len() < 1 || bytes[0] == 68) &&
    (bytes.len() < 2 || bytes[1] == 53) &&
    (bytes.len() < 3 || bytes[2] == 46)
}

pub enum Import {
    Skip,
    Damaged,
    Follow(usize),
}

// Never queue a path if the decoder stopped inside a possible D5 token.
pub fn import_token(bytes: &[u8], invalid_tail: bool) -> (result: Import)
    ensures
        (result is Damaged) == (invalid_tail && possible_d5(bytes@) &&
            forall|j: int| 0 <= j < bytes.len() ==> #[trigger] module_byte(bytes@[j])),
        (result is Follow) == (possible_d5(bytes@) && bytes.len() > 3 &&
            module_byte(bytes@[3]) && !(result is Damaged)),
        result matches Import::Follow(n) ==> 3 < n <= bytes.len()
            && (forall|j: int| 0 <= j < n ==> #[trigger] module_byte(bytes@[j]))
            && (n < bytes.len() ==> !module_byte(bytes@[n as int]))
            && (invalid_tail ==> n < bytes.len()),
{
    // ASCII prefix D5.
    if (!bytes.is_empty() && bytes[0] != 68u8) ||
       (bytes.len() >= 2 && bytes[1] != 53u8) ||
       (bytes.len() >= 3 && bytes[2] != 46u8) {
        return Import::Skip;
    }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(),
            possible_d5(bytes@),
            forall|j: int| 0 <= j < i ==> #[trigger] module_byte(bytes@[j]),
        decreases bytes.len() - i,
    {
        if !matches!(bytes[i], 65u8..=90u8 | 97u8..=122u8 | 48u8..=57u8 | 95u8 | 46u8) {
            assert(!module_byte(bytes@[i as int]));
            assert(i >= 3) by {
                if i < 3 { assert(i == 0 || i == 1 || i == 2); }
            }
            return if i > 3 { Import::Follow(i) } else { Import::Skip };
        }
        i += 1;
    }
    if invalid_tail { Import::Damaged }
    else if i > 3 { Import::Follow(i) }
    else { Import::Skip }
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

// For canonical absolute paths, strip only a whole root, including the
// separator unless the root itself is "/". A checkout marker on the
// target's path must agree with the root selected by the caller.
pub fn relative_start(root: &[u8], target: &[u8], marker: Option<&[u8]>)
    -> (start: Option<usize>)
    ensures
        start.is_some() == (0 < root.len() <= target.len() && root@[0] == 47
            && (marker matches Some(path) ==> path@ == root@)
            && (forall|i: int| 0 <= i < root.len() ==> root@[i] == target@[i])
            && (root.len() == 1 || root.len() == target.len() || target@[root.len() as int] == 47)),
        start matches Some(n) ==> n <= target.len()
            && n == (if root.len() == 1 || root.len() == target.len() {
                root.len() as int
            } else { root.len() as int + 1 }),
{
    if root.is_empty() || root.len() > target.len() || root[0] != 47 {
        return None;
    }
    match marker {
        Some(path) if !super::report_bytes_equal(root, path) => return None,
        _ => {}
    }
    let mut i = 0;
    while i < root.len()
        invariant i <= root.len(), root.len() <= target.len(),
            forall|j: int| 0 <= j < i ==> root@[j] == target@[j],
        decreases root.len() - i,
    {
        if root[i] != target[i] { return None; }
        i += 1;
    }
    if i == 1 || i == target.len() { Some(i) }
    else if target[i] == 47 { Some(i + 1) }
    else { None }
}

// Git returns raw path components. Dots within a name and non-UTF-8 bytes are legal.
pub fn prefix_component(part: &[u8]) -> (ok: bool)
    ensures ok == (part.len() > 0 && part@ != seq![46u8] && part@ != seq![46u8, 46u8]
        && forall|i: int| 0 <= i < part.len() ==> part@[i] != 0),
{
    let dot = [46u8];
    let parent = [46u8, 46u8];
    assert(dot@ =~= seq![46u8]);
    assert(parent@ =~= seq![46u8, 46u8]);
    !part.is_empty() && !super::report_bytes_equal(part, &dot)
        && !super::report_bytes_equal(part, &parent) && first_nul(part).is_none()
}

pub enum DirectoryPrefix { Worktree, Outside, Refuse }

// Only a confirmed discovery miss can turn a failed query into a rootless count.
pub fn directory_prefix(status: i32, worktree: bool, empty: bool, outside: bool, clear: bool)
    -> (decision: DirectoryPrefix)
    ensures
        (decision is Worktree) == (status == 0 && worktree && !empty),
        (decision is Outside) == (status == 128 && empty && outside && clear),
        (decision is Refuse) == (!(status == 0 && worktree && !empty)
            && !(status == 128 && empty && outside && clear)),
{
    if status == 0 && worktree && !empty { DirectoryPrefix::Worktree }
    else if status == 128 && empty && outside && clear { DirectoryPrefix::Outside }
    else { DirectoryPrefix::Refuse }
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
