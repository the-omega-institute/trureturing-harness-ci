#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Ordinary changes must still have a managed owner in the candidate.
pub fn selected(copied: bool, managed: bool, present: bool)
    -> (keep: bool)
    ensures keep == (!copied && managed && present),
{
    !copied && managed && present
}

pub fn authored(included: bool, supported: bool, generated: bool) -> (keep: bool)
    ensures keep == (included && supported && !generated),
{
    included && supported && !generated
}

pub fn generated(component: &[u16], exact: bool, numeric: bool) -> (skip: bool)
    ensures skip == (exact || numeric || (component.len() > 0 && component@[0] == 95)
        || (component.len() > 4 && component@[0] == 105 && component@[1] == 110
            && component@[2] == 115 && component@[3] == 116 && 65 <= component@[4] <= 90)),
{
    // A leading underscore or "inst" followed by an ASCII uppercase letter.
    exact || numeric || (!component.is_empty() && component[0] == 95)
        || (component.len() > 4 && component[0] == 105 && component[1] == 110
            && component[2] == 115 && component[3] == 116 && matches!(component[4], 65..=90))
}

pub open spec fn digit(c: u16) -> bool { 48 <= c <= 57 }

pub open spec fn part(s: Seq<u16>, i: int) -> bool {
    0 <= i < s.len() && (digit(s[i]) || (s[i] == 95 && i > 0 && digit(s[i - 1])))
}

// The suffix after eq_ or match_ is one or more nonempty decimal segments.
pub fn numbered(s: &[u16]) -> (valid: bool)
    ensures valid == (s.len() > 0 && digit(s@[s.len() - 1]) &&
        forall|i: int| 0 <= i < s.len() ==> #[trigger] part(s@, i)),
{
    let mut i = 0;
    let mut after_digit = false;
    while i < s.len()
        invariant
            i <= s.len(),
            after_digit == (i > 0 && digit(s@[i - 1])),
            forall|j: int| 0 <= j < i ==> #[trigger] part(s@, j),
        decreases s.len() - i,
    {
        let c = s[i];
        if matches!(c, 48..=57) { after_digit = true; }
        else if c == 95 && after_digit { after_digit = false; }
        else {
            assert(!part(s@, i as int));
            return false;
        }
        assert(part(s@, i as int));
        i += 1;
    }
    after_digit
}

// Members are distinct by (path, name key), in stable ordinal path/name order.
pub fn anchor(touched: &[bool]) -> (index: Option<usize>)
    ensures match index {
        Some(i) => touched.len() >= 2 && i < touched.len() && touched@[i as int] &&
            forall|j: int| 0 <= j < i ==> !#[trigger] touched@[j],
        None => touched.len() < 2 ||
            forall|j: int| 0 <= j < touched.len() ==> !#[trigger] touched@[j],
    },
{
    if touched.len() < 2 { return None; }
    let mut i = 0;
    while i < touched.len()
        invariant
            i <= touched.len(), touched.len() >= 2,
            forall|j: int| 0 <= j < i ==> !#[trigger] touched@[j],
        decreases touched.len() - i,
    {
        if touched[i] { return Some(i); }
        i += 1;
    }
    None
}

}
