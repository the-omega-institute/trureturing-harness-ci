#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub fn valid_chunk(bytes: usize) -> (ok: bool)
    ensures ok == (0 < bytes <= 6000)
{
    bytes > 0 && bytes <= 6000
}

pub fn next_offset(pos: usize, length: usize, chunk: usize) -> (next: usize)
    requires pos < length, 0 < chunk <= 6000,
    ensures pos < next <= length, next - pos <= chunk,
            next == length || next - pos == chunk,
{
    if length - pos <= chunk { length } else { pos + chunk }
}

pub fn verified(complete: bool, matching: bool) -> (commit: bool)
    ensures commit == (complete && matching)
{
    complete && matching
}
}
