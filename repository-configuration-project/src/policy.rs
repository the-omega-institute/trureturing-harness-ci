//! Shared VSTest comparisons, followed by the policy for this one selector.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

#[allow(dead_code)]
#[path = "../../repository-contract-project/src/policy.rs"]
mod expressions;
pub(crate) use expressions::{Comparison, FastFilter, Join, accepts, combine, reduce_before};
pub use expressions::{same_bytes, verdict};

verus! {

pub type ProjectPath = &'static str;
pub const PROJECT: ProjectPath =
    "tools/tests/StrataLint.RepositoryConfiguration.Tests/StrataLint.RepositoryConfiguration.Tests.csproj";

pub fn installed(path: &[u8], count: usize, flag: &[u8], filter: bool) -> (ok: bool)
    ensures ok == (path@ == PROJECT.spec_bytes() &&
        (count == 1 || (count == 3 && flag@ == "--filter".spec_bytes() && filter)))
{
    same_bytes(path, PROJECT.as_bytes()) &&
        (count == 1 || (count == 3 && same_bytes(flag, "--filter".as_bytes()) && filter))
}

/// The TRX counters count rows. The assembly evidence counts distinct methods.
pub fn methods(snapshot: bool, routes: usize) -> (count: usize)
    ensures count == (if snapshot { 1int } else { 0int }) + (if routes > 0 { 1int } else { 0int }),
        count == 0 <==> !snapshot && routes == 0,
        count <= 2,
{
    (if snapshot { 1usize } else { 0usize }) + (if routes > 0 { 1usize } else { 0usize })
}

pub fn fixed_point(maps: (&[u8], &[u8]), domains: (&[u8], &[u8]),
    snapshots: (&[u8], &[u8]), hashes: (&[u8], &[u8])) -> (ok: bool)
    ensures ok == (maps.0@ == maps.1@ && domains.0@ == domains.1@
        && snapshots.0@ == snapshots.1@ && hashes.0@ == hashes.1@),
{
    same_bytes(maps.0, maps.1) && same_bytes(domains.0, domains.1)
        && same_bytes(snapshots.0, snapshots.1) && same_bytes(hashes.0, hashes.1)
}

pub const CHRONICLE: u8 = 67; // ASCII C
pub const PAPER: u8 = 80; // ASCII P

pub fn route_kind(plane: &[u8], selector: &[u8], artifact: &[u8], tag: &[u8]) -> (kind: u8)
    ensures
        (kind == 1) == (plane.len() == 1 && plane@[0] == CHRONICLE && selector.len() == 0 &&
            artifact@ == "markdown".spec_bytes() && tag.len() == 0),
        (kind == 2) == (plane.len() == 1 && plane@[0] == PAPER && selector.len() == 0 &&
            artifact@ == "recipe".spec_bytes() && tag.len() == 0),
        (kind == 3) == (plane.len() == 1 && plane@[0] == PAPER && selector.len() == 0 &&
            artifact@ == "frozen".spec_bytes() && tag@ == "frozen".spec_bytes()),
        kind <= 3,
{
    proof {
        reveal_strlit("frozen");
        assert("frozen".spec_bytes().len() > 0);
    }
    if plane.len() != 1 || !selector.is_empty() { return 0; }
    if plane[0] == CHRONICLE && same_bytes(artifact, "markdown".as_bytes()) && tag.is_empty() { 1 }
    else if plane[0] == PAPER && same_bytes(artifact, "recipe".as_bytes()) && tag.is_empty() { 2 }
    else if plane[0] == PAPER && same_bytes(artifact, "frozen".as_bytes()) && same_bytes(tag, "frozen".as_bytes()) { 3 }
    else { 0 }
}

pub fn route_contract(skeleton: bool, inverse: bool, hits: usize, issue: Option<i32>,
    resolves: bool, accepts_module: bool, accepts_selector: bool) -> (ok: bool)
    ensures ok == (skeleton && inverse && hits == 0 && issue == Some(0i32) && !resolves
        && !accepts_module && !accepts_selector),
{
    skeleton && inverse && hits == 0 && matches!(issue, Some(0)) &&
        !resolves && !accepts_module && !accepts_selector
}
}
