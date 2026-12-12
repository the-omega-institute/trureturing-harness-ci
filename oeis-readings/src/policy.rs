#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub fn starts_statement(mentions_conjecture: bool, explicit: bool, marker: bool) -> (starts: bool)
    ensures starts == (mentions_conjecture && (!marker || explicit)),
{
    mentions_conjecture && (!marker || explicit)
}

pub fn mine_candidate(has_unsettled: bool, already_known: bool, already_emitted: bool) -> (emit: bool)
    ensures emit == (has_unsettled && !already_known && !already_emitted),
{
    has_unsettled && !already_known && !already_emitted
}

pub fn mine_exit(any_query_failed: bool, any_candidate: bool) -> (code: u8)
    ensures
        (code == 3) == (any_query_failed && !any_candidate),
        code == 0 || code == 3,
{
    if any_query_failed && !any_candidate { 3 } else { 0 }
}

pub fn prior_art_coverage(observed: u64, expected: u32) -> (admitted: bool)
    ensures admitted == (observed as int * 5 >= expected as int * 4),
{
    observed >= (expected as u64 * 4 + 4) / 5
}

pub fn prior_art_surfaces(tree: bool, pulls: bool, branches: bool) -> (count: u8)
    ensures
        count as int == (if tree { 1int } else { 0int }) + (if pulls { 1int } else { 0int }) + (if branches { 1int } else { 0int }),
        (count == 0) == (!tree && !pulls && !branches),
{
    (if tree { 1u8 } else { 0u8 }) + (if pulls { 1u8 } else { 0u8 }) + (if branches { 1u8 } else { 0u8 })
}

pub fn prior_art_exit(found: bool) -> (code: u8)
    ensures (code == 3) == found, (code == 0) == !found,
{
    if found { 3 } else { 0 }
}

pub fn arxiv_readable(transport_ok: bool, http_status: u16, total_present: bool) -> (readable: bool)
    ensures readable == (transport_ok && http_status == 200 && total_present),
{
    transport_ok && http_status == 200 && total_present
}

pub fn exit_status(entry: bool, scanner: bool, arxiv: bool, repository: bool, mathlib: bool) -> (code: u8)
    ensures
        (code == 0) == (entry && scanner && arxiv && repository && mathlib),
        code == 0 || code == 3,
{
    if entry && scanner && arxiv && repository && mathlib { 0 } else { 3 }
}
}
