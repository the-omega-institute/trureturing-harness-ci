#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub enum CheckedPin { Present, Retired, Mismatch, InvalidFile }

pub fn checked_pin(tree_absent: bool, regular_blob: bool, file_absent: bool, file_regular: bool, matching: bool)
    -> (outcome: CheckedPin)
    ensures
        (outcome is Retired) == (tree_absent && file_absent),
        (outcome is Present) == (!tree_absent && regular_blob && file_regular && matching),
        (outcome is InvalidFile) == ((tree_absent && !file_absent) || (!tree_absent && regular_blob && !file_regular)),
        (outcome is Mismatch) == (!tree_absent && (!regular_blob || (file_regular && !matching))),
{
    if tree_absent {
        if file_absent { CheckedPin::Retired } else { CheckedPin::InvalidFile }
    } else if !regular_blob {
        CheckedPin::Mismatch
    } else if !file_regular {
        CheckedPin::InvalidFile
    } else if matching {
        CheckedPin::Present
    } else {
        CheckedPin::Mismatch
    }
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

fn same_retirement_oid(actual: &[u8], expected: &[u8]) -> (same: bool)
    ensures same == (actual@ =~= expected@),
{
    if actual.len() != expected.len() {
        return false;
    }
    let mut i = 0;
    while i < actual.len()
        invariant
            i <= actual.len(),
            actual@.len() == expected@.len(),
            forall |j: int| 0 <= j < i ==> actual@[j] == expected@[j],
        decreases actual.len() - i,
    {
        if actual[i] != expected[i] {
            return false;
        }
        i += 1;
    }
    true
}

// Git authenticates the lock blob. Rust streams the original rows and the
// deleted rows in file order, including their original line endings.
pub fn reviewed_archive_removal(
    lock: &[u8], current_lock: &[u8], previous_lock: &[u8],
    removed_tools: bool,
    inventory: &[u8], expected_inventory: &[u8],
    removed: &[u8], expected_removed: &[u8],
) -> (matches: bool)
    ensures
        matches == (if lock@ =~= current_lock@ || lock@ =~= previous_lock@ {
            removed_tools && inventory@ =~= expected_inventory@ && removed@ =~= expected_removed@
        } else {
            !removed_tools
        }),
{
    if same_retirement_oid(lock, current_lock) || same_retirement_oid(lock, previous_lock) {
        removed_tools && same_retirement_oid(inventory, expected_inventory)
            && same_retirement_oid(removed, expected_removed)
    } else {
        !removed_tools
    }
}

// The caller reads commit metadata from GitHub and supplies full Git object IDs.
pub fn reviewed_retirement_merge(
    parents: usize,
    second_parent: &[u8],
    head: &[u8],
    first_parent_tree: &[u8],
    base_tree: &[u8],
    merge_tree: &[u8],
    result_tree: &[u8],
) -> (matches: bool)
    ensures
        matches == (parents == 2 && second_parent@ =~= head@
            && first_parent_tree@ =~= base_tree@ && merge_tree@ =~= result_tree@),
{
    parents == 2 && same_retirement_oid(second_parent, head)
        && same_retirement_oid(first_parent_tree, base_tree)
        && same_retirement_oid(merge_tree, result_tree)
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
