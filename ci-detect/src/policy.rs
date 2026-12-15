#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn filemap_actor_name(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() > 0 && forall|i: int| 0 <= i < bytes@.len() ==>
        (65 <= #[trigger] bytes@[i] <= 90 || 97 <= bytes@[i] <= 122 ||
         (i > 0 && (48 <= bytes@[i] <= 57 || bytes@[i] == 45 || bytes@[i] == 46)))),
{
    if bytes.is_empty() { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), forall|j: int| 0 <= j < i ==>
            (65 <= #[trigger] bytes@[j] <= 90 || 97 <= bytes@[j] <= 122 ||
             (j > 0 && (48 <= bytes@[j] <= 57 || bytes@[j] == 45 || bytes@[j] == 46))),
        decreases bytes.len() - i,
    {
        let byte = bytes[i];
        let letter = (65 <= byte && byte <= 90) || (97 <= byte && byte <= 122);
        let suffix = (48 <= byte && byte <= 57) || byte == 45 || byte == 46;
        if !letter && !(i > 0 && suffix) { return false; }
        i += 1;
    }
    true
}

pub fn canonical_manifest_lines(bytes: &[u8]) -> (valid: bool)
    ensures valid == (bytes@.len() > 0 && bytes@[bytes@.len() - 1] == 10
        && forall|i: int| 0 <= i < bytes@.len() ==> bytes@[i] != 13),
{
    if bytes.is_empty() || bytes[bytes.len() - 1] != 10 { return false; }
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(), forall|j: int| 0 <= j < i ==> bytes@[j] != 13,
        decreases bytes.len() - i,
    {
        if bytes[i] == 13 { return false; }
        i += 1;
    }
    true
}

