#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub const SCHEMA: u32 = 1;

/// Only an absent declaration permits a tree scan. Preserve the declared
/// survey or its original error, including parsing and decoding failures.
pub fn select_input<T, E, F: FnOnce() -> Result<T, E>>(
    declared: Option<Result<T, E>>, scan_tree: F,
) -> (result: Result<T, E>)
    requires declared.is_none() ==> scan_tree.requires(()),
    ensures
        declared.is_some() ==> result == declared.unwrap(),
        declared.is_none() ==> scan_tree.ensures((), result),
{
    match declared {
        Some(outcome) => outcome,
        None => scan_tree(),
    }
}

pub enum Payload { DigestMismatch, Gzip, Json }

/// A digest mismatch takes precedence over the stored bytes' format.
pub fn payload(bytes: &[u8], digest_matches: bool) -> (result: Payload)
    ensures
        (result is DigestMismatch) <==> !digest_matches,
        (result is Gzip) <==> (digest_matches && bytes.len() >= 2
            && bytes@[0] == 0x1f && bytes@[1] == 0x8b),
        (result is Json) <==> (digest_matches && !(result is Gzip)),
{
    if !digest_matches {
        Payload::DigestMismatch
    } else if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        Payload::Gzip
    } else {
        Payload::Json
    }
}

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
