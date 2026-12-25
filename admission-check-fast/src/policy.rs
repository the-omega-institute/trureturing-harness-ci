#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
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

// An unsuccessful test run is terminal. Only a normal zero exit admits the TRX reader.
pub fn test_failure(code: Option<i32>) -> (failure: Option<i32>)
    ensures
        failure.is_none() == (code == Some(0i32)),
        code.is_none() ==> failure == Some(2i32),
        code.is_some() && code != Some(0i32) ==> failure == code,
{
    match code {
        Some(0) => None,
        Some(status) => Some(status),
        None => Some(2),
    }
}
}
