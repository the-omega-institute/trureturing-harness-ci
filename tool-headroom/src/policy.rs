#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub const SCHEMA: u32 = 1;

pub enum Header { Identity, Limits, Valid }

/// Schema and source errors take priority over malformed capacity data.
/// The parser supplies the identity comparison and digest syntax.
pub fn projection_header(
    schema: u32, same_source: bool, lines: u64, files: u64, valid_digest: bool,
) -> (result: Header)
    ensures
        (result is Identity) <==> (schema != SCHEMA || !same_source),
        (result is Limits) <==> (schema == SCHEMA && same_source &&
            (lines == 0 || files == 0 || !valid_digest)),
        (result is Valid) <==> (schema == SCHEMA && same_source &&
            lines > 0 && files > 0 && valid_digest),
{
    if schema != SCHEMA || !same_source {
        Header::Identity
    } else if lines == 0 || files == 0 || !valid_digest {
        Header::Limits
    } else {
        Header::Valid
    }
}

pub fn remaining(limit: u64, count: u64) -> (left: i128)
    ensures left as int == limit as int - count as int,
{
    limit as i128 - count as i128
}

pub fn report_row(limit: u64, count: u64, margin: i128) -> (left: Option<i128>)
    ensures
        left.is_some() <==> (limit as int - count as int) < (margin as int),
        left.is_some() ==> left.unwrap() as int == limit as int - count as int,
{
    let left = remaining(limit, count);
    if left < margin {
        Some(left)
    } else {
        None
    }
}

/// Ascending keys give descending counts and ascending remaining capacity.
pub fn count_key(count: u64) -> (key: u64)
    ensures key as int == u64::MAX as int - count as int,
{
    u64::MAX - count
}

pub proof fn count_key_order(limit: u64, a: u64, b: u64)
    ensures
        ((u64::MAX as int - a as int) < (u64::MAX as int - b as int))
            <==> ((limit as int - a as int) < (limit as int - b as int)),
        (u64::MAX as int - a as int == u64::MAX as int - b as int) <==> a == b,
{
}
}
