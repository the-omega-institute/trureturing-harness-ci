#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

pub enum Gate {
    Worktree,
    Ancestry,
    FrozenState,
    Emission,
    Header,
}

/// These are the five refusal decisions in the original deposit operator.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (passed ==> result == 0) &&
    (!passed ==> result == match gate {
        Gate::Worktree => 7u8, Gate::Ancestry => 4u8, Gate::FrozenState => 3u8,
        Gate::Emission => 5u8, Gate::Header => 6u8,
    })
))]
pub fn outcome(gate: Gate, passed: bool) -> u8 {
    if passed {
        return 0;
    }
    match gate {
        Gate::Worktree => 7,
        Gate::Ancestry => 4,
        Gate::FrozenState => 3,
        Gate::Emission => 5,
        Gate::Header => 6,
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures result == (a@ == b@)))]
fn same_version(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= a.len(), a.len() == b.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] a@[j] == b@[j],
        decreases a.len() - i,
    ))]
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    #[cfg(verus_keep_ghost)]
    proof! { assert(a@ =~= b@); }
    true
}

/// Given a parsed release and one resolver row, require exact agreement
/// through the installation directory. Installation may still be pending.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    result == (target_profile && absolute_tool_dir && pin.len() > 0
        && requested@ == pin@ && resolved@ == pin@ && directory@ == pin@),
))]
pub fn header_selected(
    pin: &[u8],
    requested: &[u8],
    resolved: &[u8],
    directory: &[u8],
    target_profile: bool,
    absolute_tool_dir: bool,
) -> bool {
    target_profile
        && absolute_tool_dir
        && !pin.is_empty()
        && same_version(pin, requested)
        && same_version(pin, resolved)
        && same_version(pin, directory)
}

/// Lookup failures and failed executions both stop the deposit before staging.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    result == (if status == 0 { 0u8 } else { 6u8 }),
))]
pub fn header_exit(status: u8) -> u8 {
    outcome(Gate::Header, status == 0)
}

/// Collection checks the operator's arguments before looking for an attempt or worktree.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (result == 64) == !has_arguments,
    (result == 65) == (has_arguments && !has_status),
    (result == 66) == (has_arguments && has_status && !has_worktree),
    (result == 0) == (has_arguments && has_status && has_worktree),
))]
pub fn collect_exit(has_arguments: bool, has_status: bool, has_worktree: bool) -> u8 {
    if !has_arguments {
        64
    } else if !has_status {
        65
    } else if !has_worktree {
        66
    } else {
        0
    }
}

/// The historical status display reports a failed query when the GitHub CLI ran.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    result == (available && !succeeded),
))]
pub fn report_unavailable_query(available: bool, succeeded: bool) -> bool {
    available && !succeeded
}

/// Limits count Unicode scalars in the rendered field, including escape sequences.
#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    result <= length, result <= limit,
    (length <= limit ==> result == length),
    (length > limit ==> result == limit),
))]
pub fn prefix_length(length: usize, limit: usize) -> usize {
    if length <= limit {
        length
    } else {
        limit
    }
}

pub enum Detail {
    Omit,
    Trail,
    Notes,
}

#[cfg_attr(verus_keep_ghost, verus_spec(result => ensures
    (result is Omit) == deposited,
    (result is Trail) == (!deposited && has_trail),
    (result is Notes) == (!deposited && !has_trail),
))]
pub fn detail(deposited: bool, has_trail: bool) -> Detail {
    if deposited {
        Detail::Omit
    } else if has_trail {
        Detail::Trail
    } else {
        Detail::Notes
    }
}
