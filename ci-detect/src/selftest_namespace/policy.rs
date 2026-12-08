// SPDX-License-Identifier: Apache-2.0

#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub enum CompileMembership { Owned, Excluded, Uncovered }

pub fn compile_membership(included: bool, excluded: bool) -> (membership: CompileMembership)
    ensures
        (membership is Owned) == (included && !excluded),
        (membership is Excluded) == excluded,
        (membership is Uncovered) == (!included && !excluded),
{
    if excluded {
        CompileMembership::Excluded
    } else if included {
        CompileMembership::Owned
    } else {
        CompileMembership::Uncovered
    }
}

pub fn namespace_conflict(
    roots_agree: bool, previous_global: bool, current_global: bool,
) -> (conflict: bool)
    ensures conflict == (!roots_agree || previous_global != current_global),
{
    !roots_agree || previous_global != current_global
}

pub fn external_owner_matches(
    production: bool, path_matches: bool, assembly_matches: bool, owned_test_matches: bool,
) -> (matches: bool)
    ensures matches == (production && path_matches && assembly_matches && owned_test_matches),
{
    production && path_matches && assembly_matches && owned_test_matches
}

pub enum NamespaceCheck { Accepted, DeclarationCount, WrongNamespace }

pub fn namespace_check(count: usize, global: bool, matches_expected: bool) -> (check: NamespaceCheck)
    ensures
        (check is Accepted) == ((count == 0 && global) || (count == 1 && matches_expected)),
        (check is DeclarationCount) == (count != 1 && !(count == 0 && global)),
        (check is WrongNamespace) == (count == 1 && !matches_expected),
{
    if count == 0 && global {
        NamespaceCheck::Accepted
    } else if count != 1 {
        NamespaceCheck::DeclarationCount
    } else if matches_expected {
        NamespaceCheck::Accepted
    } else {
        NamespaceCheck::WrongNamespace
    }
}

}
