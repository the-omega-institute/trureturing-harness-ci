#![allow(unexpected_cfgs)]
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::string::StringSliceAdditionalSpecFns;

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

pub const TEST_EVIDENCE_PROJECT: &'static str =
    "tools/tests/StrataLint.TestEvidence.Tests/StrataLint.TestEvidence.Tests.csproj";
pub const ENGINEERING_PROJECT: &'static str =
    "tools/tests/StrataLint.Engineering.Tests/StrataLint.Engineering.Tests.csproj";
pub const CONFIGURATION_PROJECT: &'static str =
    "tools/tests/StrataLint.Configuration.Tests/StrataLint.Configuration.Tests.csproj";
pub const RUNTIME_PROJECT: &'static str =
    "tools/tests/StrataLint.Runtime.Tests/StrataLint.Runtime.Tests.csproj";
pub const RUNTIME_DLL: &'static str = "StrataLint.Runtime.Tests.dll";
pub const FILEMAP_PROJECT: &'static str =
    "tools/tests/StrataLint.FileMap.Tests/StrataLint.FileMap.Tests.csproj";
pub const FILEMAP_DLL: &'static str = "StrataLint.FileMap.Tests.dll";
pub const REPOSITORY_FILEMAP_PROJECT: &'static str =
    "tools/tests/StrataLint.RepositoryFileMap.Tests/StrataLint.RepositoryFileMap.Tests.csproj";
pub const REPOSITORY_FILEMAP_DLL: &'static str = "StrataLint.RepositoryFileMap.Tests.dll";
pub const RULES_PROJECT: &'static str =
    "tools/tests/StrataLint.Rules.Tests/StrataLint.Rules.Tests.csproj";
pub const RULES_DLL: &'static str = "StrataLint.Rules.Tests.dll";
pub const REPOSITORY_CONTRACT_PROJECT: &'static str =
    "tools/tests/StrataLint.RepositoryContract.Tests/StrataLint.RepositoryContract.Tests.csproj";
pub const REPOSITORY_CONTRACT_DLL: &'static str = "StrataLint.RepositoryContract.Tests.dll";
pub const RESOURCE_OBSERVATION_PROJECT: &'static str =
    "tools/tests/StrataLint.ResourceObservation.Tests/StrataLint.ResourceObservation.Tests.csproj";
pub const RESOURCE_OBSERVATION_DLL: &'static str = "StrataLint.ResourceObservation.Tests.dll";
pub const REPOSITORY_TOPOLOGY_PROJECT: &'static str =
    "tools/tests/StrataLint.RepositoryTopology.Tests/StrataLint.RepositoryTopology.Tests.csproj";
pub const REPOSITORY_TOPOLOGY_DLL: &'static str = "StrataLint.RepositoryTopology.Tests.dll";
pub const REPORT_SUPERVISOR_PROJECT: &'static str =
    "tools/tests/StrataLint.ReportSupervisor.Tests/StrataLint.ReportSupervisor.Tests.csproj";
pub const REPORT_SUPERVISOR_DLL: &'static str = "StrataLint.ReportSupervisor.Tests.dll";
pub const HEADER_SCRIPT_PROJECT: &'static str =
    "tools/tests/StrataLint.HeaderScript.Tests/StrataLint.HeaderScript.Tests.csproj";
pub const HEADER_SCRIPT_DLL: &'static str = "StrataLint.HeaderScript.Tests.dll";
pub const INSTRUCTION_CONTRACT_PROJECT: &'static str =
    "tools/tests/StrataLint.InstructionContract.Tests/StrataLint.InstructionContract.Tests.csproj";
pub const INSTRUCTION_CONTRACT_DLL: &'static str = "StrataLint.InstructionContract.Tests.dll";
pub const CACHE_PROJECT: &'static str =
    "tools/tests/StrataLint.Cache.Tests/StrataLint.Cache.Tests.csproj";
pub const CACHE_DLL: &'static str = "StrataLint.Cache.Tests.dll";
pub const NATIVE_CACHE_PROJECT: &'static str =
    "tools/tests/StrataLint.Cache.Native.Tests/StrataLint.Cache.Native.Tests.csproj";
pub const NATIVE_CACHE_DLL: &'static str = "StrataLint.Cache.Native.Tests.dll";
pub const RELEASE_CACHE_PROJECT: &'static str =
    "tools/tests/StrataLint.Cache.Release.Tests/StrataLint.Cache.Release.Tests.csproj";
