#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope { Skip, Probe, Check }

// A missing header and an empty anchor list both bypass the impact probe.
pub fn scope(count: usize, all: bool, affected: Option<bool>) -> (action: Scope)
    ensures
        (action == Scope::Skip) == (count == 0 || (!all && affected == Some(false))),
        (action == Scope::Probe) == (count > 0 && !all && affected.is_none()),
        (action == Scope::Check) == (count > 0 && (all || affected == Some(true))),
{
    if count == 0 { return Scope::Skip; }
    if all { return Scope::Check; }
    match affected {
        None => Scope::Probe,
        Some(false) => Scope::Skip,
        Some(true) => Scope::Check,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Invalid, LakeModule, MathlibModule, MathlibDeclaration, Other }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Skip, Search, Undecidable, Unreachable }

pub open spec fn module(kind: Kind) -> bool {
    kind == Kind::LakeModule || kind == Kind::MathlibModule
}

// Only the two module shapes request a graph search. Invalid syntax belongs
// to the separate header rule, even when it names a missing module.
pub fn judge(kind: Kind, reachable: Option<bool>) -> (action: Action)
    ensures
        (action == Action::Skip) == (kind == Kind::Invalid || (module(kind) && reachable == Some(true))),
        (action == Action::Search) == (module(kind) && reachable.is_none()),
        (action == Action::Undecidable) == (!module(kind) && kind != Kind::Invalid),
        (action == Action::Unreachable) == (module(kind) && reachable == Some(false)),
{
    match kind {
        Kind::Invalid => Action::Skip,
        Kind::LakeModule | Kind::MathlibModule => match reachable {
            None => Action::Search,
            Some(true) => Action::Skip,
            Some(false) => Action::Unreachable,
        },
        _ => Action::Undecidable,
    }
}

// A direct hit terminates the search before any membership lookup, even for
// an edge to a visited module. No target is inferred from the owner itself.
pub fn hit(import: &[u16], target: &[u16]) -> (found: bool)
    ensures found == (import@ == target@),
{
    super::finding::ordinal(import, target) == 0
}

// Push in import order. A dependency reached twice before its first visit
// may occur twice on the stack, just as in Stack<string>.
pub fn follow(stack: &mut Vec<Vec<u16>>, child: Vec<u16>, visited: bool)
    ensures
        visited ==> stack@ == old(stack)@,
        !visited ==> stack@ == old(stack)@.push(child),
{
    if !visited { stack.push(child); }
}

pub fn take(stack: &mut Vec<Vec<u16>>) -> (item: Option<Vec<u16>>)
    ensures
        item.is_none() == (old(stack).len() == 0),
        match item {
            Some(module) => old(stack)@ == stack@.push(module),
            None => stack@ == old(stack)@,
        },
{
    stack.pop()
}

} // verus!
