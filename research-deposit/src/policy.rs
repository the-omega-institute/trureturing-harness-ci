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
