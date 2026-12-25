use crate::{Check, FailureKind, diagnostic, fail, normalized, ordinal, policy, read};
use std::path::Path;

pub const FUNCTIONAL: &[&str] = &[
    "../../StrataLint.Cli/StrataLint.Cli.csproj",
    "../../TestSupport/StrataLint.AdmissionTestSupport/StrataLint.AdmissionTestSupport.csproj",
    "../../TestSupport/StrataLint.CliTestSupport/StrataLint.CliTestSupport.csproj",
    "../../TestSupport/StrataLint.ConfigurationTestSupport/StrataLint.ConfigurationTestSupport.csproj",
    "../../TestSupport/StrataLint.DeclaredTemplateTestSupport/StrataLint.DeclaredTemplateTestSupport.csproj",
    "../../TestSupport/StrataLint.LeanTestSupport/StrataLint.LeanTestSupport.csproj",
    "../../TestSupport/StrataLint.ProcessTestSupport/StrataLint.ProcessTestSupport.csproj",
    "../../TestSupport/StrataLint.RegistrationTestSupport/StrataLint.RegistrationTestSupport.csproj",
    "../../TestSupport/StrataLint.RuleTestSupport/StrataLint.RuleTestSupport.csproj",
    "../../TestSupport/StrataLint.TestSupport/StrataLint.TestSupport.csproj",
];

pub const ARCHITECTURE: &[&str] = &[
    "../../StrataLint.Cli/StrataLint.Cli.csproj",
    "../../StrataLint.Configuration/StrataLint.Configuration.csproj",
    "../../StrataLint.Engine/StrataLint.Engine.csproj",
    "../../StrataLint.FileMap/StrataLint.FileMap.csproj",
    "../../StrataLint.Scribe/StrataLint.Scribe.csproj",
    "../../StrataLint.TestEvidence/StrataLint.TestEvidence.csproj",
    "../../TestSupport/StrataLint.AdmissionTestSupport/StrataLint.AdmissionTestSupport.csproj",
    "../../TestSupport/StrataLint.ConfigurationTestSupport/StrataLint.ConfigurationTestSupport.csproj",
    "../../TestSupport/StrataLint.ProcessTestSupport/StrataLint.ProcessTestSupport.csproj",
    "../../TestSupport/StrataLint.RegistrationTestSupport/StrataLint.RegistrationTestSupport.csproj",
    "../../TestSupport/StrataLint.TestSupport/StrataLint.TestSupport.csproj",
];

pub const SCRIBE: &[&str] = &[
    "../../StrataLint.Scribe/StrataLint.Scribe.csproj",
    "../../TestSupport/StrataLint.RegistrationTestSupport/StrataLint.RegistrationTestSupport.csproj",
    "../../TestSupport/StrataLint.TestSupport/StrataLint.TestSupport.csproj",
];

pub fn references(path: &Path, expected: &[&str]) -> Check {
    let text = crate::read_text(path, true)?;
    let doc = roxmltree::Document::parse(&text).map_err(|e| {
        (
            FailureKind::UnsupportedSyntax,
            format!("{}: {e}", path.display()),
        )
    })?;
    let mut actual: Vec<_> = doc
        .descendants()
        .filter_map(|node| {
            policy::reference(
                node.is_element(),
                node.tag_name().name().as_bytes(),
                b"ProjectReference",
                node.attributes()
                    .find(|a| a.namespace().is_none() && a.name() == "Include")
                    .map(|a| a.value()),
            )
        })
        .collect();
    actual.sort_by(|a, b| ordinal(a, b));
    diagnostic::ordered(expected, &actual)
}

pub fn solution(path: &Path) -> Check {
    const TRUTH: &str = r#""Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj","#;
    let text = normalized(&read(path)?);
    let lines: Vec<_> = text.lines().collect();
    let matches: Vec<_> = lines
        .iter()
        .map(|s| policy::solution_line(s.starts_with("Project("), s.contains(TRUTH)))
        .collect();
    match policy::single(&matches) {
        policy::Cardinality::One(_) => Ok(()),
        policy::Cardinality::Empty => fail("Assert.Single() Failure: The collection was empty"),
        policy::Cardinality::Multiple => {
            let projects: Vec<_> = lines
                .into_iter()
                .zip(matches)
                .filter_map(|(line, hit)| hit.then_some(line))
                .collect();
            fail(format!(
                "Assert.Single() Failure: The collection contained {} items\nCollection: {}",
                projects.len(),
                diagnostic::strings(&projects)
            ))
        }
    }
}
