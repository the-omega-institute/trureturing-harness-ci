#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

/// Compare the complete observed byte slices without path normalization.
pub fn same_bytes(left: &[u8], right: &[u8]) -> (equal: bool)
    ensures equal == (left@ == right@),
{
    if left.len() != right.len() {
        return false;
    }
    let mut i = 0;
    while i < left.len()
        invariant
            i <= left.len(), left.len() == right.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] left@[j] == right@[j],
        decreases left.len() - i,
    {
        if left[i] != right[i] {
            return false;
        }
        i += 1;
    }
    assert(left@ =~= right@);
    true
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Comparison {
    Equal,
    NotEqual,
    Contains,
    NotContains,
}

pub open spec fn match_at(text: Seq<u8>, needle: Seq<u8>, i: int) -> bool {
    0 <= i && i + needle.len() <= text.len() && text.subrange(i, i + needle.len()) == needle
}

/// Check a substring of the case-folded field. Empty needles match at zero.
pub(crate) fn contains_bytes(text: &[u8], needle: &[u8]) -> (found: bool)
    ensures found == (exists|i:int| match_at(text@, needle@, i)),
{
    if needle.is_empty() {
        assert(text@.subrange(0, 0) =~= needle@);
        assert(match_at(text@, needle@, 0));
        return true;
    }
    let mut i = 0usize;
    while i < text.len()
        invariant
            needle.len() > 0,
            i <= text.len(),
            forall|k: int| k < i ==> !match_at(text@, needle@, k),
        decreases text.len() - i,
    {
        if needle.len() > text.len() - i {
            assert forall|j:int| !match_at(text@, needle@, j) by {};
            return false;
        }
        if same_bytes(&text[i..i + needle.len()], needle) {
            assert(match_at(text@, needle@, i as int));
            return true;
        }
        assert(!match_at(text@, needle@, i as int));
        i += 1;
    }
    assert forall|j:int| !match_at(text@, needle@, j) by {};
    false
}