pub const RELEASE_CACHE_DLL: &'static str = "StrataLint.Cache.Release.Tests.dll";
pub const PLAYBOOK_SCRIPT_PROJECT: &'static str =
    "tools/tests/StrataLint.PlaybookScript.Tests/StrataLint.PlaybookScript.Tests.csproj";
pub const PLAYBOOK_SCRIPT_DLL: &'static str = "StrataLint.PlaybookScript.Tests.dll";
pub const DECLARED_TEMPLATE_PROJECT: &'static str =
    "tools/tests/StrataLint.DeclaredTemplate.Tests/StrataLint.DeclaredTemplate.Tests.csproj";
pub const DECLARED_TEMPLATE_DLL: &'static str = "StrataLint.DeclaredTemplate.Tests.dll";
pub const CLI_INTEGRATION_PROJECT: &'static str =
    "tools/tests/StrataLint.CliIntegration.Tests/StrataLint.CliIntegration.Tests.csproj";
pub const CLI_INTEGRATION_DLL: &'static str = "StrataLint.CliIntegration.Tests.dll";
pub const LEAN_REPORT_SCRIPT_PROJECT: &'static str =
    "tools/tests/StrataLint.LeanReportScript.Tests/StrataLint.LeanReportScript.Tests.csproj";
pub const LEAN_REPORT_SCRIPT_DLL: &'static str = "StrataLint.LeanReportScript.Tests.dll";
pub const WORKTREE_CONTRACT_PROJECT: &'static str =
    "tools/tests/StrataLint.WorktreeContract.Tests/StrataLint.WorktreeContract.Tests.csproj";
pub const WORKTREE_CONTRACT_DLL: &'static str = "StrataLint.WorktreeContract.Tests.dll";
pub const WORKFLOW_SCRIPT_PROJECT: &'static str =
    "tools/tests/StrataLint.WorkflowScript.Tests/StrataLint.WorkflowScript.Tests.csproj";
pub const WORKFLOW_SCRIPT_DLL: &'static str = "StrataLint.WorkflowScript.Tests.dll";
pub const SCRIPT_TESTS_PROJECT: &'static str =
    "tools/tests/StrataLint.ScriptTests/StrataLint.ScriptTests.csproj";
pub const SCRIPT_TESTS_DLL: &'static str = "StrataLint.ScriptTests.dll";
pub const CORE_TESTS_PROJECT: &'static str =
    "tools/tests/StrataLint.Tests/StrataLint.Tests.csproj";
pub const CORE_TESTS_DLL: &'static str = "StrataLint.Tests.dll";
pub const LEAN_TESTS_PROJECT: &'static str =
    "tools/tests/StrataLint.Lean.Tests/StrataLint.Lean.Tests.csproj";
pub const LEAN_TESTS_DLL: &'static str = "StrataLint.Lean.Tests.dll";
pub const ARCHITECTURE_PROJECT: &'static str =
    "tools/tests/StrataLint.ArchitectureTests/StrataLint.ArchitectureTests.csproj";
pub const ARCHITECTURE_DLL: &'static str = "StrataLint.ArchitectureTests.dll";
pub const LEAN_CACHE_SCRIPT_PROJECT: &'static str =
    "tools/tests/StrataLint.LeanCacheScript.Tests/StrataLint.LeanCacheScript.Tests.csproj";
pub const LEAN_CACHE_SCRIPT_DLL: &'static str = "StrataLint.LeanCacheScript.Tests.dll";
pub const TRUTH_PROJECT: &'static str =
    "tools/tests/Trureturing.Truth.Tests/Trureturing.Truth.Tests.csproj";
pub const TRUTH_DLL: &'static str = "Trureturing.Truth.Tests.dll";
pub const SCRIBE_PROJECT: &'static str =
    "tools/tests/StrataLint.Scribe.Tests/StrataLint.Scribe.Tests.csproj";
pub const SCRIBE_DLL: &'static str = "StrataLint.Scribe.Tests.dll";
pub const ENGINE_PROJECT: &'static str =
    "tools/tests/StrataLint.Engine.Tests/StrataLint.Engine.Tests.csproj";
pub const ENGINE_DLL: &'static str = "StrataLint.Engine.Tests.dll";
pub const REPOSITORY_CONFIGURATION_PROJECT: &'static str =
    "tools/tests/StrataLint.RepositoryConfiguration.Tests/StrataLint.RepositoryConfiguration.Tests.csproj";
