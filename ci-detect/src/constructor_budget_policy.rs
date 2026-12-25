#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// SL-026 uses the same lexical source suffix as SL-025. Keep the snapshot
// index of every source, without sorting or pairing it with Markdown.
pub fn sources(paths: &[&[u16]], root: &[u16], markdown: &[u16], source: &[u16])
    -> (rows: Vec<i32>)
    requires
        paths.len() <= i32::MAX,
        markdown.len() > 0, source.len() > 0,
        markdown@.last() != source@.last(),
    ensures
        forall|j: int| 0 <= j < rows.len() ==> 0 <= #[trigger] rows@[j] < paths.len(),
        forall|j: int| 1 <= j < rows.len() ==> rows@[j - 1] < #[trigger] rows@[j],
        forall|i: int| 0 <= i < paths.len() ==> (#[trigger] rows@.contains(i as i32) ==
            (super::bootstrap::occurs(paths@[i]@, root@, false, 0)
                && super::bootstrap::occurs(paths@[i]@, source@, false, paths@[i]@.len() - source.len()))),
{
    let mut kinds: Vec<u32> = Vec::new();
    let mut i = 0usize;
    while i < paths.len()
        invariant
            i <= paths.len(), kinds.len() == i,
            markdown.len() > 0, source.len() > 0, markdown@.last() != source@.last(),
            forall|j: int| 0 <= j < i ==> ((#[trigger] kinds@[j] == 2) ==
                (super::bootstrap::occurs(paths@[j]@, root@, false, 0)
                    && super::bootstrap::occurs(paths@[j]@, source@, false, paths@[j]@.len() - source.len()))),
        decreases paths.len() - i,
    {
        let path = paths[i];
        let kind = super::blueprint::stem_kind(path, root, markdown, source);
        proof {
            if super::bootstrap::occurs(path@, source@, false, path.len() - source.len())
                && super::bootstrap::occurs(path@, markdown@, false, path.len() - markdown.len()) {
                assert(path@.last() == source@[source.len() - 1]);
                assert(path@.last() == markdown@[markdown.len() - 1]);
            }
        }
        kinds.push(kind as u32);
        i += 1;
    }
    super::finding::select(1, &kinds)
}

// Each positive count yields one finding with the original count, in
// ScribeLegacyConstructor order. Counts never carry between files.
pub open spec fn positive_prefix(counts: Seq<i32>, n: nat) -> Seq<(usize, i32)>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let prior = positive_prefix(counts, (n - 1) as nat);
        if counts[n - 1] > 0 { prior.push(((n - 1) as usize, counts[n - 1])) }
        else { prior }
    }
}

pub fn violations(counts: &[i32]) -> (rows: Vec<(usize, i32)>)
    ensures rows@ == positive_prefix(counts@, counts.len() as nat),
{
    let mut rows = Vec::new();
    let mut i = 0usize;
    while i < counts.len()
        invariant i <= counts.len(), rows@ == positive_prefix(counts@, i as nat),
        decreases counts.len() - i,
    {
        if counts[i] > 0 { rows.push((i, counts[i])); }
        proof { reveal_with_fuel(positive_prefix, 2); }
        i += 1;
    }
    rows
}

}
