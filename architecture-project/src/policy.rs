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
}
