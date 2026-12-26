//! Shared VSTest comparisons, followed by the policy for this one selector.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

#[allow(dead_code)]
#[path = "../../repository-contract-project/src/policy.rs"]
mod expressions;
use expressions::same_bytes;
pub(crate) use expressions::{Comparison, FastFilter, Join, accepts, combine, reduce_before};

verus! {

pub type ProjectPath = &'static str;
pub const PROJECT: ProjectPath =
    "tools/tests/StrataLint.Runtime.Tests/StrataLint.Runtime.Tests.csproj";

pub fn installed(path: &[u8], count: usize, flag: &[u8], filter: bool) -> (ok: bool)
    ensures ok == (path@ == PROJECT.spec_bytes() &&
        (count == 1 || (count == 3 && flag@ == "--filter".spec_bytes() && filter)))
{
    same_bytes(path, PROJECT.as_bytes()) &&
        (count == 1 || (count == 3 && same_bytes(flag, "--filter".as_bytes()) && filter))
}

/// A failed execution wins over evidence verification. Guarded rows count
/// toward selection but never toward executed tests or accepted evidence.
pub fn verdict(selected: usize, total: usize, passed: usize, failed: usize, guarded: usize) -> (code: u8)
    ensures
        (code == 0) == (selected > 0 && total == selected && passed == total
            && failed == 0 && guarded == 0),
        (code == 1) == (total == selected && failed > 0 && passed + failed + guarded == total),
        code <= 2,
{
    if selected != total || guarded > total {
        return 2;
    }
    let executed = total - guarded;
    let result = expressions::verdict(executed, executed, passed, failed);
    if result == 0 && guarded > 0 { 2 } else { result }
}

/// Bound each channel before publishing even part of an oversized read.
pub fn fits(previous: usize, chunk: usize, maximum: usize) -> (ok: bool)
    ensures ok == (previous + chunk <= maximum),
{
    previous <= maximum && chunk <= maximum - previous
}

pub fn startup_tag(in_start: bool, memory: bool) -> (tagged: bool)
    ensures tagged == (in_start && !memory)
{
    in_start && !memory
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stop { Running, Caller, Deadline }

/// A caller request takes precedence even at the deadline.
pub fn interruption(caller: bool, expired: bool) -> (stop: Stop)
    ensures
        (stop is Caller) == caller,
        (stop is Deadline) == (!caller && expired),
        (stop is Running) == (!caller && !expired),
{
    if caller { Stop::Caller } else if expired { Stop::Deadline } else { Stop::Running }
}

pub fn classify_guard(skippable: bool, timeout: bool) -> (skip: bool)
    ensures skip == (skippable && timeout)
{
    skippable && timeout
}

pub fn completed(exit: bool, stdout: bool, stderr: bool, stdin: bool) -> (done: bool)
    ensures done == (exit && stdout && stderr && stdin)
{
    exit && stdout && stderr && stdin
}

pub fn preserve_exit(exited: bool, input_io_error: bool) -> (ignore: bool)
    ensures ignore == (exited && input_io_error)
{
    exited && input_io_error
}

pub fn bounded_result(bytes: usize, limit: usize, exceeded: bool,
    exact: bool, forwarded: usize) -> (ok: bool)
    ensures ok == (forwarded <= limit &&
        ((bytes > limit && exceeded) || (bytes <= limit && !exceeded && exact))),
{
    forwarded <= limit && if bytes > limit { exceeded } else { !exceeded && exact }
}
}
