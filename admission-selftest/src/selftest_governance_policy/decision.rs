#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub enum Reference {
    WrongCount,
    PrivateAssets,
    Accepted,
}

pub fn analyzer_reference(count: usize, private: bool) -> (decision: Reference)
    ensures
        (decision is WrongCount) == (count != 1),
        (decision is PrivateAssets) == (count == 1 && !private),
        (decision is Accepted) == (count == 1 && private),
{
    if count != 1 { Reference::WrongCount } else if !private { Reference::PrivateAssets } else { Reference::Accepted }
}

// The CLI forbids the Guid denylist. Required denylists must appear exactly once.
pub fn valid_includes(count: usize, required: bool) -> (valid: bool)
    ensures valid == ((required && count == 1) || (!required && count == 0)),
{
    if required { count == 1 } else { count == 0 }
}

// Wrong count, noncanonical judge order and unverified component, respectively.
pub fn tower_findings(count: usize, judges: bool, verified: bool) -> (reject: (bool, bool, bool))
    ensures
        reject.0 == (count != 1),
        reject.1 == (count == 1 && !judges),
        reject.2 == (count == 1 && !verified),
{
    (count != 1, count == 1 && !judges, count == 1 && !verified)
}

// The caller compares sorted symbols pairwise. Unequal multiplicities or any unequal pair reject.
pub fn same_matrix(expected: usize, actual: usize, equal_pairs: &[bool]) -> (same: bool)
    ensures same == (expected == actual && equal_pairs.len() == expected
        && forall|i: int| 0 <= i < equal_pairs.len() ==> #[trigger] equal_pairs@[i]),
{
    if expected != actual || equal_pairs.len() != expected { return false; }
    let mut i = 0;
    while i < equal_pairs.len()
        invariant
            i <= equal_pairs.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] equal_pairs@[j],
        decreases equal_pairs.len() - i,
    {
        if !equal_pairs[i] { return false; }
        i += 1;
    }
    true
}
}
