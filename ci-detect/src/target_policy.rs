#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Validated coordinates and dictionary lookups come from the caller. Never
// equate an absent registration with the default enum value (S0).
pub fn controlled(depth: usize, stratum: bool, found: bool, parsed: i32, registered: i32)
    -> (allowed: bool)
    ensures allowed == (depth >= 3 && stratum && found && parsed == registered),
{
    depth >= 3 && stratum && found && parsed == registered
}

pub fn library(depth: usize, registered: bool) -> (allowed: bool)
    ensures allowed == (depth == 1 || (depth == 2 && registered)),
{
    depth == 1 || (depth == 2 && registered)
}

pub fn formal(d5: bool, stratum: bool, controlled: bool) -> (allowed: bool)
    ensures allowed == (!(d5 && stratum) || controlled),
{
    !d5 || !stratum || controlled
}

// 0 rejects before any domain lookup, 1 continues to the existing scope
// selector, 2 accepts only after the path selector has also matched.
pub fn evidence(kind: bool, selector: bool, checked: bool, path_selector: bool)
    -> (step: u32)
    ensures step <= 2,
        (step == 1) == (kind && selector && !checked),
        (step == 2) == (kind && selector && checked && path_selector),
{
    if !kind || !selector { 0 }
    else if !checked { 1 }
    else if path_selector { 2 }
    else { 0 }
}

// SL-011 accepts any file extension. Only a Blueprint path changes
// the unknown-domain label. Evidence uses the same text as D5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainScope { Skip, Regular, Mirror }

pub fn domain_scope(d5: bool, blueprint: bool, evidence: bool, nested_d5: bool,
    depth: usize, stratum: &[u16]) -> (scope: DomainScope)
    ensures
        (scope != DomainScope::Skip) == (
            ((d5 && depth >= 4) || ((blueprint || evidence) && nested_d5 && depth >= 5))
            && stratum.len() == 2 && stratum@[0] == 83 && 48 <= stratum@[1] <= 52),
        (scope == DomainScope::Mirror) == (scope != DomainScope::Skip && !d5 && blueprint),
{
    if stratum.len() != 2 || stratum[0] != 83 || stratum[1] < 48 || stratum[1] > 52 {
        DomainScope::Skip
    } else if d5 && depth >= 4 {
        DomainScope::Regular
    } else if nested_d5 && depth >= 5 && (blueprint || evidence) {
        if blueprint { DomainScope::Mirror } else { DomainScope::Regular }
    } else {
        DomainScope::Skip
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainFinding { None, Unknown, UnknownMirror, WrongStratum }

pub fn domain_finding(scope: DomainScope, present: bool, equal: bool) -> (result: DomainFinding)
    ensures
        (result == DomainFinding::None) == (scope == DomainScope::Skip || (present && equal)),
        (result == DomainFinding::Unknown) == (scope == DomainScope::Regular && !present),
        (result == DomainFinding::UnknownMirror) == (scope == DomainScope::Mirror && !present),
        (result == DomainFinding::WrongStratum) == (scope != DomainScope::Skip && present && !equal),
{
    match scope {
        DomainScope::Skip => DomainFinding::None,
        _ if present && equal => DomainFinding::None,
        _ if present => DomainFinding::WrongStratum,
        DomainScope::Mirror => DomainFinding::UnknownMirror,
        DomainScope::Regular => DomainFinding::Unknown,
    }
}

}
