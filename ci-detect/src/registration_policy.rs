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

// Lake package selection and one-shot interface projection for SL-001.
pub fn target(selected_root: bool, selected_glob: bool, executable: bool) -> (hit: bool)
    ensures hit == (selected_root || (!executable && selected_glob)),
{
    selected_root || (!executable && selected_glob)
}

pub fn implementation_edge(implementation: bool, inspector: bool) -> (hit: bool)
    ensures hit == (implementation || inspector),
{
    implementation || inspector
}

pub fn request_interface(available: bool, interface: bool, resolved: bool) -> (read: bool)
    ensures read == (available && interface && !resolved),
{
    available && interface && !resolved
}

pub fn project_interface(profile: bool, lake: bool, pin: bool, source: bool, listed: bool) -> (read: bool)
    ensures read == (profile && lake && !pin && !source && !listed),
{
    profile && lake && !pin && !source && !listed
}

pub fn package_kind(path: bool, git: bool, protected: bool) -> (accepted: bool)
    ensures accepted == (path || (protected && git)),
{
    path || (protected && git)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interface { Original, Local, Snapshot }

pub fn interface(protected: bool, matched: bool, root_manifest: bool, inspector: bool) -> (route: Interface)
    ensures
        (route == Interface::Snapshot) == (matched && root_manifest && inspector),
        (route == Interface::Local) == (!protected && !(matched && root_manifest && inspector)),
        (route == Interface::Original) == (protected && !(matched && root_manifest && inspector)),
{
    if matched && root_manifest && inspector { Interface::Snapshot }
    else if protected { Interface::Original }
    else { Interface::Local }
}

pub fn historical_reader(git: bool, predecessor: bool) -> (verify: bool)
    ensures verify == (git && predecessor),
{
    git && predecessor
}

}
