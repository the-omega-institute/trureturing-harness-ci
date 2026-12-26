//! Decisions over authenticated Lean fields and fresh fixture observations.
#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case { Budget, Candidate }

pub fn budget(cutoff: i32, floor: i32) -> (failure: Option<(i32, i32)>)
    ensures
        failure.is_none() == (cutoff == 21600 && floor == 300),
        cutoff != 21600 ==> failure == Some((21600i32, cutoff)),
        cutoff == 21600 && floor != 300 ==> failure == Some((300i32, floor)),
{
    if cutoff != 21600 { Some((21600, cutoff)) }
    else if floor != 300 { Some((300, floor)) }
    else { None }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Init, Write, Declared, Read, Violation, Add, Rewrite, Clean, Delete, Empty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next { Run(Step), Pass, Exit, Single, Nonempty }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitFault { Launch, Timeout, Invalid, Decoder }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitResult { LaunchFailed, InventoryTimeout, SetupTimeout, InvalidOperation, DecoderFallback }

pub fn git_result(step: Step, fault: GitFault) -> (result: GitResult)
    ensures
        result is LaunchFailed <==> fault is Launch,
        result is InvalidOperation <==> fault is Invalid,
        result is DecoderFallback <==> fault is Decoder,
        result is SetupTimeout <==> fault is Timeout && (step is Init || step is Add),
        result is InventoryTimeout <==> fault is Timeout && !(step is Init || step is Add),
{
    match fault {
        GitFault::Launch => GitResult::LaunchFailed,
        GitFault::Invalid => GitResult::InvalidOperation,
        GitFault::Decoder => GitResult::DecoderFallback,
        GitFault::Timeout => match step {
            Step::Init | Step::Add => GitResult::SetupTimeout,
            _ => GitResult::InventoryTimeout,
        },
    }
}

// Declared path equality and Read text equality must succeed before continuing.
// These use the architecture-policy byte and ordered collection comparators.
pub fn advance(step: Step, exit: i32, count: usize) -> (next: Next)
    ensures
        (next is Pass) == (step is Empty && count == 0),
        (next is Exit) == ((step is Init || step is Add) && exit != 0),
        (next is Single) == ((step is Read || step is Violation) && count != 1),
        (next is Nonempty) == ((step is Clean || step is Empty) && count != 0),
        next is Run ==> match step {
            Step::Init => next == Next::Run(Step::Write),
            Step::Write => next == Next::Run(Step::Declared),
            Step::Declared => next == Next::Run(Step::Read),
            Step::Read => next == Next::Run(Step::Violation),
            Step::Violation => next == Next::Run(Step::Add),
            Step::Add => next == Next::Run(Step::Rewrite),
            Step::Rewrite => next == Next::Run(Step::Clean),
            Step::Clean => next == Next::Run(Step::Delete),
            Step::Delete => next == Next::Run(Step::Empty),
            Step::Empty => false,
        },
{
    use Step::*;
    match step {
        Init if exit != 0 => Next::Exit,
        Add if exit != 0 => Next::Exit,
        Read if count != 1 => Next::Single,
        Violation if count != 1 => Next::Single,
        Clean if count != 0 => Next::Nonempty,
        Empty if count != 0 => Next::Nonempty,
        Init => Next::Run(Write),
        Write => Next::Run(Declared),
        Declared => Next::Run(Read),
        Read => Next::Run(Violation),
        Violation => Next::Run(Add),
        Add => Next::Run(Rewrite),
        Rewrite => Next::Run(Clean),
        Clean => Next::Run(Delete),
        Delete => Next::Run(Empty),
        Empty => Next::Pass,
    }
}

pub fn declared(path: &[u8], prefix: &[u8]) -> (selected: bool)
    ensures selected == (path.len() >= prefix.len()
        && path@.subrange(0, prefix.len() as int) == prefix@),
{
    if path.len() < prefix.len() { return false; }
    let mut i = 0;
    while i < prefix.len()
        invariant
            i <= prefix.len(), prefix.len() <= path.len(),
            forall|j:int| 0 <= j < i ==> #[trigger] path@[j] == prefix@[j],
        decreases prefix.len() - i,
    {
        if path[i] != prefix[i] {
            assert(path@.subrange(0, prefix.len() as int)[i as int] != prefix@[i as int]);
            return false;
        }
        i += 1;
    }
    assert(path@.subrange(0, prefix.len() as int) =~= prefix@);
    true
}

pub fn retry(attempt: u32, denied: bool) -> (again: bool)
    ensures again == (attempt < 40 && !denied),
{ !denied && attempt < 40 }

pub fn int32_literal(is_static: bool, literal: bool, tag: u16) -> (valid: bool)
    ensures valid == (is_static && literal && tag == 8),
{ is_static && literal && tag == 8 }

fn same(a: &str, b: &str) -> (ok: bool)
    ensures ok == (a.spec_bytes() == b.spec_bytes()),
{
    let left = a.as_bytes();
    let right = b.as_bytes();
    assert(left@.subrange(0, left.len() as int) =~= left@);
    left.len() == right.len() && declared(left, right)
}

pub fn trusted(digest: &str, pins: &[&str]) -> (ok: bool)
    ensures ok == (exists|j: int| 0 <= j < pins.len()
        && (#[trigger] pins@[j]).spec_bytes() == digest.spec_bytes()),
{
    let mut i = 0;
    while i < pins.len()
        invariant
            i <= pins.len(),
            forall|j: int| 0 <= j < i ==>
                (#[trigger] pins@[j]).spec_bytes() != digest.spec_bytes(),
        decreases pins.len() - i,
    {
        if same(pins[i], digest) { return true; }
        i += 1;
    }
    false
}

// SHA-256 of the inert table projections of the three issued #839 members.
// Only metadata is evaluated against these pins. The PE reader keeps its own.
pub type MetadataPin = &'static str;
pub const LINUX_X64: MetadataPin = "8f8d137fdbf3540ed3409521977fba5d5f436bcd9c0cf01d5822646217b2f98c";
pub const LINUX_ARM64: MetadataPin = "218ceb65a87d813fcfb93d4ce958c7fdd427a8f34aaeee6b1fd33f142053e2d6";
pub const MACOS_ARM64: MetadataPin = "4ac22288a2e5513c1b99e29b7025999a983f653f3d3fc826fee6dea64126a246";

pub fn trusted_metadata(digest: &str) -> (ok: bool)
    ensures ok == (
        digest.spec_bytes() == LINUX_X64.spec_bytes()
        || digest.spec_bytes() == LINUX_ARM64.spec_bytes()
        || digest.spec_bytes() == MACOS_ARM64.spec_bytes()
    ),
{
    same(digest, LINUX_X64) || same(digest, LINUX_ARM64) || same(digest, MACOS_ARM64)
}

pub fn policy_type(namespace: &str, name: &str) -> (selected: bool)
    ensures selected == (
        namespace.spec_bytes() == "StrataLint.EngineeringScope".spec_bytes()
        && name.spec_bytes() == "LeanCacheBudgetPolicy".spec_bytes()
    ),
{
    same(namespace, "StrataLint.EngineeringScope") && same(name, "LeanCacheBudgetPolicy")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field { Cutoff, Floor }

pub fn matches_field(name: &str, field: Field) -> (selected: bool)
    ensures selected == match field {
        Field::Cutoff => name.spec_bytes() == "DefaultProvisionBudgetSeconds".spec_bytes(),
        Field::Floor => name.spec_bytes() == "MinimumConfigurableBudgetSeconds".spec_bytes(),
    },
{
    match field {
        Field::Cutoff => same(name, "DefaultProvisionBudgetSeconds"),
        Field::Floor => same(name, "MinimumConfigurableBudgetSeconds"),
    }
}

} // verus!
