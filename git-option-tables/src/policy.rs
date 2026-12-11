#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Assign the three Git option arities used by the managed scanner.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (!has_value ==> result == 0) && (has_value && !attached ==> result == 1)
    && (has_value && attached ==> result == 2) && result <= 2))]
pub fn value_arity(has_value: bool, attached: bool) -> u8 {
    if !has_value {
        0
    } else if attached {
        2
    } else {
        1
    }
}
