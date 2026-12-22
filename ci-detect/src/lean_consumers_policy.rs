//! Index the initial modules first. Each later entry in the queue has
//! a producer earlier in the queue, and every visited edge is followed.
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub open spec fn rooted(edges: Seq<Vec<usize>>, seeds: nat, queue: Seq<usize>) -> bool {
    &&& seeds <= queue.len()
    &&& forall|i: int| 0 <= i < queue.len() ==> (#[trigger] queue[i] < edges.len()
        && if i < seeds { queue[i] == i } else {
            exists|parent:int| 0 <= parent < i &&
                (#[trigger] edges[queue[parent] as int]@).contains(queue[i])
        })
}

pub open spec fn covered(edges: Seq<Vec<usize>>, queue: Seq<usize>, done: nat) -> bool {
    forall|i:int, j:int| 0 <= i < done && 0 <= j < edges[queue[i] as int]@.len()
        ==> queue.contains(#[trigger] edges[queue[i] as int]@[j])
}

spec fn aligned(seen: Seq<bool>, queue: Seq<usize>) -> bool {
    &&& queue.no_duplicates()
    &&& forall|k:usize| k < seen.len() ==> (#[trigger] seen[k as int] == queue.contains(k))
}

proof fn append_consumer(edges: Seq<Vec<usize>>, seeds: nat, before: Seq<usize>, parent: int, to:usize)
    requires
        rooted(edges, seeds, before), 0 <= parent < before.len(), to < edges.len(),
        edges[before[parent] as int]@.contains(to),
    ensures rooted(edges, seeds, before.push(to)),
{
    let after = before.push(to);
    assert forall|i:int| 0 <= i < after.len() implies (#[trigger] after[i] < edges.len()
        && if i < seeds { after[i] == i } else {
            exists|p:int| 0 <= p < i && (#[trigger] edges[after[p] as int]@).contains(after[i])
        }) by {
        if seeds <= i {
            let p = if i == before.len() { parent } else {
                choose|k:int| 0 <= k < i && (#[trigger] edges[before[k] as int]@).contains(before[i])
            };
            assert(0 <= p < i);
            assert(after[p] == before[p]);
            assert(edges[after[p] as int]@.contains(after[i]));
        }
    }
}

proof fn subset_size(a: Set<usize>, b: Set<usize>)
    requires a.finite(), b.finite(), a.subset_of(b),
    ensures a.len() <= b.len(),
    decreases a.len(),
{
    if a.len() > 0 {
        let x = a.choose();
        assert(a.contains(x));
        subset_size(a.remove(x), b.remove(x));
    }
}

proof fn pushed(s: Seq<usize>, x: usize)
    ensures forall|k:usize| #[trigger] s.push(x).contains(k) == (s.contains(k) || k == x),
{
    assert forall|k:usize| #[trigger] s.push(x).contains(k) == (s.contains(k) || k == x) by {
        if s.contains(k) {
            let j = choose|j:int| 0 <= j < s.len() && s[j] == k;
            assert(s.push(x)[j] == k);
        } else if k == x { assert(s.push(x)[s.len() as int] == x); }
        else if s.push(x).contains(k) {
            let j = choose|j:int| 0 <= j < s.push(x).len() && s.push(x)[j] == k;
            assert(s[j] == k);
        }
    }
}

proof fn bound(order: Seq<usize>, n: usize)
    requires order.no_duplicates(), forall|i:int| 0 <= i < order.len() ==> #[trigger] order[i] < n,
    ensures order.len() <= n,
{
    let ids = Seq::new(n as nat, |i:int| i as usize);
    assert(ids.no_duplicates());
    ids.unique_seq_to_set();
    order.unique_seq_to_set();
    assert forall|x:usize| order.to_set().contains(x) implies ids.to_set().contains(x) by {
        let i = choose|i:int| 0 <= i < order.len() && order[i] == x;
        assert(ids[x as int] == x);
    }
    subset_size(order.to_set(),ids.to_set());
}

pub fn propagate(edges: &[Vec<usize>], seeds: usize) -> (order: Vec<usize>)
    requires seeds <= edges.len(),
        forall|i:int,j:int| 0 <= i < edges.len() && 0 <= j < edges@[i]@.len()
            ==> #[trigger] edges@[i]@[j] < edges.len(),
    ensures
        order@.no_duplicates(),
        rooted(edges@, seeds as nat, order@),
        covered(edges@, order@, order@.len()),
{
    let mut seen: Vec<bool> = Vec::new();
    let mut order = Vec::new();
    while seen.len() < edges.len()
        invariant
            seen.len() <= edges.len(), seeds <= edges.len(),
            order.len() == if seen.len() < seeds { seen.len() } else { seeds },
            forall|j:int| 0 <= j < order.len() ==> #[trigger] order@[j] == j,
            forall|j:int| 0 <= j < seen.len() ==> #[trigger] seen@[j] == (j < seeds),
        decreases edges.len() - seen.len(),
    {
        let id = seen.len();
        let seed = id < seeds;
        if seed { order.push(id); }
        seen.push(seed);
    }
    assert forall|k:usize| k < seen.len() implies (#[trigger] seen@[k as int] == order@.contains(k)) by {
        if k < seeds { assert(order@[k as int] == k); }
    }
    let mut cursor = 0usize;
    while cursor < order.len()
        invariant
            cursor <= order.len(), order.len() <= edges.len(), seen.len() == edges.len(),
            forall|i:int,j:int| 0 <= i < edges.len() && 0 <= j < edges@[i]@.len()
                ==> #[trigger] edges@[i]@[j] < edges.len(),
            rooted(edges@, seeds as nat, order@), aligned(seen@, order@),
            covered(edges@, order@, cursor as nat),
        decreases edges.len() - cursor,
    {
        let from = order[cursor];
        let row = &edges[from];
        let mut j = 0usize;
        while j < row.len()
            invariant
                j <= row.len(), cursor < order.len(), order.len() <= edges.len(),
                seen.len() == edges.len(), from == order@[cursor as int], from < edges.len(),
                row@ == edges@[from as int]@,
                forall|i:int| 0 <= i < row.len() ==> #[trigger] row@[i] < edges.len(),
                rooted(edges@, seeds as nat, order@), aligned(seen@, order@),
                covered(edges@, order@, cursor as nat),
                forall|k:int| 0 <= k < j ==> order@.contains(#[trigger] row@[k]),
            decreases row.len() - j,
        {
            let to = row[j];
            if !seen[to] {
                let ghost before = order@;
                seen[to] = true;
                order.push(to);
                assert(before.push(to).no_duplicates());
                proof {
                    pushed(before, to);
                    assert(row@.contains(to));
                    append_consumer(edges@, seeds as nat, before, cursor as int, to);
                    bound(order@, edges.len());
                }
                assert forall|i:int, k:int| 0 <= i < cursor && 0 <= k < edges@[order@[i] as int]@.len()
                    implies order@.contains(#[trigger] edges@[order@[i] as int]@[k]) by {
                    assert(order@[i] == before[i]);
                    assert(before.contains(edges@[before[i] as int]@[k]));
                }
                assert forall|x:usize| x < seen.len() implies (#[trigger] seen@[x as int] == order@.contains(x)) by {
                    assert(order@.contains(x) == (before.contains(x) || to == x));
                }
                assert(aligned(seen@, order@));
            }
            assert(order@.contains(row@[j as int]));
            j += 1;
        }
        cursor += 1;
    }
    order
}

}