pub const REPOSITORY_CONFIGURATION_DLL: &'static str = "StrataLint.RepositoryConfiguration.Tests.dll";
pub const CONFIGURATION_DLL: &'static str = "StrataLint.Configuration.Tests.dll";
pub const TEST_EVIDENCE_DLL: &'static str = "StrataLint.TestEvidence.Tests.dll";
pub const ENGINEERING_DLL: &'static str = "StrataLint.Engineering.Tests.dll";

pub fn solution_project_tests_accepted(filtered: bool, code: i32, stdout: &[u8], stderr: &[u8])
    -> (accepted: bool)
    ensures accepted == (code == 0 || (filtered && code == 2 && stdout@.len() == 0
        && stderr@ == "TEST_EVIDENCE_FAILED dotnet test executed zero tests\n".spec_bytes())),
{
    code == 0 || (filtered && code == 2 && stdout.len() == 0
        && selftest_bytes_equal(stderr, "TEST_EVIDENCE_FAILED dotnet test executed zero tests\n".as_bytes()))
}

pub fn project_test_assembly(project: &[u8], count: usize, option: &[u8], has_filter: bool)
    -> (assembly: Option<&'static str>)
    ensures
        assembly == if count == 1 || (count == 3 && option@ == "--filter".spec_bytes() && has_filter) {
            if project@ == TEST_EVIDENCE_PROJECT.spec_bytes() {
                Some(TEST_EVIDENCE_DLL)
            } else if project@ == ENGINEERING_PROJECT.spec_bytes() {
                Some(ENGINEERING_DLL)
            } else if project@ == CONFIGURATION_PROJECT.spec_bytes() {
                Some(CONFIGURATION_DLL)
            } else if project@ == RUNTIME_PROJECT.spec_bytes() {
                Some(RUNTIME_DLL)
            } else if project@ == FILEMAP_PROJECT.spec_bytes() {
                Some(FILEMAP_DLL)
            } else if project@ == REPOSITORY_FILEMAP_PROJECT.spec_bytes() {
                Some(REPOSITORY_FILEMAP_DLL)
            } else if project@ == RULES_PROJECT.spec_bytes() {
                Some(RULES_DLL)
            } else if project@ == REPOSITORY_CONTRACT_PROJECT.spec_bytes() {
                Some(REPOSITORY_CONTRACT_DLL)
            } else if project@ == RESOURCE_OBSERVATION_PROJECT.spec_bytes() {
                Some(RESOURCE_OBSERVATION_DLL)
            } else if project@ == REPOSITORY_TOPOLOGY_PROJECT.spec_bytes() {
                Some(REPOSITORY_TOPOLOGY_DLL)
            } else if project@ == REPORT_SUPERVISOR_PROJECT.spec_bytes() {
                Some(REPORT_SUPERVISOR_DLL)
            } else if project@ == HEADER_SCRIPT_PROJECT.spec_bytes() {
                Some(HEADER_SCRIPT_DLL)
            } else if project@ == INSTRUCTION_CONTRACT_PROJECT.spec_bytes() {
                Some(INSTRUCTION_CONTRACT_DLL)
            } else if project@ == CACHE_PROJECT.spec_bytes() {
                Some(CACHE_DLL)
            } else if project@ == NATIVE_CACHE_PROJECT.spec_bytes() {
                Some(NATIVE_CACHE_DLL)
            } else if project@ == RELEASE_CACHE_PROJECT.spec_bytes() {
                Some(RELEASE_CACHE_DLL)
            } else if project@ == PLAYBOOK_SCRIPT_PROJECT.spec_bytes() {
                Some(PLAYBOOK_SCRIPT_DLL)
            } else if project@ == DECLARED_TEMPLATE_PROJECT.spec_bytes() {
                Some(DECLARED_TEMPLATE_DLL)
            } else if project@ == CLI_INTEGRATION_PROJECT.spec_bytes() {
                Some(CLI_INTEGRATION_DLL)
            } else if project@ == LEAN_REPORT_SCRIPT_PROJECT.spec_bytes() {
                Some(LEAN_REPORT_SCRIPT_DLL)
            } else if project@ == WORKTREE_CONTRACT_PROJECT.spec_bytes() {
                Some(WORKTREE_CONTRACT_DLL)
            } else if project@ == WORKFLOW_SCRIPT_PROJECT.spec_bytes() {
                Some(WORKFLOW_SCRIPT_DLL)
            } else if project@ == SCRIPT_TESTS_PROJECT.spec_bytes() {
                Some(SCRIPT_TESTS_DLL)
            } else if project@ == CORE_TESTS_PROJECT.spec_bytes() {
                Some(CORE_TESTS_DLL)
            } else if project@ == LEAN_TESTS_PROJECT.spec_bytes() {
                Some(LEAN_TESTS_DLL)
            } else if project@ == ARCHITECTURE_PROJECT.spec_bytes() {
                Some(ARCHITECTURE_DLL)
            } else if project@ == LEAN_CACHE_SCRIPT_PROJECT.spec_bytes() {
                Some(LEAN_CACHE_SCRIPT_DLL)
            } else if project@ == TRUTH_PROJECT.spec_bytes() {
                Some(TRUTH_DLL)
            } else if project@ == SCRIBE_PROJECT.spec_bytes() {
                Some(SCRIBE_DLL)
            } else if project@ == ENGINE_PROJECT.spec_bytes() {
                Some(ENGINE_DLL)
            } else if project@ == REPOSITORY_CONFIGURATION_PROJECT.spec_bytes() {
                Some(REPOSITORY_CONFIGURATION_DLL)
            } else {
                None
            }
        } else {
            None
        },
{
    if count != 1 && !(count == 3 && selftest_bytes_equal(option, "--filter".as_bytes()) && has_filter) {
        return None;
    }
    if selftest_bytes_equal(project, TEST_EVIDENCE_PROJECT.as_bytes()) {
        Some(TEST_EVIDENCE_DLL)
    } else if selftest_bytes_equal(project, ENGINEERING_PROJECT.as_bytes()) {
        Some(ENGINEERING_DLL)
    } else if selftest_bytes_equal(project, CONFIGURATION_PROJECT.as_bytes()) {
        Some(CONFIGURATION_DLL)
    } else if selftest_bytes_equal(project, RUNTIME_PROJECT.as_bytes()) {
        Some(RUNTIME_DLL)
    } else if selftest_bytes_equal(project, FILEMAP_PROJECT.as_bytes()) {
        Some(FILEMAP_DLL)
    } else if selftest_bytes_equal(project, REPOSITORY_FILEMAP_PROJECT.as_bytes()) {
        Some(REPOSITORY_FILEMAP_DLL)
    } else if selftest_bytes_equal(project, RULES_PROJECT.as_bytes()) {
        Some(RULES_DLL)
    } else if selftest_bytes_equal(project, REPOSITORY_CONTRACT_PROJECT.as_bytes()) {
        Some(REPOSITORY_CONTRACT_DLL)
    } else if selftest_bytes_equal(project, RESOURCE_OBSERVATION_PROJECT.as_bytes()) {
        Some(RESOURCE_OBSERVATION_DLL)
    } else if selftest_bytes_equal(project, REPOSITORY_TOPOLOGY_PROJECT.as_bytes()) {
        Some(REPOSITORY_TOPOLOGY_DLL)
    } else if selftest_bytes_equal(project, REPORT_SUPERVISOR_PROJECT.as_bytes()) {
        Some(REPORT_SUPERVISOR_DLL)
    } else if selftest_bytes_equal(project, HEADER_SCRIPT_PROJECT.as_bytes()) {
        Some(HEADER_SCRIPT_DLL)
    } else if selftest_bytes_equal(project, INSTRUCTION_CONTRACT_PROJECT.as_bytes()) {
        Some(INSTRUCTION_CONTRACT_DLL)
    } else if selftest_bytes_equal(project, CACHE_PROJECT.as_bytes()) {
        Some(CACHE_DLL)
    } else if selftest_bytes_equal(project, NATIVE_CACHE_PROJECT.as_bytes()) {
        Some(NATIVE_CACHE_DLL)
    } else if selftest_bytes_equal(project, RELEASE_CACHE_PROJECT.as_bytes()) {
        Some(RELEASE_CACHE_DLL)
    } else if selftest_bytes_equal(project, PLAYBOOK_SCRIPT_PROJECT.as_bytes()) {
        Some(PLAYBOOK_SCRIPT_DLL)
    } else if selftest_bytes_equal(project, DECLARED_TEMPLATE_PROJECT.as_bytes()) {
        Some(DECLARED_TEMPLATE_DLL)
    } else if selftest_bytes_equal(project, CLI_INTEGRATION_PROJECT.as_bytes()) {
        Some(CLI_INTEGRATION_DLL)
    } else if selftest_bytes_equal(project, LEAN_REPORT_SCRIPT_PROJECT.as_bytes()) {
        Some(LEAN_REPORT_SCRIPT_DLL)
    } else if selftest_bytes_equal(project, WORKTREE_CONTRACT_PROJECT.as_bytes()) {
        Some(WORKTREE_CONTRACT_DLL)
    } else if selftest_bytes_equal(project, WORKFLOW_SCRIPT_PROJECT.as_bytes()) {
        Some(WORKFLOW_SCRIPT_DLL)
    } else if selftest_bytes_equal(project, SCRIPT_TESTS_PROJECT.as_bytes()) {
        Some(SCRIPT_TESTS_DLL)
    } else if selftest_bytes_equal(project, CORE_TESTS_PROJECT.as_bytes()) {
        Some(CORE_TESTS_DLL)
    } else if selftest_bytes_equal(project, LEAN_TESTS_PROJECT.as_bytes()) {
        Some(LEAN_TESTS_DLL)
    } else if selftest_bytes_equal(project, ARCHITECTURE_PROJECT.as_bytes()) {
        Some(ARCHITECTURE_DLL)
    } else if selftest_bytes_equal(project, LEAN_CACHE_SCRIPT_PROJECT.as_bytes()) {
        Some(LEAN_CACHE_SCRIPT_DLL)
    } else if selftest_bytes_equal(project, TRUTH_PROJECT.as_bytes()) {
        Some(TRUTH_DLL)
    } else if selftest_bytes_equal(project, SCRIBE_PROJECT.as_bytes()) {
        Some(SCRIBE_DLL)
    } else if selftest_bytes_equal(project, ENGINE_PROJECT.as_bytes()) {
        Some(ENGINE_DLL)
    } else if selftest_bytes_equal(project, REPOSITORY_CONFIGURATION_PROJECT.as_bytes()) {
        Some(REPOSITORY_CONFIGURATION_DLL)
    } else {
        None
    }
}

/// The native producer supplies a built test assembly and retains ownership of its path.
pub fn prepared_project_path(filename: &[u8]) -> (project: Option<&'static str>)
    ensures project == if filename@ == TEST_EVIDENCE_DLL.spec_bytes() {
        Some(TEST_EVIDENCE_PROJECT)
    } else if filename@ == ENGINEERING_DLL.spec_bytes() {
        Some(ENGINEERING_PROJECT)
    } else if filename@ == CONFIGURATION_DLL.spec_bytes() {
        Some(CONFIGURATION_PROJECT)
    } else if filename@ == RUNTIME_DLL.spec_bytes() {
        Some(RUNTIME_PROJECT)
    } else if filename@ == FILEMAP_DLL.spec_bytes() {
        Some(FILEMAP_PROJECT)
    } else if filename@ == REPOSITORY_FILEMAP_DLL.spec_bytes() {
        Some(REPOSITORY_FILEMAP_PROJECT)
    } else if filename@ == RULES_DLL.spec_bytes() {
        Some(RULES_PROJECT)
    } else if filename@ == REPOSITORY_CONTRACT_DLL.spec_bytes() {
        Some(REPOSITORY_CONTRACT_PROJECT)
    } else if filename@ == RESOURCE_OBSERVATION_DLL.spec_bytes() {
        Some(RESOURCE_OBSERVATION_PROJECT)
    } else if filename@ == REPOSITORY_TOPOLOGY_DLL.spec_bytes() {
        Some(REPOSITORY_TOPOLOGY_PROJECT)
    } else if filename@ == REPORT_SUPERVISOR_DLL.spec_bytes() {
        Some(REPORT_SUPERVISOR_PROJECT)
    } else if filename@ == HEADER_SCRIPT_DLL.spec_bytes() {
        Some(HEADER_SCRIPT_PROJECT)
    } else if filename@ == INSTRUCTION_CONTRACT_DLL.spec_bytes() {
        Some(INSTRUCTION_CONTRACT_PROJECT)
    } else if filename@ == CACHE_DLL.spec_bytes() {
        Some(CACHE_PROJECT)
    } else if filename@ == NATIVE_CACHE_DLL.spec_bytes() {
        Some(NATIVE_CACHE_PROJECT)
    } else if filename@ == RELEASE_CACHE_DLL.spec_bytes() {
        Some(RELEASE_CACHE_PROJECT)
    } else if filename@ == PLAYBOOK_SCRIPT_DLL.spec_bytes() {
        Some(PLAYBOOK_SCRIPT_PROJECT)
    } else if filename@ == DECLARED_TEMPLATE_DLL.spec_bytes() {
        Some(DECLARED_TEMPLATE_PROJECT)
    } else if filename@ == CLI_INTEGRATION_DLL.spec_bytes() {
        Some(CLI_INTEGRATION_PROJECT)
    } else if filename@ == LEAN_REPORT_SCRIPT_DLL.spec_bytes() {
        Some(LEAN_REPORT_SCRIPT_PROJECT)
    } else if filename@ == WORKTREE_CONTRACT_DLL.spec_bytes() {
        Some(WORKTREE_CONTRACT_PROJECT)
    } else if filename@ == WORKFLOW_SCRIPT_DLL.spec_bytes() {
        Some(WORKFLOW_SCRIPT_PROJECT)
    } else if filename@ == SCRIPT_TESTS_DLL.spec_bytes() {
        Some(SCRIPT_TESTS_PROJECT)
    } else if filename@ == CORE_TESTS_DLL.spec_bytes() {
        Some(CORE_TESTS_PROJECT)
    } else if filename@ == LEAN_TESTS_DLL.spec_bytes() {
        Some(LEAN_TESTS_PROJECT)
    } else if filename@ == ARCHITECTURE_DLL.spec_bytes() {
        Some(ARCHITECTURE_PROJECT)
    } else if filename@ == LEAN_CACHE_SCRIPT_DLL.spec_bytes() {
        Some(LEAN_CACHE_SCRIPT_PROJECT)
    } else if filename@ == TRUTH_DLL.spec_bytes() {
        Some(TRUTH_PROJECT)
    } else if filename@ == SCRIBE_DLL.spec_bytes() {
        Some(SCRIBE_PROJECT)
    } else if filename@ == ENGINE_DLL.spec_bytes() {
        Some(ENGINE_PROJECT)
    } else if filename@ == REPOSITORY_CONFIGURATION_DLL.spec_bytes() {
        Some(REPOSITORY_CONFIGURATION_PROJECT)
    } else {
        None
    },
{
    if selftest_bytes_equal(filename, TEST_EVIDENCE_DLL.as_bytes()) {
        Some(TEST_EVIDENCE_PROJECT)
    } else if selftest_bytes_equal(filename, ENGINEERING_DLL.as_bytes()) {
        Some(ENGINEERING_PROJECT)
    } else if selftest_bytes_equal(filename, CONFIGURATION_DLL.as_bytes()) {
        Some(CONFIGURATION_PROJECT)
    } else if selftest_bytes_equal(filename, RUNTIME_DLL.as_bytes()) {
        Some(RUNTIME_PROJECT)
    } else if selftest_bytes_equal(filename, FILEMAP_DLL.as_bytes()) {
        Some(FILEMAP_PROJECT)
    } else if selftest_bytes_equal(filename, REPOSITORY_FILEMAP_DLL.as_bytes()) {
        Some(REPOSITORY_FILEMAP_PROJECT)
    } else if selftest_bytes_equal(filename, RULES_DLL.as_bytes()) {
        Some(RULES_PROJECT)
    } else if selftest_bytes_equal(filename, REPOSITORY_CONTRACT_DLL.as_bytes()) {
        Some(REPOSITORY_CONTRACT_PROJECT)
    } else if selftest_bytes_equal(filename, RESOURCE_OBSERVATION_DLL.as_bytes()) {
        Some(RESOURCE_OBSERVATION_PROJECT)
    } else if selftest_bytes_equal(filename, REPOSITORY_TOPOLOGY_DLL.as_bytes()) {
        Some(REPOSITORY_TOPOLOGY_PROJECT)
    } else if selftest_bytes_equal(filename, REPORT_SUPERVISOR_DLL.as_bytes()) {
        Some(REPORT_SUPERVISOR_PROJECT)
    } else if selftest_bytes_equal(filename, HEADER_SCRIPT_DLL.as_bytes()) {
        Some(HEADER_SCRIPT_PROJECT)
    } else if selftest_bytes_equal(filename, INSTRUCTION_CONTRACT_DLL.as_bytes()) {
        Some(INSTRUCTION_CONTRACT_PROJECT)
    } else if selftest_bytes_equal(filename, CACHE_DLL.as_bytes()) {
        Some(CACHE_PROJECT)
    } else if selftest_bytes_equal(filename, NATIVE_CACHE_DLL.as_bytes()) {
        Some(NATIVE_CACHE_PROJECT)
    } else if selftest_bytes_equal(filename, RELEASE_CACHE_DLL.as_bytes()) {
        Some(RELEASE_CACHE_PROJECT)
    } else if selftest_bytes_equal(filename, PLAYBOOK_SCRIPT_DLL.as_bytes()) {
        Some(PLAYBOOK_SCRIPT_PROJECT)
    } else if selftest_bytes_equal(filename, DECLARED_TEMPLATE_DLL.as_bytes()) {
        Some(DECLARED_TEMPLATE_PROJECT)
    } else if selftest_bytes_equal(filename, CLI_INTEGRATION_DLL.as_bytes()) {
        Some(CLI_INTEGRATION_PROJECT)
    } else if selftest_bytes_equal(filename, LEAN_REPORT_SCRIPT_DLL.as_bytes()) {
        Some(LEAN_REPORT_SCRIPT_PROJECT)
    } else if selftest_bytes_equal(filename, WORKTREE_CONTRACT_DLL.as_bytes()) {
        Some(WORKTREE_CONTRACT_PROJECT)
    } else if selftest_bytes_equal(filename, WORKFLOW_SCRIPT_DLL.as_bytes()) {
        Some(WORKFLOW_SCRIPT_PROJECT)
    } else if selftest_bytes_equal(filename, SCRIPT_TESTS_DLL.as_bytes()) {
        Some(SCRIPT_TESTS_PROJECT)
    } else if selftest_bytes_equal(filename, CORE_TESTS_DLL.as_bytes()) {
        Some(CORE_TESTS_PROJECT)
    } else if selftest_bytes_equal(filename, LEAN_TESTS_DLL.as_bytes()) {
        Some(LEAN_TESTS_PROJECT)
    } else if selftest_bytes_equal(filename, ARCHITECTURE_DLL.as_bytes()) {
        Some(ARCHITECTURE_PROJECT)
    } else if selftest_bytes_equal(filename, LEAN_CACHE_SCRIPT_DLL.as_bytes()) {
        Some(LEAN_CACHE_SCRIPT_PROJECT)
    } else if selftest_bytes_equal(filename, TRUTH_DLL.as_bytes()) {
        Some(TRUTH_PROJECT)
    } else if selftest_bytes_equal(filename, SCRIBE_DLL.as_bytes()) {
        Some(SCRIBE_PROJECT)
    } else if selftest_bytes_equal(filename, ENGINE_DLL.as_bytes()) {
        Some(ENGINE_PROJECT)
    } else if selftest_bytes_equal(filename, REPOSITORY_CONFIGURATION_DLL.as_bytes()) {
        Some(REPOSITORY_CONFIGURATION_PROJECT)
    } else {
        None
    }
}

pub fn selftest_probe_matches(gid: &[u8], path: &[u8], expected_gid: &[u8], expected_path: &[u8]) -> (matches: bool)
    ensures matches == (gid@ == expected_gid@ && path@ == expected_path@),
{
    selftest_bytes_equal(gid, expected_gid) && selftest_bytes_equal(path, expected_path)
}

pub fn proof_rows_match(expected: &[usize], actual: &[usize]) -> (matched: bool)
    ensures matched == (expected@ == actual@),
{
    if expected.len() != actual.len() { return false; }
    let mut i = 0;
    while i < expected.len()
        invariant
            i <= expected.len(), expected.len() == actual.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] expected@[j] == actual@[j],
        decreases expected.len() - i,
    {
        if expected[i] != actual[i] { return false; }
        i += 1;
    }
    assert(expected@ =~= actual@);
    true
}

pub fn compilation_proof_matches(compiler_rejected: bool, expected: bool, all_errors_match: bool, marked_lines_match: bool) -> (accepted: bool)
    ensures accepted == (compiler_rejected && expected && all_errors_match && marked_lines_match),
{
    compiler_rejected && expected && all_errors_match && marked_lines_match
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
