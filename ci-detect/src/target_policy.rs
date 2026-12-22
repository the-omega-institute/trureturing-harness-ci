#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Validated coordinates and dictionary lookups come from the caller. Never
// equate an absent registration with the default enum value (S0).
pub fn controlled(depth: usize, stratum: bool, found: bool, parsed: i32, registered: i32)
    -> (allowed: bool)
    ensures allowed == (depth >= 3 && stratum && found && parsed == registered),
{
    depth >= 3 && stratum && found && parsed == registered
}

pub fn library(depth: usize, registered: bool) -> (allowed: bool)
    ensures allowed == (depth == 1 || (depth == 2 && registered)),
{
    depth == 1 || (depth == 2 && registered)
}

pub fn formal(d5: bool, stratum: bool, controlled: bool) -> (allowed: bool)
    ensures allowed == (!(d5 && stratum) || controlled),
{
    !d5 || !stratum || controlled
}

// 0 rejects before any domain lookup, 1 continues to the existing scope
// selector, 2 accepts only after the path selector has also matched.
pub fn evidence(kind: bool, selector: bool, checked: bool, path_selector: bool)
    -> (step: u32)
    ensures step <= 2,
        (step == 1) == (kind && selector && !checked),
        (step == 2) == (kind && selector && checked && path_selector),
{
    if !kind || !selector { 0 }
    else if !checked { 1 }
    else if path_selector { 2 }
    else { 0 }
}

}
