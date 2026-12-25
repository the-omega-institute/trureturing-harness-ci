#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

verus! {

/// Compare the complete observed byte slices without path normalization.
pub fn same_bytes(left: &[u8], right: &[u8]) -> (equal: bool)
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

#[derive(Debug, PartialEq, Eq)]
pub enum ArchitectureInput {
    Candidate,
    CheckoutFile,
    Issued,
}

pub fn architecture_input(candidate: bool, checkout_file: bool) -> (input: ArchitectureInput)
    ensures
        (input is Candidate) == candidate,
        (input is CheckoutFile) == (!candidate && checkout_file),
        (input is Issued) == (!candidate && !checkout_file),
{
    if candidate {
        ArchitectureInput::Candidate
    } else if checkout_file {
        ArchitectureInput::CheckoutFile
    } else {
        ArchitectureInput::Issued
    }
}

pub type RegisteredName = &'static str;

pub const ARCHITECTURE_PROJECT: RegisteredName =
    "tools/tests/StrataLint.ArchitectureTests/StrataLint.ArchitectureTests.csproj";
pub const ARCHITECTURE_DLL: RegisteredName = "StrataLint.ArchitectureTests.dll";

pub fn project_test_assembly(project: &[u8], count: usize, option: &[u8], has_filter: bool)
    -> (assembly: Option<RegisteredName>)
    ensures assembly == if project@ == ARCHITECTURE_PROJECT.spec_bytes() &&
        (count == 1 || (count == 3 && option@ == "--filter".spec_bytes() && has_filter)) {
        Some(ARCHITECTURE_DLL)
    } else { None },
{
    if same_bytes(project, ARCHITECTURE_PROJECT.as_bytes())
        && (count == 1 || (count == 3 && same_bytes(option, "--filter".as_bytes()) && has_filter))
    {
        Some(ARCHITECTURE_DLL)
    } else {
        None
    }
}

pub fn prepared_project_path(name: &[u8]) -> (project: Option<RegisteredName>)
    ensures project == if name@ == ARCHITECTURE_DLL.spec_bytes() {
        Some(ARCHITECTURE_PROJECT)
    } else { None },
{
    if same_bytes(name, ARCHITECTURE_DLL.as_bytes()) {
        Some(ARCHITECTURE_PROJECT)
    } else {
        None
    }
}

/// A failed VSTest process supplies the final status. Only success admits the TRX reader.
pub fn test_failure(code: Option<i32>) -> (failure: Option<i32>)
    ensures
        failure.is_none() == (code == Some(0i32)),
        code.is_none() ==> failure == Some(2i32),
        code.is_some() && code != Some(0i32) ==> failure == code,
{
    match code {
        Some(0) => None,
        Some(status) => Some(status),
        None => Some(2),
    }
}

/// A single xUnit case. Theory rows can share the same method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity<'a> {
    pub assembly: &'a str,
    pub class_name: &'a str,
    pub method_name: &'a str,
    pub display_name: &'a str,
    pub test_id: &'a str,
}

pub open spec fn same_method(a: Identity, b: Identity) -> bool {
    a.assembly.spec_bytes() == b.assembly.spec_bytes() &&
    a.class_name.spec_bytes() == b.class_name.spec_bytes() &&
    a.method_name.spec_bytes() == b.method_name.spec_bytes()
}

fn matches_method(a: &Identity, b: &Identity) -> (yes: bool)
    ensures yes == same_method(*a, *b)
{
    same_bytes(a.assembly.as_bytes(), b.assembly.as_bytes()) &&
    same_bytes(a.class_name.as_bytes(), b.class_name.as_bytes()) &&
    same_bytes(a.method_name.as_bytes(), b.method_name.as_bytes())
}

