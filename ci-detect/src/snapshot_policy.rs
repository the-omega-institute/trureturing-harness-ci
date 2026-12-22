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

}
