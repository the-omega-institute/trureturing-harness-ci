#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {
pub open spec fn at(output: Seq<u8>, marker: Seq<u8>, i: int) -> bool {
    0 <= i && i + marker.len() <= output.len()
        && forall|j: int| 0 <= j < marker.len() ==> #[trigger] output[i + j] == marker[j]
}

fn matches_at(output: &[u8], marker: &[u8], i: usize) -> (found: bool)
    requires i + marker.len() <= output.len(),
    ensures found == at(output@, marker@, i as int),
{
    let mut j = 0;
    while j < marker.len()
        invariant
            i + marker.len() <= output.len(), j <= marker.len(),
            forall|k: int| 0 <= k < j ==> #[trigger] output@[i + k] == marker@[k],
        decreases marker.len() - j,
    {
        if output[i + j] != marker[j] {
            assert(!at(output@, marker@, i as int));
            return false;
        }
        j += 1;
    }
    true
}
pub fn exact(actual: &[u8], expected: &[u8]) -> (ok: bool)
    ensures ok == (actual.len() == expected.len() && at(actual@, expected@, 0)),
{
    actual.len() == expected.len() && matches_at(actual, expected, 0)
}

pub fn contains(text: &[u8], part: &[u8]) -> (ok: bool)
    ensures ok == exists|i: int| at(text@, part@, i),
{
    let mut i = 0;
    while part.len() <= text.len() - i
        invariant
            i <= text.len(),
            forall|k: int| k < i ==> !at(text@, part@, k),
        decreases text.len() - i,
    {
        if matches_at(text, part, i) {
            assert(at(text@, part@, i as int));
            return true;
        }
        assert(part.len() > 0);
        i += 1;
    }
    false
}

pub fn transparent(expected: i32, status: i32, child: u32, reported: Option<u32>,
    args: bool, stderr: usize) -> (ok: bool)
    ensures ok == (status == expected && reported == Some(child) && args && stderr == 0),
{
    expected == status && reported == Some(child) && args && stderr == 0
}

pub fn observed(expected: i32, status: i32, records: usize, traceback: bool) -> (ok: bool)
    ensures ok == (status == expected && records > 0 && !traceback),
{
    status == expected && records != 0 && !traceback
}

#[allow(clippy::too_many_arguments)]
pub fn memory(current: Option<i64>, unlimited: bool, swap: Option<i64>, oom: Option<i64>,
              kills: Option<i64>, some10: bool, some300: bool, full: Option<i64>) -> (ok: bool)
    ensures ok == (current == Some(1234i64) && unlimited && swap == Some(12i64) && oom == Some(2i64) &&
        kills == Some(1i64) && some10 && some300 && full == Some(5i64)),
{
    current == Some(1234) && unlimited && swap == Some(12) && oom == Some(2) &&
        kills == Some(1) && some10 && some300 && full == Some(5)
}

// Require the four exact source fields and forbid any unrequested fifth field.
pub fn dispatch(literal: bool, fields: usize, operation: bool, target: bool,
                merge: bool, identity: bool, flag: bool) -> (ok: bool)
    ensures ok == (operation && target && merge && identity &&
        (if literal { fields == 5 && flag } else { fields == 4 && !flag })),
{
    operation && target && merge && identity && flag == literal &&
        fields == (if literal { 5 } else { 4 })
}

pub fn redaction(leak: bool, reason: bool, require_sampler: bool, joined: bool) -> (ok: bool)
    ensures ok == (!leak && reason && (require_sampler ==> joined)),
{
    !leak && reason && (!require_sampler || joined)
}

pub fn denied(installed: bool, redacted: bool, early: bool, reader_done: bool) -> (ok: bool)
    ensures ok == (redacted && (installed ==> early && reader_done)),
{
    redacted && (!installed || (early && reader_done))
}

pub fn no_stale_signal(group_calls: usize, stopped: usize, pid_calls: usize) -> (ok: bool)
    ensures ok == (group_calls == 0 && stopped == 0 && pid_calls == 0),
{
    group_calls == 0 && stopped == 0 && pid_calls == 0
}

pub fn startup_rollback(raised: bool, returned: bool, gone: bool) -> (ok: bool)
    ensures ok == (raised && returned && gone),
{
    raised && returned && gone
}

pub fn console(status: i32, stderr: usize, sender: Option<u32>, newline: bool) -> (ok: bool)
    ensures ok == (status == 7 && stderr == 0 && sender == Some(123u32) && newline),
{
    status == 7 && stderr == 0 && sender == Some(123) && newline
}

pub fn business(cancel: bool, code: i32, sampler_done: bool, reader_done: bool,
                joined: bool, gone: bool, one_usr1: bool) -> (ok: bool)
    ensures ok == ((if cancel { code == 19 } else { code == 7 }) &&
        sampler_done && reader_done && joined && gone && one_usr1),
{
    code == (if cancel { 19 } else { 7 }) && sampler_done && reader_done &&
        joined && gone && one_usr1
}

pub fn detached(privileged: bool, joins: usize, stopped: bool, memory: bool) -> (ok: bool)
    ensures ok == (joins > 0 && (privileged ==> stopped) && memory),
{
    joins != 0 && (!privileged || stopped) && memory
}

pub fn reaped(worker: u32, tracer: u32, absent: bool) -> (ok: bool)
    ensures ok == (worker != tracer && absent),
{
    worker != tracer && absent
}

pub fn exit_code(failures: usize, errors: usize) -> (code: u8)
    ensures
        (code == 0) == (failures == 0 && errors == 0),
        (code == 1) == (failures > 0 || errors > 0),
{
    if failures > 0 || errors > 0 { 1 } else { 0 }
}

// A diagnostic stream failure overrides every ordinary runner outcome.
pub fn reported_exit(outcome: Option<u8>) -> (code: u8)
    ensures
        outcome.is_none() ==> code == 120,
        outcome.is_some() ==> code == outcome.unwrap(),
{
    outcome.unwrap_or(120)
}

pub const DASH: u8 = 45;
pub const HELP: u8 = 104;
pub const SPACE: u8 = 32;

// A recognized option or attached -h argument wins over the embedded-space
// and negative-number exceptions. Name lookup and Unicode digits are inputs.
pub fn option_value(arg: &[u8], known_name: bool, decimal: bool) -> (accepted: bool)
    ensures
        accepted == (arg.len() <= 1 || arg@[0] != DASH ||
            (!known_name && arg@[1] != HELP &&
                (decimal || exists|i: int| 0 <= i < arg.len() && arg@[i] == SPACE))),
{
    if arg.len() <= 1 || arg[0] != DASH {
        return true;
    }
    if known_name || arg[1] == HELP {
        return false;
    }
    if decimal {
        return true;
    }
    let mut i = 0;
    while i < arg.len()
        invariant
            i <= arg.len(), 1 < arg.len(), arg@[0] == DASH, arg@[1] != HELP,
            !known_name, !decimal,
            forall|k: int| 0 <= k < i ==> #[trigger] arg@[k] != SPACE,
        decreases arg.len() - i,
    {
        if arg[i] == SPACE {
            assert(arg@[i as int] == SPACE);
            return true;
        }
        i += 1;
    }
    false
}
}
