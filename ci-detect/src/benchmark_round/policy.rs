#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn historical_root_count(scope: usize, count: usize) -> (valid: bool)
    ensures valid == (((scope == 218 || scope == 219) && count == 20)
        || (scope == 373 && count == 28)),
{
    match scope {
        218 | 219 => count == 20,
        373 => count == 28,
        _ => false,
    }
}

pub fn historical_pin_error(head_matches: bool, marker_matches: bool) -> (failure: Option<bool>)
    ensures
        failure == Some(true) <==> !head_matches,
        failure == Some(false) <==> head_matches && !marker_matches,
        failure.is_none() <==> head_matches && marker_matches,
{
    if !head_matches { Some(true) }
    else if !marker_matches { Some(false) }
    else { None }
}

// The kernel supplies the wait status. Only EINTR retries a failed wait.
#[allow(dead_code)]
pub fn launcher_wait(failed: bool, interrupted: bool, exited: bool, code: u8, signal: u8)
    -> (result: Option<i32>)
    ensures
        result.is_none() == (failed && interrupted),
        failed && !interrupted ==> result == Some(125i32),
        !failed && exited ==> result == Some(code as i32),
        !failed && !exited ==> result.is_some() && result.unwrap() == 128 + signal as int,
{
    if failed {
        if interrupted { None } else { Some(125) }
    } else if exited {
        Some(code as i32)
    } else {
        Some(128 + signal as i32)
    }
}

pub fn smoke_paths(original: bool, count: usize, single: bool, all_four: bool) -> (accept: bool)
    ensures accept == if original { count == 1 && single } else { count == 4 && all_four },
{
    if original { count == 1 && single } else { count == 4 && all_four }
}

pub fn observer_admitted(user: bool, saved_identity: bool, expected_domain: bool, same_affinity: bool, same_controls: bool) -> (admit: bool)
    ensures admit == (user && saved_identity && expected_domain && same_affinity && same_controls),
{
    user && saved_identity && expected_domain && same_affinity && same_controls
}

/// Restore the saved directory entry, remove a temporary entry, or keep the
/// original where it is if its atomic rename has not happened (or was restored).
pub fn restore_workspace_path(original: bool, saved: bool) -> (action: Option<bool>)
    ensures action == if saved { Some(true) } else if original { None } else { Some(false) },
{
    if saved { Some(true) } else if original { None } else { Some(false) }
}

pub fn omission_count(scope: usize) -> (count: Option<usize>)
    ensures count == if scope == 218 || scope == 219 { Some(11usize) }
        else if scope == 373 { Some(19usize) } else { None },
{
    match scope {
        218 | 219 => Some(11),
        373 => Some(19),
        _ => None,
    }
}

pub fn historical_remote(scenario: usize) -> (download: bool)
    ensures download == (scenario == 1 || scenario == 2),
{
    scenario == 1 || scenario == 2
}

// CPython supplies the Unicode decimal conversion. Keep the original
// spelling for the Actions request, including any leading zeroes.
pub fn historical_artifact(decimal: bool, zero: bool) -> (valid: bool)
    ensures valid == (decimal && !zero),
{
    decimal && !zero
}

pub fn historical_archive(count: usize, index: bool, report: bool) -> (valid: bool)
    ensures valid == (count == 2 && index && report),
{
    count == 2 && index && report
}

pub fn historical_members(scope: usize, actual: usize, unique: bool, matches: bool)
    -> (accept: bool)
    ensures accept == (actual == scope && unique && matches),
{
    actual == scope && unique && matches
}

pub fn historical_cold(extracted_match: bool, compiled: bool) -> (accept: bool)
    ensures accept == (extracted_match && !compiled),
{
    extracted_match && !compiled
}

// The historical slice takes at most count - 1 ordinary members. It does
// not reject a short slice when both kinds of members are present.
pub fn historical_omission(typed: bool, earlier_same_kind: usize, count: usize)
    -> (omit: bool)
    ensures omit == if typed { earlier_same_kind == 0 }
        else { earlier_same_kind as int + 1 < count as int },
{
    if typed { earlier_same_kind == 0 }
    else { count > 0 && earlier_same_kind < count - 1 }
}

