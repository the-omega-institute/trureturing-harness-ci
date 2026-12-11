#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub fn needs_extraction(present: bool, size: u64) -> (answer: bool)
    ensures answer == !(present && size > 0)
{
    !present || size == 0
}

pub fn publish_text(transfer_ok: bool, extractor_ok: bool) -> (answer: bool)
    ensures answer == (transfer_ok && extractor_ok)
{
    transfer_ok && extractor_ok
}
}
