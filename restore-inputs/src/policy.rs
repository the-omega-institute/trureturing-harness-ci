//! Production decisions over authenticated bytes and parsed solution/tree records.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn equal(a: &[u8], b: &[u8]) -> (ok: bool)
    ensures ok == (a@ == b@),
{
    if a.len() != b.len() { return false; }
    let mut i = 0;
    while i < a.len()
        invariant
            i <= a.len(), a.len() == b.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    {
        if a[i] != b[i] { return false; }
        i += 1;
    }
    assert(a@ =~= b@);
    true
}

pub fn mode(kind: &str, git_mode: &str, path: &str) -> (out: Option<u32>)
    ensures
        (out == Some(0o644u32)) == (kind@ == "blob"@ && path@ != "tools/LICENSE"@ && git_mode@ == "100644"@),
        (out == Some(0o755u32)) == (kind@ == "blob"@ && path@ != "tools/LICENSE"@ && git_mode@ == "100755"@),
        out.is_none() == (kind@ != "blob"@ || path@ == "tools/LICENSE"@
            || (git_mode@ != "100644"@ && git_mode@ != "100755"@)),
{
    proof {
        reveal_strlit("100644");
        reveal_strlit("100755");
        assert("100644"@[3] != "100755"@[3]);
    }
    if kind != "blob" || path == "tools/LICENSE" { return None; }
    if git_mode == "100644" { Some(0o644) }
    else if git_mode == "100755" { Some(0o755) }
    else { None }
}

/// Check each component after normalizing the solution's separators.
pub fn component(name: &[u8]) -> (ok: bool)
    ensures ok == (name.len() != 0 && name@ != b"."@ && name@ != b".."@
        && forall|i: int| 0 <= i < name.len() ==>
           #[trigger] name@[i] != 0 && name@[i] != b':'),
{
    if name.is_empty() || equal(name, b".") || equal(name, b"..") { return false; }
    let mut i = 0;
    while i < name.len()
        invariant i <= name.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] name@[j] != 0 && name@[j] != b':',
        decreases name.len() - i,
    {
        if name[i] == 0 || name[i] == b':' { return false; }
        i += 1;
    }
    true
}

#[derive(Debug, PartialEq, Eq)]
pub enum Selection<T> {
    Folder,
    Unsupported,
    Duplicate,
    Missing,
    Pair(T, T),
}

/// Return the actual project and sibling lock together, or neither.
pub fn project<T>(
    folder: bool, supported: bool, duplicate: bool, file: Option<T>, lock: Option<T>,
) -> (out: Selection<T>)
    ensures
        (out == Selection::<T>::Folder) == folder,
        (out == Selection::<T>::Unsupported) == (!folder && !supported),
        (out == Selection::<T>::Duplicate) == (!folder && supported && duplicate),
        (out == Selection::<T>::Missing) ==
            (!folder && supported && !duplicate && (file.is_none() || lock.is_none())),
        match out {
            Selection::Pair(p, l) => !folder && supported && !duplicate
                && file == Some(p) && lock == Some(l),
            _ => folder || !supported || duplicate || file.is_none() || lock.is_none(),
        },
{
    if folder { return Selection::Folder; }
    if !supported { return Selection::Unsupported; }
    if duplicate { return Selection::Duplicate; }
    match (file, lock) {
        (Some(p), Some(l)) => Selection::Pair(p, l),
        _ => Selection::Missing,
    }
}

pub fn complete(projects: usize, members: usize) -> (ok: bool)
    ensures ok == (projects == 52 && members == 107),
{
    projects == 52 && members == 107
}

}
