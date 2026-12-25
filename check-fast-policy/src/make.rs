use crate::{
    Check, assertion,
    diagnostics::{quoted, single, window},
    policy,
};

const PREFIX: &str = "CHECK_FAST_FILTER :=";
pub(crate) const REQUIRED: [&str; 4] = [
    "FullyQualifiedName~StrataLint.Tests.CapacityAuditCommandTests",
    "FullyQualifiedName~StrataLint.ArchitectureTests.RepositoryIoAccessPolicyTests",
    "FullyQualifiedName~StrataLint.ArchitectureTests.BannedApiCoverageTests",
    "FullyQualifiedName=StrataLint.WorkflowScript.Tests.MakeWorkflowTests.CheckFastFilterIsNonEmptyAndPinsRequiredRepositoryChecks",
];

pub fn selection(makefile: &str) -> Check {
    let lines = makefile.split('\n').collect::<Vec<_>>();
    let matches = lines
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.starts_with(PREFIX).then_some(i))
        .collect::<Vec<_>>();
    let declaration = single(&lines, &matches, quoted)?;
    let filter = lines[declaration][PREFIX.len()..].trim();
    if filter.is_empty() {
        return Err(assertion(
            "Assert.False() Failure\nExpected: False\nActual:   True",
        ));
    }
    let actual = filter
        .split('|')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let equal = REQUIRED
        .iter()
        .zip(&actual)
        .map(|(a, b)| policy::same_bytes(a.as_bytes(), b.as_bytes()))
        .collect::<Vec<_>>();
    if policy::filter_matches(actual.len(), &equal) {
        return Ok(());
    }
    let index = policy::first_mismatch(&equal);
    let mut msg = String::from("Assert.Equal() Failure: Collections differ");
    // If one side ends at the mismatch, its window follows the other
    // side. Otherwise each list independently shows up to five items.
    let actual_start = policy::window_start(index, actual.len());
    let expected_start = if index == REQUIRED.len() {
        actual_start
    } else {
        0
    };
    let (expected, down) = window(&REQUIRED, index, expected_start);
    let (shown, up) = window(&actual, index, actual_start);
    if index < REQUIRED.len() {
        msg.push_str(&format!("\n{down}↓ (pos {index})"));
    }
    msg.push_str(&format!("\nExpected: {expected}\nActual:   {shown}"));
    if index < actual.len() {
        msg.push_str(&format!("\n{up}↑ (pos {index})"));
    }
    Err(assertion(msg))
}
