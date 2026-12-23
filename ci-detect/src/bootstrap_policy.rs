#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// SL-022 has three different consumers of the same protected-path predicate.
// Only Collect emits raw paths. Profile validation requires at least one path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection { Any, AllProtected, Collect }

pub enum Action { Reject, Stop(i32), Skip, Emit }

pub fn action(mode: Selection, reply: i32) -> (a: Action)
    ensures
        (a == Action::Reject) == (reply != 0 && reply != 1),
        (a == Action::Stop(1)) == (mode == Selection::Any && reply == 1),
        (a == Action::Stop(0)) == (mode == Selection::AllProtected && reply == 0),
        (a == Action::Emit) == (mode == Selection::Collect && reply == 1),
        (a == Action::Skip) == ((mode != Selection::AllProtected && reply == 0)
            || (mode == Selection::AllProtected && reply == 1)),
        match a { Action::Stop(v) => v == reply, _ => true },
{
    match reply {
        0 => if matches!(mode, Selection::AllProtected) { Action::Stop(0) } else { Action::Skip },
        1 => match mode {
            Selection::Any => Action::Stop(1),
            Selection::Collect => Action::Emit,
            Selection::AllProtected => Action::Skip,
        },
        _ => Action::Reject,
    }
}

// One trace record per raw input, with the optional delivery acknowledgement.
// Neither the match nor the acknowledgement is assumed to succeed.
pub trait ChangedPaths {
    spec fn trace(&self) -> Seq<(i32, i32, Option<i32>)>;

    fn protected(&mut self, index: i32) -> (hit: i32)
        requires index >= 0,
        ensures self.trace() == old(self).trace().push((index, hit, None));

    fn emit(&mut self, index: i32) -> (ack: i32)
        requires
            0 < old(self).trace().len(),
            old(self).trace().last() == (index, 1i32, None::<i32>),
        ensures self.trace() == old(self).trace().drop_last().push((index, 1i32, Some(ack)));
}

pub open spec fn passed(mode: Selection, calls: Seq<(i32, i32, Option<i32>)>) -> bool {
    forall|j: int| 0 <= j < calls.len() ==> {
        let c = #[trigger] calls[j];
        c.0 == j && match mode {
            Selection::Any => c.1 == 0 && c.2.is_none(),
            Selection::AllProtected => c.1 == 1 && c.2.is_none(),
            Selection::Collect => (c.1 == 0 && c.2.is_none()) || (c.1 == 1 && c.2 == Some(1i32)),
        }
    }
}

pub open spec fn sent(calls: Seq<(i32, i32, Option<i32>)>) -> bool {
    exists|j: int| 0 <= j < calls.len() && (#[trigger] calls[j]).2.is_some()
}

pub open spec fn stopped(mode: Selection, last: (i32, i32, Option<i32>), result: i32) -> bool {
    if last.1 != 0 && last.1 != 1 { result == -1 && last.2.is_none() }
    else {
        match mode {
            Selection::Any => result == 1 && last.1 == 1 && last.2.is_none(),
            Selection::AllProtected => result == 0 && last.1 == 0 && last.2.is_none(),
            Selection::Collect => result == -1 && last.1 == 1 && last.2.is_some() && last.2 != Some(1i32),
        }
    }
}

// A reader error is distinct from a miss. Emit must acknowledge each path
// before the next match is requested. No later reply can mask an error.
pub fn select<R: ChangedPaths>(mode: Selection, count: i32, paths: &mut R) -> (result: i32)
    ensures
        -1 <= result <= 1,
        count < 0 ==> result == -1,
        count == 0 ==> result == 0,
        result == 1 ==> count > 0,
        ({
            let calls = paths.trace().skip(old(paths).trace().len() as int);
            if count < 0 { calls.len() == 0 } else {
                (calls.len() == count && passed(mode, calls)
                    && (result == if sent(calls) || (count > 0 && mode == Selection::AllProtected) { 1i32 } else { 0i32 }))
                || (0 < calls.len() <= count && passed(mode, calls.drop_last())
                    && calls.last().0 == calls.len() - 1 && stopped(mode, calls.last(), result))
            }
        }),
{
    let ghost offset = paths.trace().len() as int;
    if count < 0 { return -1; }
    let mut i = 0i32;
    let mut emitted = false;
    while i < count
        invariant
            0 <= i <= count,
            emitted ==> i > 0 && mode == Selection::Collect,
            offset == old(paths).trace().len(),
            paths.trace().len() == offset + i,
            passed(mode, paths.trace().skip(offset)),
            emitted == sent(paths.trace().skip(offset)),
        decreases count - i,
    {
        let ghost before = paths.trace().skip(offset);
        let reply = paths.protected(i);
        assert(paths.trace().last() == (i, reply, None::<i32>));
        assert(paths.trace().skip(offset) =~= before.push((i, reply, None::<i32>)));
        assert(paths.trace().skip(offset).last() == (i, reply, None::<i32>));
        assert(paths.trace().skip(offset).drop_last() =~= before);
        match action(mode, reply) {
            Action::Reject => return -1,
            Action::Stop(value) => return value,
            Action::Skip => {},
            Action::Emit => {
                let ack = paths.emit(i);
                assert(paths.trace().skip(offset) =~= before.push((i, 1i32, Some(ack))));
                assert(paths.trace().skip(offset).last() == (i, 1i32, Some(ack)));
                assert(paths.trace().skip(offset).drop_last() =~= before);
                if ack != 1 { return -1; }
                assert(paths.trace().skip(offset)[i as int].2 == Some(1i32));
                emitted = true;
            },
        }
        i += 1;
    }
    if emitted || (count > 0 && matches!(mode, Selection::AllProtected)) { 1 } else { 0 }
}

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

// The installed table binds pattern, ProtectionMatchKind and comparison.
// One matching registration is sufficient, even for overlapping paths.
pub open spec fn accepts(path: Seq<u16>, atom: (Vec<u16>, u32, bool)) -> bool {
    let pattern = atom.0@;
    let ignore = atom.2;
    match atom.1 {
        0 => path.len() == pattern.len() && occurs(path, pattern, ignore, 0),
        1 => occurs(path, pattern, ignore, 0),
        2 => occurs(path, pattern, ignore, path.len() - pattern.len()),
        3 => exists|i: int| #[trigger] occurs(path, pattern, ignore, i),
        _ => false,
    }
}

pub fn registered(path: &[u16], atoms: &[(Vec<u16>, u32, bool)]) -> (hit: bool)
    ensures hit == (exists|i: int| 0 <= i < atoms.len() && accepts(path@, #[trigger] atoms@[i])),
{
    let mut i = 0usize;
    while i < atoms.len()
        invariant
            i <= atoms.len(),
            forall|j: int| 0 <= j < i ==> !accepts(path@, #[trigger] atoms@[j]),
        decreases atoms.len() - i,
    {
        let atom = &atoms[i];
        if matches(path, atom.0.as_slice(), atom.1, atom.2) {
            assert(accepts(path@, atoms@[i as int]));
            return true;
        }
        i += 1;
    }
    false
}

}
