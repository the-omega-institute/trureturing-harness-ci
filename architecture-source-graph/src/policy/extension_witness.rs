//! Witnesses are positive only. Missing metadata never establishes a conversion.
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn classic(
    direct: bool, ordinary_excluded: bool, array: bool, comparison: bool,
    count: usize, signature: bool,
) -> (ok: bool)
    ensures
        ok == ((direct || ordinary_excluded) && array && comparison && count == 1 && signature),
        !direct && !ordinary_excluded ==> !ok,
        count != 1 ==> !ok,
{
    array && comparison && signature && count == 1 && (direct || ordinary_excluded)
}

pub fn group(
    has_base: bool, receiver_member: bool, primary_member: bool, local_groups: usize,
) -> (eligible: bool)
    ensures eligible == (!has_base && !receiver_member && !primary_member && local_groups > 0),
{
    local_groups != 0 && !(has_base || receiver_member || primary_member)
}

/// Each supported metadata conversion preserves the actual generic argument.
pub fn project(
    immutable_array: bool, hash_set: bool,
    array_to_enumerable: bool, set_to_read_only_set: bool, by_ref: bool,
) -> (kind: Option<bool>)
    ensures
        kind == Some(true) <==> !by_ref && immutable_array && !hash_set && array_to_enumerable,
        kind == Some(false) <==> !by_ref && hash_set && !immutable_array && set_to_read_only_set,
        by_ref ==> kind.is_none(),
{
    if by_ref || immutable_array == hash_set {
        None
    } else if immutable_array && array_to_enumerable {
        Some(true)
    } else if hash_set && set_to_read_only_set {
        Some(false)
    } else {
        None
    }
}
} // verus!
