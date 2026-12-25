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

pub fn accepts_filter(nonempty: bool, duplicate: bool) -> (decision: u8)
    ensures
        (decision == 1) == !nonempty,
        (decision == 2) == (nonempty && duplicate),
        (decision == 0) == (nonempty && !duplicate),
{
    if !nonempty { 1 } else if duplicate { 2 } else { 0 }
}

pub fn use_local(full: bool, exists: bool) -> (local: bool)
    ensures local == (full || exists),
{
    full || exists
}

pub fn retain(explicit: bool, empty: bool) -> (yes: bool)
    ensures yes == (explicit && !empty),
{
    explicit && !empty
}

pub open spec fn unique(ids: Seq<u128>, n: int) -> bool {
    forall|i: int| 0 <= i < n ==> ids[i] != 0 &&
        forall|j: int| 0 <= j < i ==> ids[j] != ids[i]
}

pub fn valid_selection(ids: &[u128]) -> (valid: bool)
    ensures valid == (ids.len() == 26 && unique(ids@, ids.len() as int)),
{
    if ids.len() != 26 { return false; }
    let mut i = 0;
    while i < ids.len()
        invariant
            ids.len() == 26, i <= ids.len(), unique(ids@, i as int),
        decreases ids.len() - i,
    {
        if ids[i] == 0 { return false; }
        let mut j = 0;
        while j < i
            invariant
                j <= i < ids.len(), ids.len() == 26,
                forall|k:int| 0 <= k < j ==> ids@[k] != ids@[i as int],
            decreases i - j,
        {
            if ids[i] == ids[j] {
                assert(!unique(ids@, ids.len() as int));
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State { Passed, Failed, Error, Pending }

pub struct Observed {
    pub id: u128,
    pub state: State,
}

pub fn result_state(passed: bool, fault: bool, has_message: bool) -> (s: State)
    ensures
        (s is Passed) == (passed && !fault && !has_message),
        (s is Failed) == (!passed && !fault && has_message),
        (s is Error) == (!passed && fault && has_message),
        (s is Pending) == (passed && (fault || has_message) || !passed && !has_message),
{
    if passed {
        if fault || has_message { State::Pending } else { State::Passed }
    } else if !has_message { State::Pending }
    else if fault { State::Error }
    else { State::Failed }
}

pub open spec fn passes(rows: Seq<Observed>) -> nat
    decreases rows.len()
{
    if rows.len() == 0 { 0 } else {
        passes(rows.drop_last()) + if rows.last().state is Passed { 1nat } else { 0nat }
    }
}

pub fn count_passed(rows: &[Observed]) -> (count: usize)
    ensures count == passes(rows@), count <= rows.len(),
{
    let mut count: usize = 0;
    let mut i = 0;
    while i < rows.len()
        invariant count <= i <= rows.len(), count == passes(rows@.take(i as int)),
        decreases rows.len() - i,
    {
        proof {
            let prefix = rows@.take(i + 1);
            assert(prefix.drop_last() =~= rows@.take(i as int));
            assert(prefix.last() == rows@[i as int]);
        }
        if matches!(rows[i].state, State::Passed) { count += 1; }
        i += 1;
    }
    assert(rows@.take(rows.len() as int) =~= rows@);
    count
}

pub fn matches_export(total: usize, passed: usize, exit: i32,
    reported_total: usize, reported_passed: usize, success: bool) -> (agrees: bool)
    ensures
        agrees == (reported_total == total && reported_passed == passed && success == (exit == 0)),
        !agrees == (reported_total != total || reported_passed != passed || success != (exit == 0)),
{
    reported_total == total && reported_passed == passed && success == (exit == 0)
}

pub open spec fn aligned(plan: Seq<u128>, actual: Seq<Observed>, n: int) -> bool {
    forall|i: int| 0 <= i < n ==> #[trigger] actual[i].id == plan[i] &&
        (actual[i].state is Passed || actual[i].state is Failed)
}

pub open spec fn failed(actual: Seq<Observed>, n: int) -> bool {
    exists|i: int| 0 <= i < n && #[trigger] actual[i].state is Failed
}

// Empty, missing, extra, reordered, duplicated, faulted and unresolved
// observations cannot be accepted. A failed assertion never ends enumeration.
pub fn verdict(plan: &[u128], actual: &[Observed]) -> (exit: i32)
    ensures
        (exit == 2) == (!valid_plan(plan@) || actual.len() != plan.len() || !aligned(plan@, actual@, actual.len() as int)),
        (exit == 1) == (valid_plan(plan@) && actual.len() == plan.len() && aligned(plan@, actual@, actual.len() as int)
            && failed(actual@, actual.len() as int)),
        (exit == 0) == (valid_plan(plan@) && actual.len() == plan.len() && aligned(plan@, actual@, actual.len() as int)
            && !failed(actual@, actual.len() as int)),
{
    if !valid_selection(plan) || plan.len() != actual.len() { return 2; }
    let mut i = 0;
    let mut bad = false;
    while i < actual.len()
        invariant
            plan.len() == actual.len(), i <= actual.len(),
            aligned(plan@, actual@, i as int), bad == failed(actual@, i as int),
        decreases actual.len() - i,
    {
        if actual[i].id != plan[i] { return 2; }
        match actual[i].state {
            State::Passed => (),
            State::Failed => { bad = true; },
            State::Error | State::Pending => return 2,
        }
        proof {
            assert forall|k:int| 0 <= k < i+1 implies #[trigger] actual@[k].id == plan@[k] &&
                (actual@[k].state is Passed || actual@[k].state is Failed) by {
                if k < i { assert(aligned(plan@, actual@, i as int)); } else { assert(k == i); }
            }
        }
        assert(aligned(plan@, actual@, i as int + 1));
        i += 1;
    }
    if bad { 1 } else { 0 }
}

pub open spec fn valid_plan(plan: Seq<u128>) -> bool {
    plan.len() == 26 && unique(plan, plan.len() as int)
}
}