// The pinned historical issuer runs only Lake/1, once for each scenario.
pub fn historical_slot(repeat: usize, slot: usize) -> (scenario: Option<usize>)
    ensures
        scenario.is_some() == (repeat < 5 && slot < 4),
        scenario.is_some() ==> scenario.unwrap() as int == (repeat as int + slot as int) % 4,
{
    if repeat < 5 && slot < 4 { Some((repeat + slot) % 4) } else { None }
}

pub fn historical_extraction(actions_match: bool, listed_match: bool) -> (accepted: bool)
    ensures accepted == (actions_match && listed_match),
{
    actions_match && listed_match
}

pub fn historical_restoration(hits_match: bool, has_hits: bool, transferred: bool) -> (accepted: bool)
    ensures accepted == (hits_match && (has_hits == transferred)),
{
    hits_match && (has_hits == transferred)
}

pub fn historical_swap(vm_unchanged: bool, out_unchanged: bool, no_peak: bool, no_charges: bool) -> (accepted: bool)
    ensures accepted == (vm_unchanged || (out_unchanged && no_peak && no_charges)),
{
    vm_unchanged || (out_unchanged && no_peak && no_charges)
}

pub fn historical_slots(scope: usize, repeat: usize, early: bool, grouped: bool, local: bool) -> (count: Option<usize>)
    ensures
        count.is_some() == (repeat < 5 && !(early && grouped)
            && (!local || (grouped && scope == 218 && repeat == 0))),
        count.is_some() ==> count.unwrap() == if local { 1usize } else { 4usize },
{
    if repeat >= 5 || (early && grouped) || (local && (!grouped || scope != 218 || repeat != 0)) {
        None
    } else if local { Some(1) } else { Some(4) }
}

pub fn trial_slot(repeat: usize, slot: usize, local_only: bool) -> (trial: Option<(usize, usize)>)
    ensures
        trial.is_some() == (repeat < 5 && (if local_only { repeat == 0 && slot < 3 } else { slot < 12 })),
        trial.is_some() ==> {
            let pair = trial.unwrap();
            pair.0 < 4 && pair.1 < 3 &&
            (if local_only { pair.0 == 0 && pair.1 == slot }
             else { pair.0 as int == (repeat as int + slot as int / 3) % 4 &&
                    pair.1 as int == (repeat as int + slot as int / 3 + slot as int % 3) % 3 })
        },
{
    if repeat >= 5 || (if local_only { repeat != 0 || slot >= 3 } else { slot >= 12 }) {
        return None;
    }
    if local_only {
        return Some((0, slot));
    }
    let row = slot / 3;
    Some(((repeat + row) % 4, (repeat + row + slot % 3) % 3))
}

pub fn request_mode(scenario: usize, direct: bool, workers: usize, has_artifact: bool) -> (accepted: bool)
    ensures accepted == (scenario < 4 && (workers == 1 || direct && workers == 2)
        && has_artifact == (scenario == 1 || scenario == 2)),
{
    scenario < 4 && (workers == 1 || direct && workers == 2)
        && has_artifact == (scenario == 1 || scenario == 2)
}

pub fn comparison_mode(ordinary: bool, pinned: bool, retired: bool, lock_bound: bool) -> (accepted: bool)
    ensures accepted == (ordinary && (pinned && !retired && lock_bound || retired && !pinned && !lock_bound)),
{
    ordinary && (pinned && !retired && lock_bound || retired && !pinned && !lock_bound)
}

pub fn reviewed_local(local_only: bool, delegated: bool, scope: usize, repeat: usize) -> (accepted: bool)
    ensures accepted == (local_only && delegated && scope == 218 && repeat == 0),
{
    local_only && delegated && scope == 218 && repeat == 0
}

pub fn consumer_release(locked: bool, present: bool, verified: bool) -> (install: Option<bool>)
    ensures
        install == Some(true) <==> locked && present && verified,
        install == Some(false) <==> !locked && !present,
        install.is_some() == ((locked && present && verified) || (!locked && !present)),
{
    if locked && present && verified {
        Some(true)
    } else if !locked && !present {
        Some(false)
    } else {
        None
    }
}

pub fn admit_prepared_cache(manifest_matches: bool, toolchain_matches: bool) -> (accepted: bool)
    ensures accepted == (manifest_matches && toolchain_matches),
{
    manifest_matches && toolchain_matches
}

