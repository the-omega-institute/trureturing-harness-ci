#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// D5/X_Frontier/Hearts.lean, D5/X_Frontier/HeartsAuthorizations.md,
// Golden/Frozen/state/ (the last slash is part of the ordinal prefix).
pub(crate) const HEARTS: [u16; 25] = [68u16, 53, 47, 88, 95, 70, 114, 111, 110, 116, 105, 101, 114, 47, 72, 101, 97, 114, 116, 115, 46, 108, 101, 97, 110];
pub(crate) const AUTHORIZATION: [u16; 37] = [68u16, 53, 47, 88, 95, 70, 114, 111, 110, 116, 105, 101, 114, 47, 72, 101, 97, 114, 116, 115, 65, 117, 116, 104, 111, 114, 105, 122, 97, 116, 105, 111, 110, 115, 46, 109, 100];
pub(crate) const ROOT: [u16; 20] = [71u16, 111, 108, 100, 101, 110, 47, 70, 114, 111, 122, 101, 110, 47, 115, 116, 97, 116, 101, 47];

pub(crate) open spec fn frozen(path: Seq<u16>) -> bool {
    super::bootstrap::occurs(path, ROOT@, false, 0)
}

pub(crate) open spec fn direct(path: Seq<u16>) -> bool {
    path == HEARTS@ || path == AUTHORIZATION@ || frozen(path)
        || (super::bootstrap::occurs(path, seq![68u16, 53, 47], false, 0)
            && super::bootstrap::occurs(path, seq![46u16, 108, 101, 97, 110], false, path.len() - 5))
}

pub(crate) fn under_frozen_root(path: &[u16]) -> (hit: bool)
    ensures hit == frozen(path@),
{
    super::bootstrap::matches(path, &ROOT, 1, false)
}

pub(crate) fn scoped(path: &[u16]) -> (hit: bool)
    ensures hit == (path@ == HEARTS@ || frozen(path@)),
{
    super::finding::ordinal(path, &HEARTS) == 0
        || under_frozen_root(path)
}

// Request the original producer predicate only after exhausting Changes.Paths.
pub(crate) fn needs_producer(paths: &[&[u16]]) -> (probe: bool)
    ensures probe == (forall|j: int| 0 <= j < paths.len() ==> !direct(#[trigger] paths@[j]@)),
{
    let mut i = 0usize;
    while i < paths.len()
        invariant
            i <= paths.len(),
            forall|j: int| 0 <= j < i ==> !direct(#[trigger] paths@[j]@),
        decreases paths.len() - i,
    {
        let path = paths[i];
        if super::finding::ordinal(path, &HEARTS) == 0
            || super::finding::ordinal(path, &AUTHORIZATION) == 0
            || under_frozen_root(path)
            || super::generality::formal(path, &[68u16, 53, 47], &[46u16, 108, 101, 97, 110]) {
            assert(direct(paths@[i as int]@));
            return false;
        }
        i += 1;
    }
    true
}

// RawChangeKind is an open i32. Only Modified and Deleted block.
pub(crate) open spec fn selected(path: Seq<u16>, kind: Option<i32>) -> bool {
    match kind {
        Some(k) => path == HEARTS@ && (k == 1 || k == 2),
        None => frozen(path),
    }
}

pub(crate) open spec fn prefix(paths: Seq<&[u16]>, kinds: Option<&[i32]>, n: nat) -> Seq<i32>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let prior = prefix(paths, kinds, (n - 1) as nat);
        let k = match kinds { Some(ks) => Some(ks@[n - 1]), None => None };
        if selected(paths[n - 1]@, k) { prior.push((n - 1) as i32) } else { prior }
    }
}

// First select the Hearts findings in entry order. Only the second pass
// selects frozen keys, independent of their change kind, for ordinal sorting.
pub(crate) fn indices(paths: &[&[u16]], kinds: Option<&[i32]>) -> (rows: Vec<i32>)
    requires
        paths.len() <= i32::MAX,
        match kinds { Some(ks) => ks.len() == paths.len(), None => true },
    ensures
        rows@ == prefix(paths@, kinds, paths@.len()),
        forall|j: int| 0 <= j < rows.len() ==> 0 <= #[trigger] rows@[j] < paths.len(),
{
    let mut rows = Vec::new();
    let mut i = 0usize;
    while i < paths.len()
        invariant
            i <= paths.len() <= i32::MAX,
            match kinds { Some(ks) => ks.len() == paths.len(), None => true },
            rows@ == prefix(paths@, kinds, i as nat),
            forall|j: int| 0 <= j < rows.len() ==> 0 <= #[trigger] rows@[j] < i,
        decreases paths.len() - i,
    {
        let path = paths[i];
        let take = match kinds {
            Some(ks) => super::finding::ordinal(path, &HEARTS) == 0 && (ks[i] == 1 || ks[i] == 2),
            None => under_frozen_root(path),
        };
        if take { rows.push(i as i32); }
        proof { reveal_with_fuel(prefix, 2); }
        i += 1;
    }
    rows
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step { Producer, Block, Current, Baseline, Observe, Done }

// None means the typed reader has no usable record. Only a successful
// candidate read may request a baseline, and only unequal IDs are observed.
pub(crate) fn after_current(current: Option<&[u16]>) -> (step: Step)
    ensures
        (step == Step::Baseline) == current.is_some(),
        (step == Step::Done) == current.is_none(),
{
    if current.is_some() { Step::Baseline } else { Step::Done }
}

pub(crate) fn after_baseline(current: &[u16], baseline: Option<&[u16]>) -> (step: Step)
    ensures
        (step == Step::Observe) == match baseline { Some(old) => old@ != current@, None => false },
        step == Step::Done || step == Step::Observe,
{
    match baseline {
        Some(old) if super::finding::ordinal(old, current) != 0 => Step::Observe,
        _ => Step::Done,
    }
}

}
