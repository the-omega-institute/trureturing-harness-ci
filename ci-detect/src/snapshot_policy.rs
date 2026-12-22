#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// The order is observable for missing files, links and directories.
pub fn current(link: bool, directory: bool, exists: bool, irregular: bool, executable: bool)
    -> (kind: u32)
    ensures
        (kind == 0) == link,
        (kind == 1) == (!link && directory),
        (kind == 2) == (!link && !directory && !exists),
        (kind == 3) == (!link && !directory && exists && irregular),
        (kind == 4) == (!link && !directory && exists && !irregular && !executable),
        (kind == 5) == (!link && !directory && exists && !irregular && executable),
        kind <= 5,
{
    if link { 0 } else if directory { 1 } else if !exists { 2 }
    else if irregular { 3 } else if executable { 5 } else { 4 }
}

pub fn read(included: bool, contents: bool, digest: bool) -> (action: u32)
    ensures
        (action == 0) == (!included || (!contents && !digest)),
        (action == 1) == (included && contents && !digest),
        (action == 2) == (included && !contents && digest),
        (action == 3) == (included && contents && digest),
        action <= 3,
{
    if !included { 0 } else if contents { if digest { 3 } else { 1 } }
    else if digest { 2 } else { 0 }
}

pub fn retain(visitor: bool, link: bool, document: bool) -> (keep: bool)
    ensures keep == (!visitor || link || document),
{
    !visitor || link || document
}

// Object bodies can be shared, but retention belongs to the individual path.
pub fn protected(retained: bool, oid_units: u32) -> (action: u32)
    ensures
        (action == 1 || action == 3) == retained,
        (action >= 2) == (oid_units == 40),
        action <= 3,
{
    let prefix: u32 = if oid_units == 40 { 2 } else { 0 };
    if retained { prefix + 1 } else { prefix }
}

// Each representative carries its tree index, exact UTF-8 ID and body requirement.
pub open spec fn request_prefix(ids: Seq<(usize, &[u8], bool)>, n: nat) -> Seq<u8>
    decreases n
{
    if n == 0 { Seq::empty() }
    else { (request_prefix(ids, (n - 1) as nat) + ids[n - 1].1@).push(10) }
}

pub open spec fn retained_prefix(ids: Seq<(usize, &[u8], bool)>, n: nat) -> Seq<usize>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let previous = retained_prefix(ids, (n - 1) as nat);
        if ids[n - 1].2 { previous.push(ids[n - 1].0) } else { previous }
    }
}

pub fn batch(ids: &[(usize, &[u8], bool)]) -> (result: (Vec<u8>, Vec<usize>))
    ensures
        result.0@ == request_prefix(ids@, ids.len() as nat),
        result.1@ == retained_prefix(ids@, ids.len() as nat),
        (result.0.len() == 0) == (ids.len() == 0),
{
    let mut bytes: Vec<u8> = Vec::new();
    let mut retained: Vec<usize> = Vec::new();
    let mut i = 0usize;
    while i < ids.len()
        invariant
            i <= ids.len(), bytes.len() >= i,
            bytes@ == request_prefix(ids@, i as nat),
            retained@ == retained_prefix(ids@, i as nat),
        decreases ids.len() - i,
    {
        let (index, id, keep) = ids[i];
        bytes.extend_from_slice(id);
        bytes.push(10);
        if keep { retained.push(index); }
        proof {
            reveal_with_fuel(request_prefix, 2);
            reveal_with_fuel(retained_prefix, 2);
        }
        i += 1;
    }
    (bytes, retained)
}

// The adapter supplies the first tree index for each OID and path membership.
#[derive(Clone, Copy)]
pub struct PathFacts {
    pub first: usize,
    pub retained: bool,
    pub units: u32,
    pub link: bool,
}

#[derive(Clone, Copy)]
#[cfg_attr(not(verus_keep_ghost), derive(serde::Serialize))]
#[cfg_attr(not(verus_keep_ghost), serde(rename_all = "PascalCase"))]
pub struct Delivery {
    pub body: Option<usize>,
    pub sha1: bool,
    pub digest: Option<usize>,
    pub target: Option<usize>,
}

pub open spec fn maps(f: PathFacts, d: Delivery, hashing: bool) -> bool {
    &&& d.body == (if f.retained { Some(f.first) } else { None })
    &&& d.sha1 == (f.units == 40)
    &&& d.digest == (if hashing { Some(f.first) } else { None })
    &&& d.target == (if f.link { Some(f.first) } else { None })
}

pub fn deliveries(facts: &[PathFacts], hashing: bool) -> (result: Option<Vec<Delivery>>)
    ensures match result {
        None => exists|j: int| 0 <= j < facts.len() && #[trigger] facts@[j].first > j,
        Some(rows) => rows.len() == facts.len() &&
            (forall|j: int| 0 <= j < facts.len() ==> #[trigger] facts@[j].first <= j) &&
            (forall|j: int| 0 <= j < facts.len() ==> maps(facts@[j], #[trigger] rows@[j], hashing)),
    },
{
    let mut rows: Vec<Delivery> = Vec::new();
    let mut i = 0usize;
    while i < facts.len()
        invariant
            i <= facts.len(), rows.len() == i,
            forall|j: int| 0 <= j < i ==> #[trigger] facts@[j].first <= j,
            forall|j: int| 0 <= j < i ==> maps(facts@[j], #[trigger] rows@[j], hashing),
        decreases facts.len() - i,
    {
        let f = facts[i];
        if f.first > i { return None; }
        let action = protected(f.retained, f.units);
        rows.push(Delivery {
            body: if action == 1 || action == 3 { Some(f.first) } else { None },
            sha1: action >= 2,
            digest: if hashing { Some(f.first) } else { None },
            target: if f.link { Some(f.first) } else { None },
        });
        assert(maps(f, rows@[i as int], hashing));
        i += 1;
    }
    Some(rows)
}

}
