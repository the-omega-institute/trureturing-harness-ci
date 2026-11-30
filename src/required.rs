//! Verify both provenance and successful completion of every scheduled CI unit.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
fn equal_bytes(expected: &[u8], observed: &[u8]) -> (equal: bool)
    ensures equal == (expected@ == observed@),
{
    if expected.len() != observed.len() { return false; }
    let mut i = 0;
    while i < expected.len()
        invariant i <= expected.len(), expected.len() == observed.len(),
            forall|j: int| 0 <= j < i ==> (#[trigger] expected@[j]) == observed@[j],
        decreases expected.len() - i,
    {
        if expected[i] != observed[i] { return false; }
        i += 1;
    }
    assert(expected@ =~= observed@);
    true
}

/// The adapter encodes (base, head, plan digest, run/attempt, unit) for each row.
/// The expected rows are distinct in unit order. Each observation carries its exit code.
pub fn required_passes(expected: &[Vec<u8>], observed: &[(Vec<u8>, i32)]) -> (accepted: bool)
    ensures accepted == (expected.len() == observed.len() &&
        forall|i: int| 0 <= i < expected.len() ==> (#[trigger] expected@[i])@ == observed@[i].0@
            && observed@[i].1 == 0),
{
    if expected.len() != observed.len() { return false; }
    let mut i = 0;
    while i < expected.len()
        invariant i <= expected.len(), expected.len() == observed.len(),
            forall|j: int| 0 <= j < i ==> (#[trigger] expected@[j])@ == observed@[j].0@
                && observed@[j].1 == 0,
        decreases expected.len() - i,
    {
        if !equal_bytes(&expected[i], &observed[i].0) || observed[i].1 != 0 {
            return false;
        }
        assert forall|j: int| 0 <= j < i + 1 implies
            (#[trigger] expected@[j])@ == observed@[j].0@ && observed@[j].1 == 0 by {
            if j != i { assert(0 <= j < i); }
        }
        i += 1;
    }
    true
}
/// Any accepted, nonempty schedule rules out an observed failure at every selected index.
pub proof fn no_failed_unit_in_an_accepted_plan(expected: &[Vec<u8>], observed: &[(Vec<u8>, i32)], k: int)
    requires 0 <= k < expected.len(), expected.len() == observed.len(),
        forall|i: int| 0 <= i < expected.len() ==> (#[trigger] expected@[i])@ == observed@[i].0@
            && observed@[i].1 == 0,
    ensures expected@[k]@ == observed@[k].0@ && observed@[k].1 == 0,
{}
}
