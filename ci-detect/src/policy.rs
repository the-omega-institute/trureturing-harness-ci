#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
/// Existing entries may fill the last slot. Reservations require one additional slot.
pub fn header_capacity_allows(count: u64, limit: u64, reserve_one: bool) -> (allowed: bool)
    ensures allowed == (if reserve_one { count < limit } else { count <= limit }),
{
    if reserve_one { count < limit } else { count <= limit }
}

/// An optional utility record is the sixth line of a seven-line header.
pub fn header_extent_allows(end_line: usize, utility: bool) -> (allowed: bool)
    ensures allowed == (end_line == 6 || (end_line == 7 && utility)),
{
    end_line == 6 || (end_line == 7 && utility)
}

// Commit a successful delivery only when the queue still has that exact record.
pub fn review_queue_prefix(code: i32, current: &[u8], delivered: &[u8]) -> (advance: bool)
    ensures advance == (code == 0 && delivered.len() > 0 && current@ == delivered@),
{
    if code != 0 || delivered.len() == 0 || current.len() != delivered.len() {
        return false;
    }
    let mut pos = 0;
    while pos < current.len()
        invariant
            pos <= current.len(), current.len() == delivered.len(),
            forall|i: int| 0 <= i < pos ==> #[trigger] current@[i] == delivered@[i],
        decreases current.len() - pos,
    {
        if current[pos] != delivered[pos] { return false; }
        pos += 1;
    }
    assert(current@ =~= delivered@);
    true
}

pub enum MirrorVerdict { Red, Green, Incomplete }

pub fn mirror_verdict(red: bool, exact_names: bool, all_pass: bool) -> (verdict: MirrorVerdict)
    ensures
        (verdict is Red) == red,
        (verdict is Green) == (!red && exact_names && all_pass),
        (verdict is Incomplete) == (!red && (!exact_names || !all_pass)),
{
    if red { MirrorVerdict::Red }
    else if exact_names && all_pass { MirrorVerdict::Green }
    else { MirrorVerdict::Incomplete }
}

pub enum SeatCapacity { Busy, Full, Available }

pub fn seat_capacity(busy: bool, running: usize, cap: u64) -> (decision: SeatCapacity)
    ensures
        (decision is Busy) == busy,
        (decision is Full) == (!busy && (running as int) >= (cap as int)),
        (decision is Available) == (!busy && (running as int) < (cap as int)),
{
    if busy { SeatCapacity::Busy }
    else if running as u64 >= cap { SeatCapacity::Full }
    else { SeatCapacity::Available }
}

pub fn aged_seat(priority: u8, waited_seconds: u64, low_running: usize) -> (bypass: bool)
    ensures bypass == (priority == 2 && waited_seconds >= 14400 && low_running < 2)
{
    priority == 2 && waited_seconds >= 14400 && low_running < 2
}

pub fn waiter_precedes(same_name: bool, own: u8, other: u8, running: bool, busy: bool) -> (wait: bool)
    ensures wait == (!same_name && other < own && !running && !busy)
{
    !same_name && other < own && !running && !busy
}

pub enum FilingAction { Keep, Changed, Create }

pub fn filing_action(mapped: bool, snapshot_matches: bool) -> (action: FilingAction)
    ensures
        (action is Keep) == mapped,
        (action is Changed) == (!mapped && !snapshot_matches),
        (action is Create) == (!mapped && snapshot_matches),
{
    if mapped { FilingAction::Keep }
    else if snapshot_matches { FilingAction::Create }
    else { FilingAction::Changed }
}

pub enum SearchRetry { Stop, EmptyEof, Quota(u8) }

// The EOF retry belongs only to the first attempt. Quota waits can follow it.
pub fn search_retry(code: i32, first: bool, empty_eof: bool, quota: bool, used: u8) -> (next: SearchRetry)
    ensures
        (next is EmptyEof) == (code == 1 && first && empty_eof),
        (next is Quota) == (code == 1 && !(first && empty_eof) && quota && used < 6),
        match next { SearchRetry::Quota(n) => n as int == used as int + 1 && 1 <= n <= 6, _ => true },
{
    if code != 1 { SearchRetry::Stop }
    else if first && empty_eof { SearchRetry::EmptyEof }
    else if quota && used < 6 { SearchRetry::Quota(used + 1) }
    else { SearchRetry::Stop }
}

// Return the first unclaimed attempt at or after start, or the end of the supplied range.
pub fn first_free_attempt(occupied: &[bool], start: usize) -> (selected: usize)
    ensures
        selected <= occupied.len(),
        selected < occupied.len() ==> start <= selected && !occupied@[selected as int],
        forall|i: int| start <= i < selected ==> #[trigger] occupied@[i],
{
    if start >= occupied.len() {
        return occupied.len();
    }
    let mut attempt = start;
    while attempt < occupied.len()
        invariant
            start <= attempt <= occupied.len(),
            forall|i: int| start <= i < attempt ==> #[trigger] occupied@[i],
        decreases occupied.len() - attempt,
    {
        if !occupied[attempt] {
            return attempt;
        }
        attempt += 1;
    }
    attempt
}

// Digits arrive most-significant first with leading zeroes removed. Ties use the original path.
pub fn prefer_attempt_result(candidate: &[u8], current: &[u8], later_path: bool) -> (prefer: bool)
    ensures
        candidate.len() != current.len() ==> prefer == (candidate.len() > current.len()),
        candidate@ == current@ ==> prefer == later_path,
        forall|i: int| candidate.len() == current.len() && 0 <= i < candidate.len()
            && (forall|j: int| 0 <= j < i ==> #[trigger] candidate@[j] == current@[j])
            && #[trigger] candidate@[i] != current@[i] ==> prefer == (candidate@[i] > current@[i]),
{
    if candidate.len() != current.len() {
        return candidate.len() > current.len();
    }
    let mut i = 0;
    while i < candidate.len()
        invariant
            candidate.len() == current.len(),
            i <= candidate.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] candidate@[j] == current@[j],
        decreases candidate.len() - i,
    {
        if candidate[i] != current[i] {
            return candidate[i] > current[i];
        }
        i += 1;
    }
    later_path
}

pub fn review_brief_ready(bytes: u64) -> (ready: bool)
    ensures ready == (bytes > 5000),
{
    bytes > 5000
}

/// Continue the lane beyond both the historical named seat and its issued runner ID.
pub fn next_lane_attempt(historical: u64, issued: u64) -> (attempt: Option<u64>)
    ensures
        attempt.is_none() == (historical == u64::MAX || issued == u64::MAX),
        attempt matches Some(n) ==> n > historical && n > issued
            && (n as int == historical as int + 1 || n as int == issued as int + 1),
{
    let last = if historical > issued { historical } else { issued };
    if last == u64::MAX { None } else { Some(last + 1) }
}

pub fn verdict_preview_length(characters: usize) -> (kept: usize)
    ensures
        characters <= 40 ==> kept == characters,
        characters > 40 ==> kept == 37,
        kept <= characters,
{
    if characters <= 40 { characters } else { 37 }
}

pub fn research_ci_green(required: bool, current: bool) -> (green: bool)
    ensures green == (required && current),
{
    required && current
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

/// Adding one counted file to each directory must fit both admission bounds.
pub fn formalization_fits(lean: usize, blueprint: usize, limit: usize) -> (fits: bool)
    ensures fits == (lean as int + 1 <= limit as int && blueprint as int + 1 <= limit as int),
{
    lean < limit && blueprint < limit
}

}
