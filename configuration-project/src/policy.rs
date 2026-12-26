//! Production selection, policy loading, route and path decisions.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

#[allow(dead_code)]
#[path = "../../repository-contract-project/src/policy.rs"]
mod common;
use common::same_bytes;
pub use common::verdict;
pub(crate) use common::{Comparison, FastFilter, Join, accepts, combine, reduce_before};
#[allow(dead_code)]
#[path = "../../admission-selftest/src/policy.rs"]
mod routing;
pub use routing::{Route, formal_route, route_camel};

verus! {
#[allow(clippy::redundant_static_lifetimes)]
pub const PROJECT: &'static str =
    "tools/tests/StrataLint.Configuration.Tests/StrataLint.Configuration.Tests.csproj";

pub fn installed(path: &[u8], count: usize, flag: &[u8], filter: bool) -> (ok: bool)
    ensures ok == (path@ == PROJECT.spec_bytes() &&
        (count == 1 || (count == 3 && flag@ == "--filter".spec_bytes() && filter)))
{
    same_bytes(path, PROJECT.as_bytes()) &&
        (count == 1 || (count == 3 && same_bytes(flag, "--filter".as_bytes()) && filter))
}

pub fn rule_id(n: u16) -> (ok: bool)
    ensures ok == ((n <= 23 && n != 5) || n == 25 || n == 26 || 28 <= n <= 34)
{
    matches!(n, 0..=4 | 6..=23 | 25..=26 | 28..=34)
}

pub fn policy_snapshot(normalized: bool, stable: bool, hashes: bool, domains: usize, kinds: usize) -> (ok: bool)
    ensures ok == (normalized && stable && hashes && domains == 4 && kinds == 7)
{
    normalized && stable && hashes && domains == 4 && kinds == 7
}

pub fn path_observation(rule: Option<i32>, resolved: bool, expected_rule: Option<i32>, expected_target: bool) -> (ok: bool)
    ensures ok == (rule == expected_rule && resolved == expected_target)
{
    match (rule, expected_rule) {
        (None, None) => resolved == expected_target,
        (Some(a), Some(b)) => a == b && resolved == expected_target,
        _ => false,
    }
}

pub fn single_path(count: usize, first: &[u8], expected: &[u8]) -> (ok: bool)
    ensures ok == (count == 1 && first@ == expected@)
{
    count == 1 && same_bytes(first, expected)
}

pub fn route_error(d5: bool, generality: bool) -> (rule: u8)
    ensures (rule == 21) == !d5,
        (rule == 15) == (d5 && !generality),
        (rule == 0) == (d5 && generality),
        rule == 0 || rule == 15 || rule == 21,
{
    if !d5 { 21 } else if !generality { 15 } else { 0 }
}

pub fn subdomain(present: bool, empty: bool, formal: bool) -> (fault: u8)
    ensures (fault == 1) == (present && empty),
        (fault == 2) == (present && !empty && !formal),
        (fault == 0) == (!present || (!empty && formal)), fault <= 2,
{
    if !present { 0 } else if empty { 1 } else if !formal { 2 } else { 0 }
}

pub fn route_matches(gid: &[u8], path: &[u8], expected_gid: &[u8], expected_path: &[u8]) -> (ok: bool)
    ensures ok == (gid@ == expected_gid@ && path@ == expected_path@)
{
    same_bytes(gid, expected_gid) && same_bytes(path, expected_path)
}
}