/// An absent property has no positive match, including on a trait-free case.
pub(crate) fn accepts(op: Comparison, field: Option<&[u8]>, needle: &[u8]) -> (yes: bool)
    ensures
        yes == match field {
            None => op == Comparison::NotEqual || op == Comparison::NotContains,
            Some(s) => match op {
                Comparison::Equal => s@ == needle@,
                Comparison::NotEqual => s@ != needle@,
                Comparison::Contains => exists|i:int| match_at(s@, needle@, i),
                Comparison::NotContains => forall|i:int| !match_at(s@, needle@, i),
            },
        },
{
    match field {
        None => matches!(op, Comparison::NotEqual | Comparison::NotContains),
        Some(s) => match op {
            Comparison::Equal => same_bytes(s, needle),
            Comparison::NotEqual => !same_bytes(s, needle),
            Comparison::Contains => contains_bytes(s, needle),
            Comparison::NotContains => !contains_bytes(s, needle),
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    And,
    Or,
}

/// Track the only fast-filter constructor failure reachable after a
/// successful reduction. Before its first condition the VSTest builder
/// checks the first join against a default equality operation. A leading
/// OR survives that check even if all later conditions use inequality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FastFilter {
    Start,
    LeadingOr,
    Other,
}

impl FastFilter {
    pub(crate) fn join(self, op: Join) -> (next: Self)
        ensures
            next != Self::Start,
            (next == Self::LeadingOr) == (op == Join::Or && self != Self::Other),
    {
        match (self, op) {
            (Self::Start | Self::LeadingOr, Join::Or) => Self::LeadingOr,
            _ => Self::Other,
        }
    }

    pub(crate) fn condition(self, op: Comparison) -> (next: Self)
        ensures
            next != Self::Start,
            (next == Self::LeadingOr) == (self == Self::LeadingOr && op == Comparison::NotEqual),
    {
        match (self, op) {
            (Self::LeadingOr, Comparison::NotEqual) => Self::LeadingOr,
            _ => Self::Other,
        }
    }
}

/// An open group is a barrier. Equal precedence is left associative.
pub(crate) fn reduce_before(top: Option<Join>, incoming: Join) -> (reduce: bool)
    ensures reduce == (top == Some(Join::And) ||
        (top == Some(Join::Or) && incoming == Join::Or)),
{
    match top {
        Some(Join::And) => true,
        Some(Join::Or) => matches!(incoming, Join::Or),
        None => false,
    }
}

pub type ProjectPath = &'static str;
pub const PROJECT: ProjectPath =
    "tools/tests/StrataLint.RepositoryContract.Tests/StrataLint.RepositoryContract.Tests.csproj";

pub fn installed(path: &[u8], count: usize, flag: &[u8], filter: bool) -> (ok: bool)
    ensures ok == (path@ == PROJECT.spec_bytes() &&
        (count == 1 || (count == 3 && flag@ == "--filter".spec_bytes() && filter)))
{
    same_bytes(path, PROJECT.as_bytes()) &&
        (count == 1 || (count == 3 && same_bytes(flag, "--filter".as_bytes()) && filter))
}

pub(crate) fn combine(left: bool, right: bool, op: Join) -> (value: bool)
    ensures value == if op == Join::And { left && right } else { left || right }
{
    match op { Join::And => left && right, Join::Or => left || right }
}

/// A checkout with either producer input is authoritative, even if incomplete.
pub fn fallback(makefile: bool, scripts: bool) -> (use_installed: bool)
    ensures use_installed == (!makefile && !scripts)
{
    !(makefile || scripts)
}

pub fn linked(capacity: bool, selftests: usize, dangling: usize) -> (ok: bool)
    ensures ok == (capacity && selftests == 2 && dangling == 0)
{
    capacity && selftests == 2 && dangling == 0
}

pub fn releases(count: usize, resources: usize) -> (ok: bool)
    ensures ok == (count == 2 && resources == count)
{
    count == 2 && resources == 2
}

pub fn valid_checksum(hex: &[u8]) -> (ok: bool)
    ensures ok == (hex.len() == 64 && forall|j: int| 0 <= j < 64 ==>
        (48 <= #[trigger] hex@[j] <= 57 || 97 <= hex@[j] <= 102))
{
    if hex.len() != 64 { return false; }
    let mut i = 0;
    while i < hex.len()
        invariant
            i <= hex.len(), hex.len() == 64,
            forall|j: int| 0 <= j < i ==> (48 <= #[trigger] hex@[j] <= 57 || 97 <= hex@[j] <= 102),
        decreases hex.len() - i,
    {
        let c = hex[i];
        if !((48..=57).contains(&c) || (97..=102).contains(&c)) { return false; }
        i += 1;
    }
    true
}

pub fn invocation(line: &[u8], plain: &[u8], aggressive: &[u8]) -> (ok: bool)
    ensures ok == (line@ == plain@ || line@ == aggressive@)
{
    same_bytes(line, plain) || same_bytes(line, aggressive)
}

pub fn verdict(selected: usize, total: usize, passed: usize, failed: usize) -> (code: u8)
    ensures
        (code == 0) == (selected > 0 && total == selected && passed == total && failed == 0),
        (code == 1) == (selected > 0 && total == selected && failed > 0 && passed + failed == total),
        code <= 2
{
    if selected == 0 || total != selected || passed > total || failed != total - passed { 2 }
    else if failed == 0 { 0 }
    else { 1 }
}

// BOM priority follows the compile-proof source reader.
fn prefix<const N: usize>(data: &[u8], mark: &[u8; N]) -> (matches: bool)
    ensures matches == (N <= data.len() && data@.take(N as int) == mark@),
{
    if data.len() < N { return false; }
    let mut i = 0;
    while i < N
        invariant
            i <= N, N <= data.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] data@[j] == mark@[j],
        decreases N - i,
    {
        if data[i] != mark[i] { return false; }
        i += 1;
    }
    assert(data@.take(N as int) =~= mark@);
    true
}

pub enum Encoding { Utf8, Utf8Bom, Utf16Le, Utf16Be, Utf32Le, Utf32Be }

// The UTF-32 LE signature begins with the complete UTF-16 LE signature.
pub fn encoding(data: &[u8]) -> (enc: Encoding)
    ensures
        enc is Utf32Le <==> data.len() >= 4 && data@.take(4) == seq![255u8,254u8,0u8,0u8],
        enc is Utf32Be <==> data.len() >= 4 && data@.take(4) == seq![0u8,0u8,254u8,255u8],
        enc is Utf16Le <==> !(enc is Utf32Le) && data.len() >= 2 && data@.take(2) == seq![255u8,254u8],
        enc is Utf16Be <==> data.len() >= 2 && data@.take(2) == seq![254u8,255u8],
        enc is Utf8Bom <==> data.len() >= 3 && data@.take(3) == seq![239u8,187u8,191u8],
{
    if prefix(data, &[255,254,0,0]) { Encoding::Utf32Le }
    else if prefix(data, &[0,0,254,255]) { Encoding::Utf32Be }
    else if prefix(data, &[255,254]) { Encoding::Utf16Le }
    else if prefix(data, &[254,255]) { Encoding::Utf16Be }
    else if prefix(data, &[239,187,191]) { Encoding::Utf8Bom }
    else { Encoding::Utf8 }
}

}
