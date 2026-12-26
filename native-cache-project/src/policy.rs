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
    "tools/tests/StrataLint.Cache.Native.Tests/StrataLint.Cache.Native.Tests.csproj";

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

pub fn can_remove(artifacts: usize, setup: usize) -> (ready: bool)
    ensures ready == (artifacts == 2 && setup == 2)
{
    artifacts == 2 && setup == 2
}

/// Each pair is read from the same original path before and after --no-build.
pub fn reused(a: &[u8], now_a: &[u8], b: &[u8], now_b: &[u8]) -> (ok: bool)
    ensures ok == (a@.len() == 32 && b@.len() == 32 && a@ == now_a@ && b@ == now_b@)
{
    a.len() == 32 && b.len() == 32 && same_bytes(a, now_a) && same_bytes(b, now_b)
}

pub fn verdict(executed: usize, passed: usize, failed: usize) -> (code: u8)
    ensures
        (code == 0) == (executed == 1 && passed == 1 && failed == 0),
        (code == 1) == (executed == 1 && passed == 0 && failed == 1),
        code <= 2
{
    if executed == 1 && passed == 1 && failed == 0 { 0 }
    else if executed == 1 && passed == 0 && failed == 1 { 1 }
    else { 2 }
}
}
