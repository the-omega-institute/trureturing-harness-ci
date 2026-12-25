//! Decisions over observed bytes. Git, SHA-256 and archive I/O are trusted.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn equal(a: &[u8], b: &[u8]) -> (ok: bool)
    ensures ok == (a@ == b@),
{
    if a.len() != b.len() { return false; }
    let mut i = 0;
    while i < a.len()
        invariant
            i <= a.len(), a.len() == b.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    {
        if a[i] != b[i] { return false; }
        i += 1;
    }
    assert(a@ =~= b@);
    true
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Archive { Selftest, Architecture }

#[derive(PartialEq, Eq, Debug)]
pub enum Selection { Ignore, Reject, Take(usize) }

pub open spec fn absent(names: &[&[u8]], path: &[u8]) -> bool {
    forall|i: int| 0 <= i < names.len() ==> #[trigger] names@[i]@ != path@
}

pub open spec fn first(names: &[&[u8]], path: &[u8], i: int) -> bool {
    &&& 0 <= i < names.len()
    &&& names@[i]@ == path@
    &&& forall|j: int| 0 <= j < i ==> #[trigger] names@[j]@ != path@
}

/// Require both fixed files as well as every source and project from the inventory.
pub fn architecture_names<'a>(
    sources: Vec<&'a [u8]>, projects: &[&'a [u8]],
    solution: &'a [u8], determinism: &'a [u8],
) -> (names: Vec<&'a [u8]>)
    ensures names@ == (sources@ + projects@).push(solution).push(determinism),
{
    let mut names = sources;
    let mut i = 0;
    while i < projects.len()
        invariant
            i <= projects.len(),
            names@ == sources@ + projects@.subrange(0, i as int),
        decreases projects.len() - i,
    {
        names.push(projects[i]);
        assert(projects@.subrange(0, i as int).push(projects@[i as int]) =~=
            projects@.subrange(0, i as int + 1));
        i += 1;
    }
    assert(projects@.subrange(0, projects.len() as int) =~= projects@);
    names.push(solution);
    names.push(determinism);
    names
}

/// Selftest contains other artifacts. The architecture snapshot permits
/// directories and exactly one regular file for each requested name.
pub fn select(
    archive: Archive, names: &[&[u8]], seen: &mut [bool],
    path: &[u8], regular: bool, directory: bool,
) -> (decision: Selection)
    ensures
        (decision == Selection::Ignore) == (names.len() == old(seen).len()
            && ((archive == Archive::Architecture && directory)
                || (archive == Archive::Selftest && absent(names, path)))),
        forall|i: usize| (decision == Selection::Take(i)) == (
            names.len() == old(seen).len() && regular
            && !(archive == Archive::Architecture && directory)
            && #[trigger] first(names, path, i as int) && !old(seen)@[i as int]),
        match decision {
            Selection::Take(i) => seen@ == old(seen)@.update(i as int, true),
            _ => seen@ == old(seen)@,
        },
{
    if names.len() != seen.len() { return Selection::Reject; }
    if matches!(archive, Archive::Architecture) && directory { return Selection::Ignore; }
    let mut i = 0;
    while i < names.len()
        invariant
            i <= names.len(), names.len() == seen.len(), seen@ == old(seen)@,
            !(archive == Archive::Architecture && directory),
            forall|j: int| 0 <= j < i ==> #[trigger] names@[j]@ != path@,
        decreases names.len() - i,
    {
        if equal(names[i], path) {
            assert(first(names, path, i as int));
            assert(!absent(names, path));
            assert forall|j: usize| first(names, path, j as int) implies j == i by {
                if i < j { assert(names@[i as int]@ != path@); }
            }
            if !regular || seen[i] { return Selection::Reject; }
            seen[i] = true;
            return Selection::Take(i);
        }
        i += 1;
    }
    match archive {
        Archive::Selftest => Selection::Ignore,
        Archive::Architecture => Selection::Reject,
    }
}

pub fn first_missing(seen: &[bool]) -> (missing: Option<usize>)
    ensures
        missing.is_none() == (forall|i: int| 0 <= i < seen.len() ==> #[trigger] seen@[i]),
        match missing {
            Some(i) => i < seen.len() && !seen@[i as int]
                && forall|j: int| 0 <= j < i ==> #[trigger] seen@[j],
            None => true,
        },
{
    let mut i = 0;
    while i < seen.len()
        invariant
            i <= seen.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] seen@[j],
        decreases seen.len() - i,
    {
        if !seen[i] { return Some(i); }
        i += 1;
    }
    None
}

pub fn four_pins(count: usize) -> (ok: bool)
    ensures ok == (count == 4),
{
    count == 4
}

/// Both revision lists are in the canonical order of the parsed maps.
pub fn same_revisions(inventories: &[&[u8]], catalogs: &[&[u8]]) -> (ok: bool)
    ensures ok == (inventories@ == catalogs@),
{
    if inventories.len() != catalogs.len() { return false; }
    let mut i = 0;
    while i < inventories.len()
        invariant
            i <= inventories.len(), inventories.len() == catalogs.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] inventories@[j] == catalogs@[j],
        decreases inventories.len() - i,
    {
        if !equal(inventories[i], catalogs[i]) { return false; }
        assert(inventories@[i as int] == catalogs@[i as int]);
        i += 1;
    }
    assert(inventories@ =~= catalogs@);
    true
}

pub fn authenticated(pin: &[u8], observed: &[u8]) -> (ok: bool)
    ensures ok == (pin@.len() == 64 && pin@ == observed@),
{
    pin.len() == 64 && equal(pin, observed)
}

/// Projects without a separate digest are bound by the catalog digest.
pub fn member_digest(source: Option<&[u8]>, policy: Option<&[u8]>, hash: &[u8]) -> (ok: bool)
    ensures ok == match source {
        Some(pin) => pin.len() == 64 && pin@ == hash@,
        None => match policy {
            Some(pin) => pin.len() == 64 && pin@ == hash@,
            None => true,
        },
    },
{
    match source {
        Some(pin) => authenticated(pin, hash),
        None => match policy {
            Some(pin) => authenticated(pin, hash),
            None => true,
        },
    }
}

pub fn accept_catalog(expected: usize, rows: usize, pin: &[u8], observed: &[u8]) -> (ok: bool)
    ensures ok == (expected > 0 && rows == expected && pin@.len() == 64 && pin@ == observed@),
{
    expected > 0 && rows == expected && authenticated(pin, observed)
}

#[derive(PartialEq, Eq, Debug)]
pub enum Payload { Insert, Reuse, Conflict }

/// A common key across revisions can only share an identical payload.
pub fn payload(prior: Option<&[u8]>, current: &[u8]) -> (action: Payload)
    ensures
        (action == Payload::Insert) == prior.is_none(),
        (action == Payload::Reuse) == (prior.is_some() && prior.unwrap()@ == current@),
        (action == Payload::Conflict) == (prior.is_some() && prior.unwrap()@ != current@),
{
    match prior {
        None => Payload::Insert,
        Some(bytes) => if equal(bytes, current) { Payload::Reuse } else { Payload::Conflict },
    }
}

}
