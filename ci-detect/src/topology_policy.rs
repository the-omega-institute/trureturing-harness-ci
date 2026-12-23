#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Only the unpinned, bound snapshot can consume installed project identities.
pub fn inventory(configured: bool, pinned: bool, binding: bool, regular: bool, pin_in_index: bool)
    -> (step: u8)
    ensures
        (step == 0) == (!configured || pinned || !binding),
        (step == 1) == (configured && !pinned && binding && (!regular || pin_in_index)),
        (step == 2) == (configured && !pinned && binding && regular && !pin_in_index),
        step <= 2,
{
    if !configured || pinned || !binding { 0 }
    else if !regular || pin_in_index { 1 }
    else { 2 }
}

pub fn coverage(unregistered: bool, require_all: bool, absent: bool) -> (step: u8)
    ensures
        (step == 1) == unregistered,
        (step == 2) == (!unregistered && require_all && absent),
        (step == 0) == (!unregistered && (!require_all || !absent)),
        step <= 2,
{
    if unregistered { 1 }
    else if require_all && absent { 2 }
    else { 0 }
}

pub fn identity(published: bool, readable: bool) -> (step: u8)
    ensures
        (step == 1) == published,
        (step == 2) == (!published && readable),
        (step == 0) == (!published && !readable),
        step <= 2,
{
    if published { 1 } else if readable { 2 } else { 0 }
}

pub fn production(count: usize, tests: usize) -> (result: (bool, bool))
    ensures result.0 == (count > 1), result.1 == (tests != 1),
{
    (count > 1, tests != 1)
}

pub fn ownership(owner: bool, referenced: bool) -> (result: (bool, bool))
    ensures result.0 == !owner, result.1 == (owner && !referenced),
{
    (!owner, owner && !referenced)
}

pub fn references(owned: bool, test: bool, to_production: bool, to_test: bool, owner: bool)
    -> (result: (bool, bool))
    ensures result.0 == (owned && to_production && !owner), result.1 == (test && to_test),
{
    (owned && to_production && !owner, test && to_test)
}

pub fn touches(test_edge: bool, changed: bool) -> (strict: bool)
    ensures strict == (!test_edge && changed),
{
    !test_edge && changed
}

pub fn created(missing: bool, inherited: bool) -> (strict: bool)
    ensures strict == (missing && !inherited),
{
    missing && !inherited
}

// An exchange of identities fails even when the candidate has fewer violations.
pub fn decision(touched: bool, created_owner: bool, introduced: usize, removed: usize)
    -> (result: (bool, bool))
    ensures
        result.1 == (touched || created_owner),
        result.0 == (introduced == 0 && (!(touched || created_owner) || removed > 0)),
        introduced > 0 ==> !result.0,
{
    let strict = touched || created_owner;
    (introduced == 0 && (!strict || removed > 0), strict)
}

}
