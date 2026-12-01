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
