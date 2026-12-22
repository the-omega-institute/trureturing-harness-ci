#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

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
