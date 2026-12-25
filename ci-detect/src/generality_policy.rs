#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// GeneralSource must reject a non-formal path before asking for the body.
pub fn formal(path: &[u16], root: &[u16], suffix: &[u16]) -> (read: bool)
    ensures read == (super::bootstrap::occurs(path@, root@, false, 0)
        && super::bootstrap::occurs(path@, suffix@, false, path.len() - suffix.len())),
{
    super::bootstrap::matches(path, root, 1, false)
        && super::bootstrap::matches(path, suffix, 2, false)
}

// The shared parser returns the single UTF-16 header code, or zero on failure.
pub fn general(kind: u16) -> (source: bool)
    ensures source == (kind == 71),
{
    kind == 71
}

pub fn forbidden(kind: u16) -> (report: bool)
    ensures report == (kind == 73 || kind == 69),
{
    kind == 73 || kind == 69
}

// D5. imports use raw ordinal substitution, even for empty components.
pub open spec fn d5(name: Seq<u16>) -> bool {
    name.len() >= 3 && name[0] == 68 && name[1] == 53 && name[2] == 46
}

pub fn import_path(name: &[u16]) -> (result: Option<Vec<u16>>)
    ensures
        result.is_some() == d5(name@),
        match result {
            None => true,
            Some(path) => path.len() == name.len() + 5
                && (forall|i: int| 0 <= i < name.len() ==>
                    #[trigger] path@[i] == (if name@[i] == 46 { 47u16 } else { name@[i] }))
                && path@.skip(name.len() as int) == seq![46u16, 108u16, 101u16, 97u16, 110u16],
        },
{
    if name.len() < 3 || name[0] != 68 || name[1] != 53 || name[2] != 46 {
        return None;
    }
    let mut path = Vec::new();
    let mut i = 0usize;
    while i < name.len()
        invariant
            path.len() == i <= name.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] path@[j]
                == (if name@[j] == 46 { 47u16 } else { name@[j] }),
        decreases name.len() - i,
    {
        path.push(if name[i] == 46 { 47u16 } else { name[i] });
        i += 1;
    }
    path.push(46);
    path.push(108);
    path.push(101);
    path.push(97);
    path.push(110);
    assert(path@.skip(name.len() as int) =~= seq![46u16, 108u16, 101u16, 97u16, 110u16]);
    Some(path)
}

// Stack<T>(imports) and each subsequent expansion push in enumeration
// order, placing the last child above the previously pending targets.
pub fn push_imports<'a>(stack: &mut Vec<&'a [u16]>, children: &'a [Vec<u16>])
    ensures
        stack.len() == old(stack).len() + children.len(),
        forall|i: int| 0 <= i < old(stack).len() ==> #[trigger] stack@[i] == old(stack)@[i],
        forall|i: int| 0 <= i < children.len() ==>
            (#[trigger] stack@[old(stack).len() + i])@ == children@[i]@,
{
    let mut i = 0usize;
    while i < children.len()
        invariant
            i <= children.len(), stack.len() == old(stack).len() + i,
            forall|j: int| 0 <= j < old(stack).len() ==> #[trigger] stack@[j] == old(stack)@[j],
            forall|j: int| 0 <= j < i ==>
                (#[trigger] stack@[old(stack).len() + j])@ == children@[j]@,
        decreases children.len() - i,
    {
        stack.push(children[i].as_slice());
        i += 1;
    }
}

}
