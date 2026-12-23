#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// 0 ordinary, 1 auxiliary only, 2 opaque atom, 3 theory document.
pub fn historical(theory: bool, backfill: bool, atoms: bool, digest: bool) -> (kind: u32)
    ensures
        kind <= 3,
        (kind == 3) == theory,
        (kind >= 2) == (theory || (atoms && digest)),
        (kind != 0) == (theory || backfill || atoms),
{
    if theory { 3 }
    else if atoms && digest { 2 }
    else if backfill || atoms { 1 }
    else { 0 }
}

// Preserve the first error reported by SnapshotDecoder.
pub fn snapshot_body(opaque: bool, utf8: bool, valid_oid: bool) -> (status: u32)
    ensures
        status <= 2,
        (status == 0) == ((opaque || utf8) && valid_oid),
        (status == 1) == (!opaque && !utf8),
        (status == 2) == ((opaque || utf8) && !valid_oid),
{
    if !opaque && !utf8 { 1 }
    else if !valid_oid { 2 }
    else { 0 }
}

// A full historical projection is sorted by ordinal path. A second
// occurrence therefore follows the first body, before any later path.
pub fn projected_body(opaque: bool, utf8: bool, valid_oid: bool, repeated: bool) -> (status: u32)
    ensures
        status <= 3,
        (status == 0) == ((opaque || utf8) && valid_oid && !repeated),
        (status == 1) == (!opaque && !utf8),
        (status == 2) == ((opaque || utf8) && !valid_oid),
        (status == 3) == ((opaque || utf8) && valid_oid && repeated),
{
    let first = snapshot_body(opaque, utf8, valid_oid);
    if first == 0 && repeated { 3 } else { first }
}

// Theory numbers are lexical. D05 is a future coordinate even though D5 is not.
pub fn future_number(number: &[u8]) -> (accepted: bool)
    ensures accepted == (number@.len() > 0
        && !(number@.len() == 1 && number@[0] == 53)
        && forall|i: int| 0 <= i < number@.len() ==> 48 <= #[trigger] number@[i] <= 57),
{
    if number.is_empty() || (number.len() == 1 && number[0] == 53) { return false; }
    let mut i = 0;
    while i < number.len()
        invariant i <= number.len(),
            forall|j: int| 0 <= j < i ==> 48 <= #[trigger] number@[j] <= 57,
        decreases number.len() - i,
    {
        if number[i] < 48 || number[i] > 57 { return false; }
        i += 1;
    }
    true
}

pub fn exempt(fixed: bool, structured: bool, projection: bool, future: bool,
    printed: bool, path_matches: bool, workflow: bool) -> (accepted: bool)
    ensures accepted == (fixed || structured || projection
        || (future && printed && path_matches) || workflow),
{
    fixed || structured || projection || (future && printed && path_matches) || workflow
}

// Called only if the description supplied no explicit failure.
pub fn inferred(formal: bool, evidence: bool, blueprint: bool, camel: bool) -> (reason: u32)
    ensures 1 <= reason <= 3,
        (reason == 1) == (!camel && (formal || evidence)),
        (reason == 2) == ((camel || !(formal || evidence)) && (formal || blueprint)),
{
    if !camel && (formal || evidence) { 1 }
    else if formal || blueprint { 2 }
    else { 3 }
}

pub fn unknown(github: bool, meta: bool, tools: bool) -> (reason: u32)
    ensures 4 <= reason <= 7,
        (reason == 4) == github,
        (reason == 5) == (!github && meta),
        (reason == 6) == (!github && !meta && tools),
{
    if github { 4 } else if meta { 5 } else if tools { 6 } else { 7 }
}

}
