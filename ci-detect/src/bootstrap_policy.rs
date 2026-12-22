#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Only ASCII literals are registered for OrdinalIgnoreCase. Other UTF-16
// units in the path remain distinct from every ASCII letter.
pub open spec fn folded(c: u16, ignore: bool) -> int {
    if ignore && 65 <= c <= 90 { c + 32 } else { c as int }
}

fn fold(c: u16, ignore: bool) -> (out: u16)
    ensures out == folded(c, ignore),
{
    if ignore && 65 <= c && c <= 90 { c + 32 } else { c }
}

pub open spec fn occurs(path: Seq<u16>, pattern: Seq<u16>, ignore: bool, start: int) -> bool {
    0 <= start && start + pattern.len() <= path.len()
    && forall|i: int| 0 <= i < pattern.len() ==>
        folded(path[start + i], ignore) == folded(#[trigger] pattern[i], ignore)
}

pub(super) fn matches_at(path: &[u16], pattern: &[u16], ignore: bool, start: usize) -> (hit: bool)
    requires start + pattern.len() <= path.len(),
    ensures hit == occurs(path@, pattern@, ignore, start as int),
{
    let mut i = 0;
    while i < pattern.len()
        invariant
            start + pattern.len() <= path.len(), i <= pattern.len(),
            forall|j: int| 0 <= j < i ==>
                folded(path@[start + j], ignore) == folded(#[trigger] pattern@[j], ignore),
        decreases pattern.len() - i,
    {
        if fold(path[start + i], ignore) != fold(pattern[i], ignore) { return false; }
        i += 1;
    }
    true
}

// ProtectionMatchKind in the existing registry, in declaration order.
pub fn matches(path: &[u16], pattern: &[u16], kind: u32, ignore: bool) -> (hit: bool)
    ensures
        kind == 0 ==> (hit == (path.len() == pattern.len() && occurs(path@, pattern@, ignore, 0))),
        kind == 1 ==> (hit == occurs(path@, pattern@, ignore, 0)),
        kind == 2 ==> (hit == occurs(path@, pattern@, ignore, path.len() - pattern.len())),
        kind == 3 ==> (hit == (exists|i: int| #[trigger] occurs(path@, pattern@, ignore, i))),
        kind > 3 ==> !hit,
{
    if pattern.len() > path.len() { return false; }
    let last = path.len() - pattern.len();
    match kind {
        0 => last == 0 && matches_at(path, pattern, ignore, 0),
        1 => matches_at(path, pattern, ignore, 0),
        2 => matches_at(path, pattern, ignore, last),
        3 => {
            let mut start = 0;
            loop
                invariant
                    kind == 3, start <= last, last + pattern.len() == path.len(),
                    forall|i: int| 0 <= i < start ==> !#[trigger] occurs(path@, pattern@, ignore, i),
                decreases last - start,
            {
                if matches_at(path, pattern, ignore, start) { return true; }
                if start == last { return false; }
                start += 1;
            }
        },
        _ => false,
    }
}

}
