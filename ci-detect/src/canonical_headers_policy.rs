#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// SL-015 operates on a trimmed ordinary GID. Unlike a coordinate segment,
// this machine field admits slash, a single dot and two consecutive dots.
pub fn machine_field(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() > 0 && forall|i: int| 0 <= i < bytes@.len() ==>
        (65 <= #[trigger] bytes@[i] <= 90 || 97 <= bytes@[i] <= 122 || 48 <= bytes@[i] <= 57
         || bytes@[i] == 95 || bytes@[i] == 47 || bytes@[i] == 46 || bytes@[i] == 45)),
{
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), forall|j: int| 0 <= j < i ==>
            (65 <= #[trigger] bytes@[j] <= 90 || 97 <= bytes@[j] <= 122 || 48 <= bytes@[j] <= 57
             || bytes@[j] == 95 || bytes@[j] == 47 || bytes@[j] == 46 || bytes@[j] == 45),
        decreases bytes.len() - i,
    {
        let b = bytes[i];
        if !matches!(b, 65..=90 | 97..=122 | 48..=57 | 95 | 47 | 46 | 45) { return false; }
        i += 1;
    }
    !bytes.is_empty()
}

pub fn collision(count: usize) -> (emit: bool)
    ensures emit == (count > 1),
{
    count > 1
}

pub fn first(header: bool) -> (emit: bool)
    ensures emit == !header,
{
    !header
}

pub fn needs_parse(count: usize) -> (parse: bool)
    ensures parse == (count == 1),
{
    count == 1
}

pub fn second(count: usize, parsed: bool, gid: &[u16], expected: &[u16]) -> (emit: bool)
    ensures emit == (count == 1 && parsed && gid@ != expected@),
{
    needs_parse(count) && parsed && super::finding::ordinal(gid, expected) != 0
}

}