pub fn strictly_increasing(values: &[usize]) -> (ordered: bool)
    ensures ordered == (forall|i: int| 0 < i < values.len() ==> #[trigger] values@[i - 1] < values@[i]),
{
    let mut i = 1;
    while i < values.len()
        invariant
            1 <= i,
            forall|j: int| 0 < j < i && j < values.len() ==> #[trigger] values@[j - 1] < values@[j],
        decreases values.len() - i,
    {
        if values[i - 1] >= values[i] {
            assert(!(forall|j: int| 0 < j < values.len() ==> #[trigger] values@[j - 1] < values@[j]));
            return false;
        }
        i += 1;
    }
    true
}

pub open spec fn extraction(scenario: usize, omitted: bool) -> bool {
    scenario == 3 || scenario == 2 && omitted
}

pub open spec fn restoration(scenario: usize, omitted: bool) -> bool {
    scenario == 1 || scenario == 2 && !omitted
}

pub fn module_plan(scenario: usize, omitted: bool) -> (plan: (bool, bool))
    ensures plan.0 == extraction(scenario, omitted), plan.1 == restoration(scenario, omitted),
    !(plan.0 && plan.1),
{
    (scenario == 3 || scenario == 2 && omitted, scenario == 1 || scenario == 2 && !omitted)
}

pub struct ModuleWork {
    pub omitted: bool,
    pub extracted: usize,
    pub recorded: bool,
    pub restored: bool,
}

pub open spec fn matches_work(scenario: usize, work: ModuleWork) -> bool {
    work.extracted == if extraction(scenario, work.omitted) { 1usize } else { 0usize }
        && work.recorded == extraction(scenario, work.omitted)
        && work.restored == restoration(scenario, work.omitted)
}

pub fn check_work(scenario: usize, rows: &[ModuleWork]) -> (accepted: bool)
    ensures accepted == (forall|i: int| 0 <= i < rows.len() ==> matches_work(scenario, #[trigger] rows@[i])),
{
    let mut i = 0;
    while i < rows.len()
        invariant
            i <= rows.len(),
            forall|j: int| 0 <= j < i ==> matches_work(scenario, #[trigger] rows@[j]),
        decreases rows.len() - i,
    {
        let row = &rows[i];
        let (extract, restore) = module_plan(scenario, row.omitted);
        let count = if extract { 1 } else { 0 };
        if row.extracted != count || row.recorded != extract || row.restored != restore {
            assert(!matches_work(scenario, rows@[i as int]));
            return false;
        }
        i += 1;
    }
    true
}

pub fn request_complete(
    scenario: usize, direct: bool, exit_ok: bool, compiled: usize, compiled_names: usize,
    discovered: usize, transferred: bool, peak: u64,
) -> (accepted: bool)
    ensures accepted == (exit_ok && compiled == 0 && compiled_names == 0 && peak > 0
        && (!direct || scenario >= 2 || discovered == 0)
        && transferred == (scenario == 1 || scenario == 2)),
{
    exit_ok && compiled == 0 && compiled_names == 0 && peak > 0
        && (!direct || scenario >= 2 || discovered == 0)
        && transferred == (scenario == 1 || scenario == 2)
}

pub fn all_report_members(matches: &[bool]) -> (accepted: bool)
    ensures accepted == (matches.len() == 5 && forall|i: int| 0 <= i < 5 ==> #[trigger] matches@[i]),
{
    matches.len() == 5 && matches[0] && matches[1] && matches[2] && matches[3] && matches[4]
}

}

#[cfg(test)]
#[test]
fn only_interrupted_waits_retry_and_child_status_is_preserved() {
    assert_eq!(launcher_wait(true, true, false, 0, 0), None);
    assert_eq!(launcher_wait(true, false, true, 0, 0), Some(125));
    for code in 0..=u8::MAX {
        assert_eq!(
            launcher_wait(false, false, true, code, 0),
            Some(i32::from(code))
        );
    }
    for signal in 1..=127 {
        assert_eq!(
            launcher_wait(false, false, false, 0, signal),
            Some(128 + i32::from(signal))
        );
    }
}
