#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub enum RestoreOutcome { Success, Timeout, Cancelled, Failure }

pub fn restore_outcome(code: u8) -> (outcome: RestoreOutcome)
    ensures
        (outcome is Success) == (code == 0),
        (outcome is Timeout) == (code == 124 || code == 137),
        (outcome is Cancelled) == (code == 130 || code == 143),
        (outcome is Failure) == (code != 0 && code != 124 && code != 137 && code != 130 && code != 143),
{
    match code {
        0 => RestoreOutcome::Success,
        124 | 137 => RestoreOutcome::Timeout,
        130 | 143 => RestoreOutcome::Cancelled,
        _ => RestoreOutcome::Failure,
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

pub fn current_work(current: bool, report_scope: bool, delta_scope: bool) -> (plan: (bool, bool, bool))
    ensures
        plan.0 == (current && report_scope),
        plan.1 == (current && report_scope && delta_scope),
        plan.2 == (current && delta_scope),
{
    let report = current && report_scope;
    let source_delta = current && delta_scope;
    (report, report && source_delta, source_delta)
}
}