pub fn gid_formal_address(stratum: bool, special: bool, module: bool, buckets: &[bool], repeats: &[bool]) -> (valid: bool)
    ensures valid == (module && ((special && buckets@.len() == 0 && repeats@.len() == 0)
        || (stratum && buckets@.len() > 0 && repeats@.len() + 1 == buckets@.len()
            && (forall|i: int| 0 <= i < buckets@.len() ==> #[trigger] buckets@[i])
            && (forall|i: int| 0 <= i < repeats@.len() ==> !#[trigger] repeats@[i])))),
{
    if !module { return false; }
    if buckets.len() == 0 { return special && repeats.len() == 0; }
    if !stratum || repeats.len() != buckets.len() - 1 { return false; }
    let mut i = 0;
    while i < buckets.len()
        invariant i <= buckets.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] buckets@[j],
        decreases buckets.len() - i,
    {
        if !buckets[i] { return false; }
        i += 1;
    }
    let mut j = 0;
    while j < repeats.len()
        invariant j <= repeats.len(),
            forall|k: int| 0 <= k < j ==> !#[trigger] repeats@[k],
        decreases repeats.len() - j,
    {
        if repeats[j] { return false; }
        j += 1;
    }
    true
}

pub fn route_camel(segment: &[u8]) -> (valid: bool)
    ensures valid == (segment@.len() > 0 && 65 <= segment@[0] <= 90
        && forall|i: int| 0 <= i < segment@.len() ==> (65 <= #[trigger] segment@[i] <= 90
            || 97 <= segment@[i] <= 122 || 48 <= segment@[i] <= 57)),
{
    if segment.is_empty() || segment[0] < 65 || segment[0] > 90 { return false; }
    let mut i = 0;
    while i < segment.len()
        invariant i <= segment.len(), forall|j: int| 0 <= j < i ==> (65 <= #[trigger] segment@[j] <= 90
            || 97 <= segment@[j] <= 122 || 48 <= segment@[j] <= 57),
        decreases segment.len() - i,
    {
        let b = segment[i];
        if !((65 <= b && b <= 90) || (97 <= b && b <= 122) || (48 <= b && b <= 57)) {
            return false;
        }
        i += 1;
    }
    true
}

pub enum Route { Ordinary, Special, BadModule, SpecialChain, BadChain, RepeatsDomain, RepeatsSegment, Uncontrolled }

pub fn formal_route(module: bool, special: bool, chain: bool, segments: bool, first_repeats: bool,
    adjacent_repeat: bool, registered: bool) -> (route: Route)
    ensures
        (route is BadModule) == !module,
        (route is SpecialChain) == (module && special && chain),
        (route is Special) == (module && special && !chain),
        (route is BadChain) == (module && !special && !segments),
        (route is RepeatsDomain) == (module && !special && segments && first_repeats),
        (route is RepeatsSegment) == (module && !special && segments && !first_repeats && adjacent_repeat),
        (route is Uncontrolled) == (module && !special && segments && !first_repeats && !adjacent_repeat && !registered),
        (route is Ordinary) == (module && !special && segments && !first_repeats && !adjacent_repeat && registered),
{
    if !module { Route::BadModule }
    else if special { if chain { Route::SpecialChain } else { Route::Special } }
    else if !segments { Route::BadChain }
    else if first_repeats { Route::RepeatsDomain }
    else if adjacent_repeat { Route::RepeatsSegment }
    else if !registered { Route::Uncontrolled }
    else { Route::Ordinary }
}

/// Equality of the actual bytes observed by the admission command. Used for both
/// routed values and the two independently computed selftest transcripts.
pub fn selftest_bytes_equal(left: &[u8], right: &[u8]) -> (equal: bool)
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

pub fn selftest_probe_matches(gid: &[u8], path: &[u8], expected_gid: &[u8], expected_path: &[u8]) -> (matches: bool)
    ensures matches == (gid@ == expected_gid@ && path@ == expected_path@),
{
    selftest_bytes_equal(gid, expected_gid) && selftest_bytes_equal(path, expected_path)
}

pub fn first_missing_input(present: &[bool]) -> (missing: Option<usize>)
    ensures
        match missing {
            Some(index) => index < present.len() && !present@[index as int]
                && forall|i: int| 0 <= i < index ==> #[trigger] present@[i],
            None => forall|i: int| 0 <= i < present.len() ==> #[trigger] present@[i],
        },
{
    let mut index = 0;
    while index < present.len()
        invariant
            index <= present.len(),
            forall|i: int| 0 <= i < index ==> #[trigger] present@[i],
        decreases present.len() - index,
    {
        if !present[index] {
            return Some(index);
        }
        index += 1;
    }
    None
}

pub fn rule_build_input_available(present: bool, inventoried: bool, released: bool) -> (available: bool)
    ensures available == (present || (!inventoried && released)),
{
    present || (!inventoried && released)
}

pub fn use_published_project(observed: bool, tracked_on_other_side: bool) -> (use_digest: bool)
    ensures use_digest == (!observed && !tracked_on_other_side),
{
    !observed && !tracked_on_other_side
}

pub fn use_historical_delta(
    change_count: usize, registration_removed: bool, pin_deleted: bool, candidate_has_release_paths: bool, registered: bool,
) -> (project: bool)
    ensures project == ((change_count == 1 || (change_count == 2 && registration_removed)) && pin_deleted && !candidate_has_release_paths && registered),
{
    (change_count == 1 || (change_count == 2 && registration_removed)) && pin_deleted && !candidate_has_release_paths && registered
}

// Both commands consume changed paths and optional scoped reports. Bit four
// represents a scope base for current admission or the required protected base for delta.
pub fn add_check_option(seen: u8, flag: u8, has_value: bool) -> (next: u8)
    ensures next == (if seen <= 7 && (flag == 1 || flag == 2 || flag == 4)
        && has_value && (seen & flag) == 0 { seen | flag } else { 8u8 }),
{
    if seen <= 7 && (flag == 1 || flag == 2 || flag == 4) && has_value && (seen & flag) == 0 {
        seen | flag
    } else {
        8
    }
}

pub fn check_options_complete(seen: u8, delta: bool) -> (accepted: bool)
    ensures accepted == (seen <= 7 && (seen & 1) != 0 && (!delta || (seen & 4) != 0)),
{
    seen <= 7 && (seen & 1) != 0 && (!delta || (seen & 4) != 0)
}

pub fn source_options_complete(count: usize, current: bool, protected: bool) -> (accepted: bool)
    ensures accepted == (current && (count == 1 || (count == 3 && protected))),
{
    current && (count == 1 || (count == 3 && protected))
}

pub fn gate_authority_options_complete(count: usize, check: bool) -> (accepted: bool)
    ensures accepted == (count == 1 && check),
{
    count == 1 && check
}

pub enum CheckOutcome { Success, Timeout, Cancelled, Failure }

pub fn check_outcome(code: u8) -> (outcome: CheckOutcome)
    ensures
        (outcome is Success) == (code == 0),
        (outcome is Timeout) == (code == 124 || code == 137),
        (outcome is Cancelled) == (code == 130 || code == 143),
        (outcome is Failure) == (code != 0 && code != 124 && code != 137 && code != 130 && code != 143),
{
    match code {
        0 => CheckOutcome::Success,
        124 | 137 => CheckOutcome::Timeout,
        130 | 143 => CheckOutcome::Cancelled,
        _ => CheckOutcome::Failure,
    }
}

pub fn protected_only_exit(delta: bool, raw: u8) -> (normalized: u8)
    ensures normalized == (if delta && raw == 3 { 0u8 } else { raw }),
{
    if delta && raw == 3 { 0 } else { raw }
}

pub fn local_preparation_failure(lean: u8, dependencies: u8) -> (code: u8)
    ensures
        (code == 0) == (lean == 0 && dependencies == 0),
        lean != 0 ==> code == lean,
        lean == 0 ==> code == dependencies,
{
    if lean != 0 { lean } else { dependencies }
}

pub enum SourceStatus { NotApplicable, Accepted, Rejected, JudgeFailed, Infrastructure, Timeout, Cancelled }

// The caller supplies a completed source exit or a nonzero preparation/build exit.
pub fn prerequisite_status(judge_failed: bool, code: u8) -> (status: SourceStatus)
    requires judge_failed ==> code != 0,
    ensures
        !(status is NotApplicable),
        (status is Accepted) == (code == 0),
        (status is Rejected) == (!judge_failed && code == 1),
        (status is Timeout) == (code == 124 || code == 137),
        (status is Cancelled) == (code == 130 || code == 143),
        (status is JudgeFailed) == (judge_failed && code != 124 && code != 137 && code != 130 && code != 143),
        (status is Infrastructure) == (!judge_failed && code > 1 && code != 124 && code != 137 && code != 130 && code != 143),
{
    match check_outcome(code) {
        CheckOutcome::Success => SourceStatus::Accepted,
        CheckOutcome::Timeout => SourceStatus::Timeout,
        CheckOutcome::Cancelled => SourceStatus::Cancelled,
        CheckOutcome::Failure if judge_failed => SourceStatus::JudgeFailed,
        CheckOutcome::Failure if code == 1 => SourceStatus::Rejected,
        CheckOutcome::Failure => SourceStatus::Infrastructure,
    }
}

impl SourceStatus {
    pub fn allows_continuation(&self) -> (allowed: bool)
        ensures allowed == (self is NotApplicable || self is Accepted || self is JudgeFailed || self is Infrastructure),
    {
        matches!(self, SourceStatus::NotApplicable | SourceStatus::Accepted | SourceStatus::JudgeFailed | SourceStatus::Infrastructure)
    }
}

pub fn valid_unit_action(has_project: bool, has_command: bool) -> (valid: bool)
    ensures valid == (has_project != has_command),
{
    has_project != has_command
}

// ASCII letters, digits, and the shlex punctuation _@%+=:,./- pass through unquoted.
pub fn plain_recipe_byte(byte: u8) -> (plain: bool)
    ensures
        plain == ((0x30 <= byte <= 0x39) || (0x41 <= byte <= 0x5a) || (0x61 <= byte <= 0x7a)
            || byte == 0x5f || byte == 0x40 || byte == 0x25 || byte == 0x2b || byte == 0x3d
            || byte == 0x3a || byte == 0x2c || byte == 0x2e || byte == 0x2f || byte == 0x2d),
        plain ==> byte >= 0x25 && byte <= 0x7a && byte != 0x27,
{
    (0x30 <= byte && byte <= 0x39) || (0x41 <= byte && byte <= 0x5a)
        || (0x61 <= byte && byte <= 0x7a)
        || matches!(byte, 0x5f | 0x40 | 0x25 | 0x2b | 0x3d | 0x3a | 0x2c | 0x2e | 0x2f | 0x2d)
}

// The caller has found the reserved current section and parsed unique section and unit names.
pub fn unit_sections_agree(current_is_executable: bool, sections: usize, units: usize, all_present: bool) -> (valid: bool)
    ensures valid == (!current_is_executable && sections as int == units as int + 1 && all_present),
{
    !current_is_executable && sections > 0 && sections - 1 == units && all_present
}

pub fn builds_lean(targets: usize, programs: usize) -> (builds: bool)
    ensures builds == (targets > 0 || programs > 0),
{
    targets != 0 || programs != 0
}

pub fn current_work(current: bool, report_scope: bool, delta_scope: bool) -> (plan: (bool, bool, bool))
    ensures
        plan.0 == (current && report_scope),
        plan.1 == (current && report_scope && delta_scope),
        !plan.0 ==> !plan.1,
        plan.2 == (current && delta_scope),
{
    let report = current && report_scope;
    let source_delta = current && delta_scope;
    (report, report && source_delta, source_delta)
}
}
