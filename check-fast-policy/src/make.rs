use crate::{
    Check, assertion,
    diagnostics::{collection, quoted, single},
    policy,
};

const PREFIX: &str = "CHECK_FAST_FILTER :=";
const REQUIRED: [&str; 4] = [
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
    let offset = 11
        + REQUIRED[..index]
            .iter()
            .map(|s| quoted(s).chars().count() + 2)
            .sum::<usize>();
    let pad = " ".repeat(offset);
    if index < REQUIRED.len() {
        msg.push_str(&format!("\n{pad}↓ (pos {index})"));
    }
    msg.push_str(&format!(
        "\nExpected: {}\nActual:   {}",
        collection(&REQUIRED, quoted),
        collection(&actual, quoted)
    ));
    if index < actual.len() {
        msg.push_str(&format!("\n{pad}↑ (pos {index})"));
    }
    Err(assertion(msg))
}
