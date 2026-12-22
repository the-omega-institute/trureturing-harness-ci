#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub open spec fn under(name: Seq<u16>, root: Seq<u16>) -> bool {
    super::bootstrap::occurs(name, root, false, 0)
        && (name.len() == root.len() || (name.len() > root.len() && name[root.len() as int] == 46))
}

// A root may stand alone. Any suffix must start with an ordinal dot.
pub fn forbidden(name: &[u16], roots: &[&[u16]]) -> (hit: bool)
    ensures hit == (exists|i: int| 0 <= i < roots.len() && under(name@, #[trigger] roots@[i]@)),
{
    let mut i = 0usize;
    while i < roots.len()
        invariant
            i <= roots.len(),
            forall|j: int| 0 <= j < i ==> !under(name@, #[trigger] roots@[j]@),
        decreases roots.len() - i,
    {
        let root = roots[i];
        if super::bootstrap::matches(name, root, 1, false)
            && (name.len() == root.len() || name[root.len()] == 46) {
            assert(under(name@, roots@[i as int]@));
            return true;
        }
        i += 1;
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerStep { Current, Covered, Equal, Inherit, Skip }

// The scoped pass visits each distinct protected edge, including those
// whose owner was already visited. Do not look up bytes for a reported owner.
pub fn scoped_step(probe: OwnerStep, hit: bool) -> (next: OwnerStep)
    ensures
        (next == OwnerStep::Covered) == (probe == OwnerStep::Current && hit),
        (next == OwnerStep::Equal) == (probe == OwnerStep::Covered && !hit),
        (next == OwnerStep::Inherit) == (probe == OwnerStep::Equal && hit),
        next != OwnerStep::Current,
{
    match probe {
        OwnerStep::Current if hit => OwnerStep::Covered,
        OwnerStep::Covered if !hit => OwnerStep::Equal,
        OwnerStep::Equal if hit => OwnerStep::Inherit,
        _ => OwnerStep::Skip,
    }
}

// This later lookup is independent of scoped inheritance. None denotes
// deletion. Every protected owner is observed, even on a strict reduction.
pub fn block_debt(equal: Option<bool>, base: usize, remaining: usize) -> (block: bool)
    ensures block == (equal == Some(false) && remaining >= base),
{
    match equal {
        Some(false) => remaining >= base,
        _ => false,
    }
}

}
