#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn report_member(root: bool, d5: bool, reg: bool, lean: bool) -> (member: bool)
    ensures member == (root || (d5 && lean) || (reg && lean)),
{
    root || ((d5 || reg) && lean)
}

pub fn prerequisites(source: bool, report: bool, bytes: bool) -> (status: i32)
    ensures
        (status == 1) == !source,
        (status == 2) == (source && !report),
        (status == 3) == (source && report && !bytes),
        (status == 0) == (source && report && bytes),
{
    if !source { 1 } else if !report { 2 } else if !bytes { 3 } else { 0 }
}

// The previous reader uses .NET Char.IsWhiteSpace on UTF-16 code units.
pub open spec fn space(c: u16) -> bool {
    9 <= c <= 13 || c == 32 || c == 133 || c == 160 || c == 5760 ||
    8192 <= c <= 8202 || c == 8232 || c == 8233 || c == 8239 || c == 8287 || c == 12288
}

pub fn nonblank(value: &[u16]) -> (valid: bool)
    ensures valid == (exists|i: int| 0 <= i < value.len() && !space(#[trigger] value@[i])),
{
    let mut i = 0;
    while i < value.len()
        invariant
            i <= value.len(),
            forall|j: int| 0 <= j < i ==> space(#[trigger] value@[j]),
        decreases value.len() - i,
    {
        let c = value[i];
        if !((9 <= c && c <= 13) || c == 32 || c == 133 || c == 160 || c == 5760 ||
            (8192 <= c && c <= 8202) || c == 8232 || c == 8233 || c == 8239 || c == 8287 || c == 12288) {
            assert(!space(value@[i as int]));
            return true;
        }
        i += 1;
    }
    false
}

pub fn address(value: &[u16]) -> (valid: bool)
    ensures valid == ((value.len() == 71 || (value.len() == 72 && value@[71] == 10))
        && value@[0] == 115 && value@[1] == 104 && value@[2] == 97 && value@[3] == 50
        && value@[4] == 53 && value@[5] == 54 && value@[6] == 58
        && forall|i: int| 7 <= i < 71 ==>
            (48 <= #[trigger] value@[i] <= 57 || 97 <= value@[i] <= 102)),
{
    // The original ^sha256:[0-9a-f]{64}$ accepts one final LF.
    if value.len() != 71 && !(value.len() == 72 && value[71] == 10) { return false; }
    if value[0] != 115 || value[1] != 104 || value[2] != 97 || value[3] != 50
        || value[4] != 53 || value[5] != 54 || value[6] != 58 { return false; }
    let mut i = 7;
    while i < 71
        invariant
            7 <= i <= 71, value.len() >= 71,
            forall|j: int| 7 <= j < i ==>
                (48 <= #[trigger] value@[j] <= 57 || 97 <= value@[j] <= 102),
        decreases 71 - i,
    {
        let c = value[i];
        if !((48 <= c && c <= 57) || (97 <= c && c <= 102)) { return false; }
        i += 1;
    }
    true
}

}
