#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub fn finish(check: u8, stdout_empty: bool, stable: bool, solution: u8) -> (code: u8)
    ensures
        solution != 0 ==> code == solution,
        solution == 0 && check != 0 ==> code == check,
        solution == 0 && check == 0 && (!stable || !stdout_empty) ==> code == 1,
        (code == 0) == (solution == 0 && check == 0 && stable && stdout_empty),
{
    if solution != 0 { solution }
    else if check != 0 { check }
    else if !stable || !stdout_empty { 1 }
    else { 0 }
}

pub fn same_input(before: &[u8], after: &[u8]) -> (same: bool)
    ensures same == (before.len() == 32 && after.len() == 32 && before@ == after@),
{
    if before.len() != 32 || after.len() != 32 { return false; }
    let mut pos = 0;
    while pos < before.len()
        invariant
            before.len() == 32, after.len() == 32, pos <= before.len(),
            forall|i: int| 0 <= i < pos ==> #[trigger] before@[i] == after@[i],
        decreases before.len() - pos,
    {
        if before[pos] != after[pos] { return false; }
        pos += 1;
    }
    assert(before@ =~= after@);
    true
}
}
