#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(code => ensures
    (findings == 0 ==> code == 0) && (findings > 0 ==> code == 1)))]
pub fn exit_code(findings: u64) -> u8 {
    if findings == 0 {
        0
    } else {
        1
    }
}
