#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// 1 is a direct supporting file, 2 a direct project, 3 a definition source.
pub fn classify(direct: bool, support: bool, project_suffix: bool, stem: bool,
    definition: bool, round_trip: bool) -> (kind: u32)
    ensures
        kind <= 3,
        (kind == 3) == (definition && round_trip),
        (kind == 2) == (!(definition && round_trip) && direct && project_suffix && stem),
        (kind == 1) == (!(definition && round_trip) && direct && !(project_suffix && stem) && support),
{
    if definition && round_trip { 3 }
    else if direct && project_suffix && stem { 2 }
    else if direct && support { 1 }
    else { 0 }
}

// 0 finishes silently, 1 asks for the next predicate result, 2 reports all
// but the first project. Never evaluate scope for a singleton or after a hit.
pub fn composition(count: usize, inspected: usize, hit: bool) -> (step: u32)
    requires inspected <= count, hit ==> inspected > 0,
    ensures
        step <= 2,
        (step == 0) == (count <= 1 || (!hit && inspected == count)),
        (step == 1) == (count > 1 && !hit && inspected < count),
        (step == 2) == (count > 1 && hit),
{
    if count <= 1 { 0 }
    else if hit { 2 }
    else if inspected < count { 1 }
    else { 0 }
}

}
