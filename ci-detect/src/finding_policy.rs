#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn keep(mode: u32, kind: u32) -> (selected: bool)
    requires mode <= 1,
    ensures selected == (mode == 0 || kind == 2),
{
    mode == 0 || kind == 2
}

// Indices refer to the original enumeration, including paths skipped by Where.
pub fn select(mode: u32, kinds: &[u32]) -> (indices: Vec<i32>)
    requires mode <= 1, kinds.len() <= i32::MAX,
    ensures
        indices.len() <= kinds.len(),
        forall|j: int| 0 <= j < indices.len() ==> 0 <= #[trigger] indices@[j] < kinds.len(),
        forall|j: int| 1 <= j < indices.len() ==> indices@[j - 1] < #[trigger] indices@[j],
        forall|k: int| 0 <= k < kinds.len() ==> (#[trigger] indices@.contains(k as i32)
            == (mode == 0 || kinds@[k] == 2)),
{
    let mut indices: Vec<i32> = Vec::new();
    let mut i = 0usize;
    while i < kinds.len()
        invariant
            i <= kinds.len() <= i32::MAX, mode <= 1, indices.len() <= i,
            forall|j: int| 0 <= j < indices.len() ==> 0 <= #[trigger] indices@[j] < i,
            forall|j: int| 1 <= j < indices.len() ==> indices@[j - 1] < #[trigger] indices@[j],
            forall|k: int| 0 <= k < i ==> (#[trigger] indices@.contains(k as i32)
                == (mode == 0 || kinds@[k] == 2)),
        decreases kinds.len() - i,
    {
        let ghost prior = indices@;
        assert(!prior.contains(i as i32));
        if keep(mode, kinds[i]) {
            indices.push(i as i32);
            assert forall|k: int| 0 <= k <= i implies (#[trigger] indices@.contains(k as i32)
                == (mode == 0 || kinds@[k] == 2)) by {
                assert(prior.contains(k as i32) == (k < i && (mode == 0 || kinds@[k] == 2)));
                if k == i {
                    assert(indices@[prior.len() as int] == k);
                } else if prior.contains(k as i32) {
                    let j = choose|j: int| 0 <= j < prior.len() && prior[j] == k as i32;
                    assert(indices@[j] == k);
                } else if indices@.contains(k as i32) {
                    let j = choose|j: int| 0 <= j < indices.len() && indices@[j] == k as i32;
                    assert(prior[j] == k);
                }
            }
        }
        i += 1;
    }
    indices
}

pub open spec fn first_less(a: Seq<u16>, b: Seq<u16>, i: int) -> bool {
    0 <= i <= a.len() && i < b.len()
        && (forall|j: int| 0 <= j < i ==> #[trigger] a[j] == b[j])
        && (i == a.len() || a[i] < b[i])
}

pub open spec fn before(a: Seq<u16>, b: Seq<u16>) -> bool {
    exists|i: int| #[trigger] first_less(a, b, i)
}

// StringComparer.Ordinal compares unsigned code units, including unpaired surrogates.
pub fn ordinal(a: &[u16], b: &[u16]) -> (order: i32)
    ensures
        (order == -1) == before(a@, b@),
        (order == 0) == (a@ == b@),
        (order == 1) == before(b@, a@),
        -1 <= order <= 1,
{
    let mut i = 0usize;
    while i < a.len() && i < b.len()
        invariant i <= a.len(), i <= b.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    {
        if a[i] < b[i] {
            assert(first_less(a@, b@, i as int));
            return -1;
        }
        if a[i] > b[i] {
            assert(first_less(b@, a@, i as int));
            return 1;
        }
        i += 1;
    }
    if a.len() < b.len() {
        assert(first_less(a@, b@, i as int));
        -1
    }
    else if a.len() > b.len() {
        assert(first_less(b@, a@, i as int));
        1
    }
    else {
        assert(a@ =~= b@);
        0
    }
}

}
