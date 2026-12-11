#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (result == 0 <==> count == 0) && (result == 1 <==> count > 0)))]
pub fn occupancy_exit(count: usize) -> u8 {
    if count == 0 {
        0
    } else {
        1
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (result <==> (next.is_none() || next == Some(32u8)))))]
pub fn argument_end(next: Option<u8>) -> bool {
    match next {
        Some(byte) => byte == 32,
        None => true,
    }
}
