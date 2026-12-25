#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
// The whole compressed archive is pinned, including members that Admission omits.
pub const PIN: [u8; 32] = [
    0x69, 0x0c, 0xd5, 0x09, 0xb1, 0xab, 0xc8, 0x39,
    0x23, 0x0c, 0xea, 0x1c, 0x46, 0x6c, 0x5a, 0x40,
    0x4c, 0x4b, 0x8c, 0x2e, 0x6b, 0x84, 0xd5, 0x7b,
    0x88, 0x87, 0x7a, 0x5f, 0xbf, 0x3b, 0x87, 0xa2,
];

pub fn for_admission<'a>(archive: &'a [u8], digest: &[u8; 32]) -> (accepted: Option<&'a [u8]>)
    ensures
        accepted.is_some() == (digest@ == PIN@),
        accepted.is_some() ==> accepted.unwrap()@ == archive@,
{
    let mut i = 0;
    while i < digest.len()
        invariant
            i <= digest.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] digest@[j] == PIN@[j],
        decreases digest.len() - i,
    {
        if digest[i] != PIN[i] {
            return None;
        }
        i += 1;
    }
    assert(digest@ =~= PIN@);
    Some(archive)
}
}
