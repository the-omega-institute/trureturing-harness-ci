#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// SL-003 admission limit from StrataLint.Engine/Rules/RepositoryRules.Structure.cs.
pub const DIRECTORY_FILE_LIMIT: usize = 96;

pub enum Eligibility {
    Uninstantiated,
    BadGenerality,
    Eligible,
}

pub fn eligibility(d5: bool, generality_allowed: bool) -> (result: Eligibility)
    ensures
        (result is Uninstantiated) == !d5,
        (result is BadGenerality) == (d5 && !generality_allowed),
        (result is Eligible) == (d5 && generality_allowed),
{
    if !d5 { Eligibility::Uninstantiated }
    else if !generality_allowed { Eligibility::BadGenerality }
    else { Eligibility::Eligible }
}

pub enum Preflight {
    Skip,
    Worktree,
    WorktreeAndArchive,
}

pub fn preflight(formal_or_blueprint: bool, has_pin: bool) -> (result: Preflight)
    ensures
        (result is Skip) == !formal_or_blueprint,
        (result is Worktree) == (formal_or_blueprint && !has_pin),
        (result is WorktreeAndArchive) == (formal_or_blueprint && has_pin),
{
    if !formal_or_blueprint { Preflight::Skip }
    else if has_pin { Preflight::WorktreeAndArchive }
    else { Preflight::Worktree }
}

pub fn canonical_inverse(gid: &[u8], inverse: &[u8]) -> (valid: bool)
    ensures valid == (gid@ == inverse@),
{
    if gid.len() != inverse.len() { return false; }
    let mut i = 0;
    while i < gid.len()
        invariant
            gid.len() == inverse.len(),
            i <= gid.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] gid@[j] == inverse@[j],
        decreases gid.len() - i,
    {
        if gid[i] != inverse[i] { return false; }
        i += 1;
    }
    assert(gid@ =~= inverse@);
    true
}

// Each side projects one structural file. The generated Blueprint Markdown takes no slot.
pub fn has_room(current: usize, output_present: bool) -> (allowed: bool)
    ensures allowed == (current as int + (if output_present { 0int } else { 1int })
        <= DIRECTORY_FILE_LIMIT as int),
{
    if output_present { current <= DIRECTORY_FILE_LIMIT }
    else { current < DIRECTORY_FILE_LIMIT }
}
}