pub(crate) fn matches_next(plan: &[Identity], offset: usize, b: &Identity) -> (yes: bool)
    ensures yes == (offset < plan.len()
        && same_method(plan@[offset as int], *b)
        && plan@[offset as int].display_name.spec_bytes() == b.display_name.spec_bytes()
        && plan@[offset as int].test_id.spec_bytes() == b.test_id.spec_bytes())
{
    if offset >= plan.len() { return false; }
    let a = &plan[offset];
    matches_method(a, b) &&
    same_bytes(a.display_name.as_bytes(), b.display_name.as_bytes()) &&
    same_bytes(a.test_id.as_bytes(), b.test_id.as_bytes())
}

pub open spec fn first(rows: Seq<Identity>, i: int) -> bool {
    forall|j:int| 0 <= j < i ==> !same_method(#[trigger] rows[j], rows[i])
}

fn first_row(rows: &[Identity], i: usize) -> (yes: bool)
    requires i < rows.len(),
    ensures yes == first(rows@, i as int)
{
    let mut j = 0usize;
    while j < i
        invariant j <= i < rows.len(),
            forall|k:int| 0 <= k < j ==> !same_method(#[trigger] rows@[k], rows@[i as int]),
        decreases i - j,
    {
        if matches_method(&rows[j], &rows[i]) { return false; }
        j += 1;
    }
    true
}

pub open spec fn distinct(rows: Seq<Identity>, n: nat) -> nat
    decreases n,
{
    if n == 0 { 0 } else {
        distinct(rows, (n-1) as nat) + if first(rows, n-1) { 1nat } else { 0nat }
    }
}

pub(crate) fn methods(rows: &[Identity]) -> (count: usize)
    ensures count == distinct(rows@, rows.len() as nat),
        count <= rows.len(), rows.len() > 0 ==> count > 0,
{
    let mut i = 0usize;
    let mut n = 0usize;
    while i < rows.len()
        invariant n <= i <= rows.len(), i > 0 ==> n > 0,
            n == distinct(rows@, i as nat),
        decreases rows.len() - i,
    {
        if first_row(rows, i) { n += 1; }
        i += 1;
    }
    n
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome { Passed, Failed, Skipped, Error }

pub(crate) fn executed(state: Outcome) -> (done: bool)
    ensures done == (state is Passed || state is Failed)
{
    matches!(state, Outcome::Passed | Outcome::Failed)
}

pub open spec fn occurs(rows: Seq<Outcome>, n: int, value: Outcome) -> bool {
    exists|j:int| 0 <= j < n && #[trigger] rows[j] == value
}

/// A failed test process returns before the unresolved hang check. Incomplete
/// runs and infrastructure failures cannot be classified as assertion results.
pub(crate) fn execution_exit(expected: usize, rows: &[Outcome]) -> (exit: Option<i32>)
    ensures
        exit.is_none() == (expected == 0 || rows.len() != expected),
        expected > 0 && rows.len() == expected ==> exit == Some(
            if occurs(rows@, rows.len() as int, Outcome::Error) { 2i32 }
            else if occurs(rows@, rows.len() as int, Outcome::Failed) { 1i32 }
            else if occurs(rows@, rows.len() as int, Outcome::Skipped) { 2i32 }
            else { 0i32 }),
        (exit == Some(0i32)) == (expected != 0 && rows.len() == expected &&
            forall|j:int| 0 <= j < rows.len() ==> #[trigger] rows@[j] == Outcome::Passed),
{
    if expected == 0 || expected != rows.len() { return None; }
    let mut i = 0usize;
    let mut skipped = false;
    let mut failed = false;
    while i < rows.len()
        invariant i <= rows.len(), expected > 0, expected == rows.len(),
            failed == occurs(rows@, i as int, Outcome::Failed),
            skipped == occurs(rows@, i as int, Outcome::Skipped),
            !occurs(rows@, i as int, Outcome::Error),
        decreases rows.len() - i,
    {
        match rows[i] {
            Outcome::Passed => (),
            Outcome::Failed => failed = true,
            Outcome::Skipped => skipped = true,
            Outcome::Error => return Some(2),
        }
        i += 1;
    }
    Some(if failed { 1 } else if skipped { 2 } else { 0 })
}
}
