#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// 0 rejects, 1 admits a support or catalog module. Formal owners require
// suffix validation (2 for X_ zones, 3 for a controlled domain).
pub fn classify(lean: bool, auxiliary: bool, segments: &[bool], formal: bool,
    special: bool) -> (kind: u32)
    ensures
        kind <= 3,
        (kind == 1) == (lean && !formal && auxiliary && segments@.len() > 0
            && forall|j: int| 0 <= j < segments@.len() ==> #[trigger] segments@[j]),
        (kind == 2) == (lean && formal && special),
        (kind == 3) == (lean && formal && !special),
{
    if !lean { return 0; }
    if formal { return if special { 2 } else { 3 }; }
    if !auxiliary || segments.is_empty() { return 0; }
    let mut i = 0;
    while i < segments.len()
        invariant i <= segments.len(), lean, !formal, auxiliary, !segments.is_empty(),
            forall|j: int| 0 <= j < i ==> #[trigger] segments@[j],
        decreases segments.len() - i,
    {
        if !segments[i] { return 0; }
        i += 1;
    }
    1
}

// Inputs 0/1/2 mean unobserved, rejected, accepted. Steps 2 and 3 request
// the owner check and the controlled-domain check, respectively.
pub fn step(kind: u32, owner: u32, domain: u32) -> (next: u32)
    requires kind <= 3, owner <= 2, domain <= 2,
    ensures
        next <= 3,
        (next == 1) == (kind == 1 || (owner == 2 && (kind == 2 || (kind == 3 && domain == 2)))),
        (next == 2) == (kind >= 2 && owner == 0),
        (next == 3) == (kind == 3 && owner == 2 && domain == 0),
{
    if kind <= 1 { kind }
    else if owner == 0 { 2 }
    else if owner == 1 { 0 }
    else if kind == 2 { 1 }
    else if domain == 0 { 3 }
    else if domain == 2 { 1 }
    else { 0 }
}

}
