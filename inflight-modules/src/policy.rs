#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Return the byte count before the final ".lean" in a reported basename.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (result.is_some() <==> (name@.len() >= 5
        && name@[name@.len() - 5] == 46u8 && name@[name@.len() - 4] == 108u8
        && name@[name@.len() - 3] == 101u8 && name@[name@.len() - 2] == 97u8
        && name@[name@.len() - 1] == 110u8))
    && (result.is_some() ==> result.unwrap() as int + 5 == name@.len())))]
pub fn lean_stem_len(name: &[u8]) -> Option<usize> {
    let length = name.len();
    if length < 5 {
        return None;
    }
    let end = length - 5;
    if name[end] == 46u8
        && name[end + 1] == 108u8
        && name[end + 2] == 101u8
        && name[end + 3] == 97u8
        && name[end + 4] == 110u8
    {
        Some(end)
    } else {
        None
    }
}
