#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub fn same_bytes(left: &[u8], right: &[u8]) -> (equal: bool)
    ensures equal == (left@ == right@),
{
    if left.len() != right.len() {
        return false;
    }
    let mut i = 0;
    while i < left.len()
        invariant
            i <= left.len(), left.len() == right.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] left@[j] == right@[j],
        decreases left.len() - i,
    {
        if left[i] != right[i] {
            return false;
        }
        i += 1;
    }
    assert(left@ =~= right@);
    true
}

pub fn proof_rows_match(expected: &[usize], actual: &[usize]) -> (matched: bool)
    ensures matched == (expected@ == actual@),
{
    if expected.len() != actual.len() { return false; }
    let mut i = 0;
    while i < expected.len()
        invariant
            i <= expected.len(), expected.len() == actual.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] expected@[j] == actual@[j],
        decreases expected.len() - i,
    {
        if expected[i] != actual[i] { return false; }
        i += 1;
    }
    assert(expected@ =~= actual@);
    true
}

pub fn compilation_proof_matches(compiler_rejected: bool, expected: bool, all_errors_match: bool, marked_lines_match: bool) -> (accepted: bool)
    ensures accepted == (compiler_rejected && expected && all_errors_match && marked_lines_match),
{
    compiler_rejected && expected && all_errors_match && marked_lines_match
}

pub open spec fn count(lines: Seq<bool>) -> nat
    decreases lines.len()
{
    if lines.len() == 0 {
        0
    } else {
        count(lines.drop_last()) + if lines.last() { 1nat } else { 0nat }
    }
}

pub fn count_marked(lines: &[bool]) -> (total: usize)
    ensures total == count(lines@),
{
    let mut total: usize = 0;
    let mut i = 0;
    while i < lines.len()
        invariant
            i <= lines.len(),
            total <= i,
            total == count(lines@.take(i as int)),
        decreases lines.len() - i,
    {
        proof {
            let prefix = lines@.take(i + 1);
            assert(prefix.drop_last() =~= lines@.take(i as int));
            assert(prefix.last() == lines@[i as int]);
        }
        if lines[i] { total += 1; }
        i += 1;
    }
    assert(lines@.take(lines.len() as int) =~= lines@);
    total
}

pub fn contains_entry(entries: &[&[u8]], required: &[u8]) -> (found: bool)
    ensures found == (exists|i: int| 0 <= i < entries.len() && #[trigger] entries@[i]@ == required@),
{
    let mut i = 0;
    while i < entries.len()
        invariant
            i <= entries.len(),
            forall|k: int| 0 <= k < i ==> #[trigger] entries@[k]@ != required@,
        decreases entries.len() - i,
    {
        if same_bytes(entries[i], required) {
            assert(entries@[i as int]@ == required@);
            return true;
        }
        i += 1;
    }
    false
}

pub fn marker_count(count: usize) -> (ok: bool)
    ensures ok == (count == 27),
{
    count == 27
}

// Every entry is an ordinal comparison against the corresponding requirement.
pub fn first_mismatch(matches: &[bool]) -> (index: usize)
    ensures
        index <= matches.len(),
        forall|i: int| 0 <= i < index ==> #[trigger] matches@[i],
        index < matches.len() ==> !matches@[index as int],
        (index == matches.len()) == (forall|i: int| 0 <= i < matches.len() ==> #[trigger] matches@[i]),
{
    let mut i = 0;
    while i < matches.len()
        invariant i <= matches.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] matches@[j],
        decreases matches.len() - i,
    {
        if !matches[i] { return i; }
        i += 1;
    }
    i
}

pub fn filter_matches(actual: usize, requirements: &[bool]) -> (ok: bool)
    ensures ok == (actual == 4 && requirements.len() == 4 &&
        forall|i: int| 0 <= i < requirements.len() ==> #[trigger] requirements@[i]),
{
    actual == 4 && requirements.len() == 4 && first_mismatch(requirements) == 4
}

pub fn single(count: usize) -> (ok: bool)
    ensures ok == (count == 1),
{
    count == 1
}

pub fn either(value: &[u8], left: &[u8], right: &[u8]) -> (ok: bool)
    ensures ok == (value@ == left@ || value@ == right@),
{
    same_bytes(value, left) || same_bytes(value, right)
}

pub enum PathDecision {
    Accepted, NoArgument, NotInvocation, WrongGuard, NoParameter, WrongArity, WrongPath,
}

// These facts come from a single invocation in the direct wrapper method.
// The order is observable when several assertions would fail.
pub fn check_path(exempt: bool, argument: bool, invocation: bool, guard: bool,
                  parameter: bool, arity: usize, same_path: bool) -> (result: PathDecision)
    ensures
        (result is Accepted) == (exempt || (argument && invocation && guard && parameter && arity == 1 && same_path)),
        (result is NoArgument) == (!exempt && !argument),
        (result is NotInvocation) == (!exempt && argument && !invocation),
        (result is WrongGuard) == (!exempt && argument && invocation && !guard),
        (result is NoParameter) == (!exempt && argument && invocation && guard && !parameter),
        (result is WrongArity) == (!exempt && argument && invocation && guard && parameter && arity != 1),
        (result is WrongPath) == (!exempt && argument && invocation && guard && parameter && arity == 1 && !same_path),
{
    if exempt { PathDecision::Accepted }
    else if !argument { PathDecision::NoArgument }
    else if !invocation { PathDecision::NotInvocation }
    else if !guard { PathDecision::WrongGuard }
    else if !parameter { PathDecision::NoParameter }
    else if arity != 1 { PathDecision::WrongArity }
    else if !same_path { PathDecision::WrongPath }
    else { PathDecision::Accepted }
}

}
