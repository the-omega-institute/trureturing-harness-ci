//! Policy called by the native provider and checked directly by Verus.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Only absent files and byte-identical regular files may receive the pinned input.
#[cfg_attr(verus_keep_ghost, verus_spec(accepted => ensures
    accepted == (!present || (regular && identical))))]
pub fn input_admitted(present: bool, regular: bool, identical: bool) -> bool {
    !present || (regular && identical)
}

/// Preserve every modified regular lock before replacing it on a failed locked restore.
#[cfg_attr(verus_keep_ghost, verus_spec(save => ensures save == (regular && !identical)))]
pub fn preserve_lock(regular: bool, identical: bool) -> bool {
    regular && !identical
}

#[cfg_attr(verus_keep_ghost, verus_spec(code => ensures
    (code == 0) == (profile && ignores && one_pin && valid_oid),
    (code == 78) == !(profile && ignores && one_pin && valid_oid)))]
pub fn admission(profile: bool, ignores: bool, one_pin: bool, valid_oid: bool) -> u8 {
    if profile && ignores && one_pin && valid_oid {
        0
    } else {
        78
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(valid => ensures valid ==
  (code.len() == 40 && forall|i: int| 0 <= i < code.len() ==>
   (48 <= #[trigger] code@[i] <= 57 || 97 <= code@[i] <= 102))))]
pub fn oid(code: &[u8]) -> bool {
    if code.len() != 40 {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(invariant i <= code.len(), code.len()==40,
        forall|j:int| 0 <= j < i ==> (48 <= #[trigger] code@[j] <= 57 || 97 <= code@[j] <= 102),
        decreases code.len()-i))]
    while i < code.len() {
        let c = code[i];
        if !(48 <= c && c <= 57 || 97 <= c && c <= 102) {
            return false;
        }
        i += 1;
    }
    true
}

/// A claimed checkout carries the historical allocation facts supplied by Worktree.
#[cfg_attr(verus_keep_ghost, verus_spec(fresh => ensures fresh ==
    !(status.len() == 7 && status@[0] == 99 && status@[1] == 108 && status@[2] == 97 &&
      status@[3] == 105 && status@[4] == 109 && status@[5] == 101 && status@[6] == 100)))]
pub fn present_donor(status: &[u8]) -> bool {
    // ASCII bytes of the protocol status "claimed".
    status.len() != 7
        || !(status[0] == 99
            && status[1] == 108
            && status[2] == 97
            && status[3] == 105
            && status[4] == 109
            && status[5] == 101
            && status[6] == 100)
}
