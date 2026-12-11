#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
// The receipt indicates availability. Its payload separately describes the job outcome.
pub fn observation(available: bool, expired: bool) -> (status: Option<u8>)
    ensures
        (status == Some(0u8)) == available,
        (status == Some(124u8)) == (!available && expired),
        status.is_none() == (!available && !expired),
{
    if available { Some(0) } else if expired { Some(124) } else { None }
}
}
