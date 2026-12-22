#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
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

pub fn first_failure(earlier: u8, later: u8) -> (code: u8)
    ensures
        (code == 0) == (earlier == 0 && later == 0),
        earlier != 0 ==> code == earlier,
        earlier == 0 ==> code == later,
{
    if earlier != 0 { earlier } else { later }
}

pub enum SourceStatus { NotApplicable, Accepted, Rejected, JudgeFailed, Infrastructure, Timeout, Cancelled }

pub fn source_needs_judge(installed: bool, judge_hit: bool) -> (build: bool)
    ensures build == (!installed && !judge_hit),
{
    !installed && !judge_hit
}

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

pub enum LocalAction { Skip, Block, Run }

pub fn local_report_action(selected: bool, source: &SourceStatus) -> (action: LocalAction)
    ensures
        (action is Skip) == !selected,
        (action is Run) == (selected
            && (source is NotApplicable || source is Accepted || source is JudgeFailed || source is Infrastructure)),
        (action is Block) == (selected && (source is Rejected || source is Timeout || source is Cancelled)),
{
    if !selected { LocalAction::Skip }
    else if source.allows_continuation() { LocalAction::Run }
    else { LocalAction::Block }
}

// The second component is the last completed check or unit, including
// a failed preparation. Skips and blocks do not record an exit.
pub fn record_local_exit(exits: (u8, u8), code: u8) -> (recorded: (u8, u8))
    ensures recorded.0 == (if exits.0 == 0 { code } else { exits.0 }), recorded.1 == code,
{
    (first_failure(exits.0, code), code)
}

pub fn local_unit_action(selected: bool, source: &SourceStatus, latest: u8) -> (action: LocalAction)
    ensures
        (action is Skip) == !selected,
        (action is Block) == (selected && (source is Rejected || source is Timeout || source is Cancelled
            || latest == 130 || latest == 143)),
        (action is Run) == (selected && !(source is Rejected || source is Timeout || source is Cancelled)
            && latest != 130 && latest != 143),
{
    if !selected { LocalAction::Skip }
    else if !source.allows_continuation() || matches!(check_outcome(latest), CheckOutcome::Cancelled) {
        LocalAction::Block
    } else { LocalAction::Run }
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

pub fn split_lean_report_batch(has_targets: bool, size: usize, added: usize, limit: usize) -> (split: bool)
    ensures split == (has_targets && size as int + added as int > limit as int),
{
    has_targets && (size > limit || added > limit - size)
}

pub fn lean_plan_admission_exit(current: u8, delta: u8) -> (code: u8)
    ensures code == (if current != 0 { current } else if delta == 3 { 0u8 } else { delta }),
{
    first_failure(current, protected_only_exit(true, delta))
}

pub enum TestHistory { Fetch, Inventory, Disagree }

pub fn test_history(scribe: bool, admission: bool, equal_members: bool) -> (action: TestHistory)
    ensures
        (action is Fetch) == (!scribe || !admission),
        (action is Inventory) == (scribe && admission && equal_members),
        (action is Disagree) == (scribe && admission && !equal_members),
{
    if !scribe || !admission { TestHistory::Fetch }
    else if equal_members { TestHistory::Inventory }
    else { TestHistory::Disagree }
}

pub fn valid_local_identity(id: &[u8], tree: bool) -> (valid: bool)
    ensures valid == ((id.len() == 40 || (!tree && id.len() == 64))
        && forall|i: int| 0 <= i < id.len() ==> (0x30 <= #[trigger] id@[i] <= 0x39 || 0x61 <= id@[i] <= 0x66)),
{
    if id.len() != 40 && (tree || id.len() != 64) {
        return false;
    }
    let mut i = 0;
    while i < id.len()
        invariant i <= id.len(),
            forall|j: int| 0 <= j < i ==> (0x30 <= #[trigger] id@[j] <= 0x39 || 0x61 <= id@[j] <= 0x66),
        decreases id.len() - i,
    {
        let b = id[i];
        if !(0x30 <= b && b <= 0x39 || 0x61 <= b && b <= 0x66) {
            return false;
        }
        i += 1;
    }
    true
}

pub open spec fn version_byte(b: u8, suffix: bool) -> bool {
    (48 <= b <= 57) || (suffix && ((65 <= b <= 90) || (97 <= b <= 122) || b == 45 || b == 46))
}

pub fn version_part(part: &[u8], suffix: bool, positive: bool) -> (ok: bool)
    ensures ok == (part.len() > 0 && (!positive || part@[0] != 48)
        && forall|i: int| 0 <= i < part.len() ==> version_byte(#[trigger] part@[i], suffix)),
{
    if part.len() == 0 || (positive && part[0] == 48) { return false; }
    let mut i = 0;
    while i < part.len()
        invariant
            i <= part.len(),
            forall|j: int| 0 <= j < i ==> version_byte(#[trigger] part@[j], suffix),
        decreases part.len() - i,
    {
        let b = part[i];
        if !(48 <= b && b <= 57 || suffix && (65 <= b && b <= 90 || 97 <= b && b <= 122
            || b == 45 || b == 46)) { return false; }
        i += 1;
    }
    true
}

// PR previews bind the short Git identity in the version to the full source.
pub fn preview_source_matches(source: &[u8], short: &[u8]) -> (matches: bool)
    ensures matches == (source.len() == 40 && short.len() == 12
        && (forall|i: int| 0 <= i < source.len() ==>
            0x30 <= #[trigger] source@[i] <= 0x39 || 0x61 <= source@[i] <= 0x66)
        && (forall|i: int| 0 <= i < short.len() ==> #[trigger] short@[i] == source@[i])),
{
    if !valid_local_identity(source, true) || short.len() != 12 { return false; }
    let mut i = 0;
    while i < short.len()
        invariant
            i <= short.len(), short.len() == 12, source.len() == 40,
            forall|j: int| 0 <= j < i ==> #[trigger] short@[j] == source@[j],
        decreases short.len() - i,
    {
        if short[i] != source[i] { return false; }
        i += 1;
    }
    true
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
