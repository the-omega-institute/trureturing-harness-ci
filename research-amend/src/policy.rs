#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Refuse to emit and amend if Lean source has changed.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (dirty ==> result == 6) && (!dirty ==> result == 0)))]
pub fn lean_guard(dirty: bool) -> u8 {
    if dirty {
        6
    } else {
        0
    }
}

/// A failed first or second emission ends the amendment before staging.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (status != 0 ==> result == 5) && (status == 0 ==> result == 0)))]
pub fn emit_guard(status: i32) -> u8 {
    if status == 0 {
        0
    } else {
        5
    }
}

/// Only the worktree's selected renderer can run the corpus.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    result == (profile && version)))]
pub fn corpus_ready(profile: bool, version: bool) -> bool {
    profile && version
}
