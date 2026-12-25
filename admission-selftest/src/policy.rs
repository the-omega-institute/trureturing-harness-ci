#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn filemap_actor_name(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() > 0 && forall|i: int| 0 <= i < bytes@.len() ==>
        (65 <= #[trigger] bytes@[i] <= 90 || 97 <= bytes@[i] <= 122 ||
         (i > 0 && (48 <= bytes@[i] <= 57 || bytes@[i] == 45 || bytes@[i] == 46)))),
{
    if bytes.is_empty() { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), forall|j: int| 0 <= j < i ==>
            (65 <= #[trigger] bytes@[j] <= 90 || 97 <= bytes@[j] <= 122 ||
             (j > 0 && (48 <= bytes@[j] <= 57 || bytes@[j] == 45 || bytes@[j] == 46))),
        decreases bytes.len() - i,
    {
        let byte = bytes[i];
        let letter = matches!(byte, 65..=90 | 97..=122);
        let suffix = matches!(byte, 48..=57 | 45 | 46);
        if !letter && !(i > 0 && suffix) { return false; }
        i += 1;
    }
    true
}

pub fn canonical_manifest_lines(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() > 0 && bytes@[bytes@.len() - 1] == 10
        && forall|i: int| 0 <= i < bytes@.len() ==> bytes@[i] != 13),
{
    if bytes.is_empty() || bytes[bytes.len() - 1] != 10 { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), forall|j: int| 0 <= j < i ==> bytes@[j] != 13,
        decreases bytes.len() - i,
    {
        if bytes[i] == 13 { return false; }
        i += 1;
    }
    true
}

pub fn gid_formal_address(stratum: bool, special: bool, module: bool, buckets: &[bool], repeats: &[bool]) -> (valid: bool)
    ensures valid == (module && ((special && buckets@.len() == 0 && repeats@.len() == 0)
        || (stratum && buckets@.len() > 0 && repeats@.len() + 1 == buckets@.len()
            && (forall|i: int| 0 <= i < buckets@.len() ==> #[trigger] buckets@[i])
            && (forall|i: int| 0 <= i < repeats@.len() ==> !#[trigger] repeats@[i])))),
{
    if !module { return false; }
    if buckets.is_empty() { return special && repeats.is_empty(); }
    if !stratum || repeats.len() != buckets.len() - 1 { return false; }
    let mut i = 0;
    while i < buckets.len()
        invariant i <= buckets.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] buckets@[j],
        decreases buckets.len() - i,
    {
        if !buckets[i] { return false; }
        i += 1;
    }
    let mut j = 0;
    while j < repeats.len()
        invariant j <= repeats.len(),
            forall|k: int| 0 <= k < j ==> !#[trigger] repeats@[k],
        decreases repeats.len() - j,
    {
        if repeats[j] { return false; }
        j += 1;
    }
    true
}

pub fn route_camel(segment: &[u8]) -> (valid: bool)
    ensures valid == (segment@.len() > 0 && 65 <= segment@[0] <= 90
        && forall|i: int| 0 <= i < segment@.len() ==> (65 <= #[trigger] segment@[i] <= 90
            || 97 <= segment@[i] <= 122 || 48 <= segment@[i] <= 57)),
{
    if segment.is_empty() || segment[0] < 65 || segment[0] > 90 { return false; }
    let mut i = 0;
    while i < segment.len()
        invariant i <= segment.len(), forall|j: int| 0 <= j < i ==> (65 <= #[trigger] segment@[j] <= 90
            || 97 <= segment@[j] <= 122 || 48 <= segment@[j] <= 57),
        decreases segment.len() - i,
    {
        let b = segment[i];
        if !matches!(b, 65..=90 | 97..=122 | 48..=57) {
            return false;
        }
        i += 1;
    }
    true
}

pub enum Route { Ordinary, Special, BadModule, SpecialChain, BadChain, RepeatsDomain, RepeatsSegment, Uncontrolled }

pub fn formal_route(module: bool, special: bool, chain: bool, segments: bool, first_repeats: bool,
    adjacent_repeat: bool, registered: bool) -> (route: Route)
    ensures
        (route is BadModule) == !module,
        (route is SpecialChain) == (module && special && chain),
        (route is Special) == (module && special && !chain),
        (route is BadChain) == (module && !special && !segments),
        (route is RepeatsDomain) == (module && !special && segments && first_repeats),
        (route is RepeatsSegment) == (module && !special && segments && !first_repeats && adjacent_repeat),
        (route is Uncontrolled) == (module && !special && segments && !first_repeats && !adjacent_repeat && !registered),
        (route is Ordinary) == (module && !special && segments && !first_repeats && !adjacent_repeat && registered),
{
    if !module { Route::BadModule }
    else if special { if chain { Route::SpecialChain } else { Route::Special } }
    else if !segments { Route::BadChain }
    else if first_repeats { Route::RepeatsDomain }
    else if adjacent_repeat { Route::RepeatsSegment }
    else if !registered { Route::Uncontrolled }
    else { Route::Ordinary }
}

/// Equality of the actual bytes observed by the admission command. Used for both
/// routed values and the two independently computed selftest transcripts.
pub fn selftest_bytes_equal(left: &[u8], right: &[u8]) -> (equal: bool)
    ensures equal == (left@ == right@),
{
    if left.len() != right.len() {
        return false;
    }
    let mut i = 0;
    while i < left.len()
        invariant
            i <= left.len(), left.len() == right.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] left@[j] == right@[j],
        decreases left.len() - i,
    {
        if left[i] != right[i] {
            return false;
        }
        i += 1;
    }
    assert(left@ =~= right@);
    true
}

/// A parsed source is present only when the old directory and pointer coexist.
pub fn selftest_pin_conflict(selected: &[u8], historical: Option<&[u8]>) -> (reject: bool)
    ensures reject == (historical is Some && historical->Some_0@ == selected@),
{
    match historical {
        Some(source) => selftest_bytes_equal(source, selected),
        None => false,
    }
}

pub fn selftest_probe_matches(gid: &[u8], path: &[u8], expected_gid: &[u8], expected_path: &[u8]) -> (matches: bool)
    ensures matches == (gid@ == expected_gid@ && path@ == expected_path@),
{
    selftest_bytes_equal(gid, expected_gid) && selftest_bytes_equal(path, expected_path)
}

}
