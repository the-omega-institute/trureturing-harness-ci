#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// The PATH iterator stops at the first eligible file, before origin checking.
pub fn git_executable(regular: bool, execute: bool) -> (select: bool)
    ensures select == (regular && execute),
{
    regular && execute
}

// Each pair identifies a directory by device and inode. The checkout and
// the working directory for a bare diff can have different identities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitOrigin { External, Repository }

pub fn git_origin(root: (u64, u64), cwd: (u64, u64), parents: &[(u64, u64)]) -> (origin: GitOrigin)
    ensures
        (origin is External) == (forall|i: int| 0 <= i < parents.len() ==>
            #[trigger] parents@[i] != root && parents@[i] != cwd),
        (origin is Repository) == (exists|i: int| 0 <= i < parents.len() &&
            (#[trigger] parents@[i] == root || parents@[i] == cwd)),
{
    let mut i = 0;
    while i < parents.len()
        invariant
            i <= parents.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] parents@[j] != root && parents@[j] != cwd,
        decreases parents.len() - i,
    {
        let (dev, ino) = parents[i];
        if (dev == root.0 && ino == root.1) || (dev == cwd.0 && ino == cwd.1) {
            assert(parents@[i as int] == root || parents@[i as int] == cwd);
            return GitOrigin::Repository;
        }
        i += 1;
    }
    GitOrigin::External
}

// Only a non-executable entry can be skipped. Once a muxer is found,
// validate its installation or stop, without searching for a second one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostCandidate { Skip, Reject, Inspect }

pub fn host_candidate(executable: bool, absolute: bool) -> (step: HostCandidate)
    ensures
        (step is Skip) == !executable,
        (step is Reject) == (executable && !absolute),
        (step is Inspect) == (executable && absolute),
{
    if !executable { HostCandidate::Skip }
    else if absolute { HostCandidate::Inspect }
    else { HostCandidate::Reject }
}

pub fn host_library(unchanged: bool, in_repository: bool, regular: bool) -> (accepted: bool)
    ensures accepted == (unchanged && !in_repository && regular),
{
    unchanged && !in_repository && regular
}

// Partial results cannot be used when a callback failed, even if the
// managed entry returned success. Neither is a content rejection.
pub fn syntax_complete(status: i32, error: bool, invalid: bool) -> (complete: bool)
    ensures complete == (status == 0 && !error && !invalid),
{
    status == 0 && !error && !invalid
}

// Only an explicit, intact Scribe rejection is a content diagnostic.
pub fn scribe_rejected(status: i32, error: bool, invalid: bool) -> (rejected: bool)
    ensures rejected == (status == 1 && error && !invalid),
{
    status == 1 && error && !invalid
}

// Preserve an earlier refusal. A cleanup failure cannot authorize a pass
// or a protected annotation that the enclosing gate would accept.
pub fn scribe_release_failed(exit: i32, release: i32) -> (override_result: bool)
    ensures override_result == (release != 0 && (exit == 0 || exit == 3)),
{
    release != 0 && (exit == 0 || exit == 3)
}

// The caller supplies sorted copies. Execution itself follows the original priority.
pub fn exact(expected: &[u8], supplied: &[u8]) -> (ok: bool)
    ensures ok == (expected@ == supplied@ &&
        forall|i: int| 1 <= i < supplied.len() ==> #[trigger] supplied@[i] > supplied@[i - 1]),
{
    if expected.len() != supplied.len() { return false; }
    let mut i = 0;
    while i < supplied.len()
        invariant
            expected.len() == supplied.len(), i <= supplied.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] supplied@[j] == expected@[j],
            forall|j: int| 1 <= j < i ==> #[trigger] supplied@[j] > supplied@[j - 1],
        decreases supplied.len() - i,
    {
        if expected[i] != supplied[i] { return false; }
        if i > 0 && supplied[i] <= supplied[i - 1] {
            assert(supplied@[i as int] <= supplied@[i - 1]);
            return false;
        }
        i += 1;
    }
    assert(expected@ =~= supplied@);
    true
}

// Registration- and environment-based changes use the semantic delta.
pub fn lean_producer(report: bool, tools: bool, tests: bool, registered: bool,
    workflow: bool, environment: bool) -> (affected: bool)
    ensures affected == (report || (tools && !tests) || registered || workflow || environment),
{
    report || (tools && !tests) || registered || workflow || environment
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaStep { Skip, Execute, Ask }

// A current --scope-base may supply both a comparison and a frozen
// projection. Only delta has a Bootstrap profile. A partial protected
// comparison must never fall through to current verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopedPass { VerifyCurrent, Delta, Incomplete }

pub fn scoped_pass(profile: bool, comparison: bool, baseline: bool) -> (pass: ScopedPass)
    ensures
        (pass is VerifyCurrent) == !profile,
        (pass is Delta) == (profile && comparison && baseline),
        (pass is Incomplete) == (profile && !(comparison && baseline)),
{
    if !profile { ScopedPass::VerifyCurrent }
    else if comparison && baseline { ScopedPass::Delta }
    else { ScopedPass::Incomplete }
}

// The installed check-delta has no current phase and no selection filter.
// SL-034 must consult its own applicability even after an implementation change.
pub fn delta_step(id: u8, has_delta: bool, changed: bool) -> (step: DeltaStep)
    ensures
        (step is Skip) == !has_delta,
        (step is Execute) == (has_delta && id != 34 && changed),
        (step is Ask) == (has_delta && (id == 34 || !changed)),
{
    let plan = phases(false, true, false, true, has_delta, id != 34, changed);
    if plan == 2 { DeltaStep::Execute }
    else if plan == 4 { DeltaStep::Ask }
    else { DeltaStep::Skip }
}

// 1 runs current, 2 runs delta, 4 asks the caller to measure applicability.
pub fn phases(include_current: bool, selected: bool, current: bool, delta: bool,
    has_delta: bool, recheck: bool, changed: bool) -> (plan: i32)
    ensures
        0 <= plan <= 5,
        (plan % 2 == 1) == (include_current && selected && current),
        (plan / 2 == 1) == ((!include_current || selected) && delta && has_delta && recheck && changed),
        (plan / 2 == 2) == ((!include_current || selected) && delta && has_delta && !(recheck && changed)),
{
    if include_current && !selected { return 0; }
    let first = if include_current && current { 1i32 } else { 0i32 };
    if !delta || !has_delta { return first; }
    if recheck && changed { first + 2 } else { first + 4 }
}

}
