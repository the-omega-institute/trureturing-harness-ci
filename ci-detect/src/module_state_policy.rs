#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Added, Current, Baseline, State, Canonical, Present, Invalid, Missing,
    Skip, Hit, Collect,
}

// SL-034 scope is lexical, including malformed module names and Frontier.
pub fn scope(path: &[u16]) -> (hit: bool)
    ensures hit == (super::bootstrap::occurs(path@, seq![68u16, 53, 47], false, 0)
        && super::bootstrap::occurs(path@, seq![46u16, 108, 101, 97, 110], false, path.len() - 5)),
{
    super::generality::formal(path, &[68u16, 53, 47], &[46u16, 108, 101, 97, 110])
}

// Any stops at the first qualifying addition. Where collects all such
// changes before the first lookup in the resolved state dictionary.
pub fn select(affected: bool, added: bool, formal: bool, current: Option<bool>,
    baseline: Option<bool>) -> (step: Step)
    ensures ({
        let candidate = added && formal && current == Some(true) && baseline == Some(false);
        &&& (step == Step::Current) == (added && formal && current.is_none())
        &&& (step == Step::Baseline) == (added && formal && current == Some(true) && baseline.is_none())
        &&& (step == Step::Hit) == (affected && candidate)
        &&& (step == Step::Collect) == (!affected && candidate)
        &&& (step == Step::Skip) == (!added || !formal || current == Some(false)
            || (current == Some(true) && baseline == Some(true)))
    }),
{
    if !added || !formal { return Step::Skip; }
    match current {
        None => Step::Current,
        Some(false) => Step::Skip,
        Some(true) => match baseline {
            None => Step::Baseline,
            Some(true) => Step::Skip,
            Some(false) => if affected { Step::Hit } else { Step::Collect },
        }
    }
}

// Only the root D5/X_Frontier/ prefix bypasses state lookup.
pub fn inspect(path: &[u16]) -> (step: Step)
    ensures (step == Step::Skip) == super::bootstrap::occurs(path@,
        seq![68u16, 53, 47, 88, 95, 70, 114, 111, 110, 116, 105, 101, 114, 47], false, 0),
        step == Step::Skip || step == Step::State,
{
    let frontier = [68u16, 53, 47, 88, 95, 70, 114, 111, 110, 116, 105, 101, 114, 47];
    if super::bootstrap::matches(path, &frontier, 1, false) { Step::Skip } else { Step::State }
}

// SL-034 asks only whether LeanTruthStates derived Closed.
// Any Open evidence takes precedence over Tail. Neither can be Closed.
pub fn closed(frontier: bool, task: bool, sorry: bool, assumptions: bool,
    axiom: bool, nonstandard: bool) -> (yes: bool)
    ensures yes == (!(frontier || task || sorry) && !(assumptions || axiom || nonstandard)),
{
    if frontier || task || sorry { return false; }
    !assumptions && !axiom && !nonstandard
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State { Closed, Open, Tail }

// SL-008 also reports the precise state when a frozen module is not closed.
pub fn resolve(frontier: bool, task: bool, sorry: bool, assumptions: bool,
    axiom: bool, nonstandard: bool) -> (state: State)
    ensures
        (state == State::Open) == (frontier || task || sorry),
        (state == State::Tail) == (!(frontier || task || sorry) && (assumptions || axiom || nonstandard)),
        (state == State::Closed) == (!(frontier || task || sorry) && !(assumptions || axiom || nonstandard)),
{
    if closed(frontier, task, sorry, assumptions, axiom, nonstandard) {
        State::Closed
    } else if frontier || task || sorry {
        State::Open
    } else {
        State::Tail
    }
}

// TruthState.Closed is zero. Missing entries and all other states skip.
pub fn decision(state: i32, canonical: Option<bool>, present: Option<bool>) -> (step: Step)
    ensures
        (step == Step::Canonical) == (state == 0 && canonical.is_none()),
        (step == Step::Present) == (state == 0 && canonical == Some(true) && present.is_none()),
        (step == Step::Invalid) == (state == 0 && canonical == Some(false)),
        (step == Step::Missing) == (state == 0 && canonical == Some(true) && present == Some(false)),
        (step == Step::Skip) == (state != 0 || (canonical == Some(true) && present == Some(true))),
{
    if state != 0 { return Step::Skip; }
    match canonical {
        None => Step::Canonical,
        Some(false) => Step::Invalid,
        Some(true) => match present {
            None => Step::Present,
            Some(true) => Step::Skip,
            Some(false) => Step::Missing,
        }
    }
}

}
