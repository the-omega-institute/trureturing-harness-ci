//! Decisions over the observed repository, Markdown and result counts.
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
pub(crate) use common::{Comparison, FastFilter, Join, accepts, combine, reduce_before};
pub use common::{Encoding, encoding, verdict};

verus! {
#[allow(clippy::redundant_static_lifetimes)]
pub const PROJECT: &'static str =
    "tools/tests/StrataLint.InstructionContract.Tests/StrataLint.InstructionContract.Tests.csproj";

pub fn installed(path: &[u8], count: usize, flag: &[u8], filter: bool) -> (ok: bool)
    ensures ok == (path@ == PROJECT.spec_bytes() &&
        (count == 1 || (count == 3 && flag@ == "--filter".spec_bytes() && filter)))
{
    same_bytes(path, PROJECT.as_bytes()) &&
        (count == 1 || (count == 3 && same_bytes(flag, "--filter".as_bytes()) && filter))
}

pub fn checkout_tools(pin: bool, makefile: bool) -> (local: bool)
    ensures local <==> pin && makefile
{ pin && makefile }

/// The parser gives a separate text event for each decoded reference.
/// Inline code does not enter this branch.
pub fn plain_text(raw: &[u8], decoded: &[u8]) -> (include: bool)
    ensures include == !(raw@.len() > 0 && raw@[0] == 38 &&
        raw@[raw@.len()-1] == 59 && raw@ != decoded@)
{
    raw.is_empty() || raw[0] != 38 || raw[raw.len()-1] != 59 || same_bytes(raw, decoded)
}

pub fn literal(found: bool, required: bool) -> (ok: bool)
    ensures ok <==> (if required { found } else { !found })
{ found == required }

pub fn ordered(headings: usize, lists: usize, items: usize, required: usize) -> (ok: bool)
    ensures ok <==> headings == 1 && lists == 1 && items == required
{ headings == 1 && lists == 1 && items == required }

pub fn authority(first: bool, last: bool, parallel_tables: usize) -> (ok: bool)
    ensures ok <==> first && last && parallel_tables == 0
{ first && last && parallel_tables == 0 }

pub fn anchors(methods: usize, own: usize, method_errors: usize, own_errors: usize) -> (ok: bool)
    ensures ok <==> methods > 0 && own > 0 && method_errors == 0 && own_errors == 0
{ methods != 0 && own != 0 && method_errors == 0 && own_errors == 0 }

#[allow(clippy::manual_range_contains)]
pub fn boundary(next: Option<u8>) -> (ok: bool)
    ensures ok == match next {
        None => true,
        Some(b) => !(65 <= b <= 90 || 97 <= b <= 122 || 48 <= b <= 57 || b == 95 || b == 39),
    }
{
    match next {
        None => true,
        Some(b) => !((b >= 65 && b <= 90) || (b >= 97 && b <= 122) ||
            (b >= 48 && b <= 57) || b == 95 || b == 39),
    }
}
}
