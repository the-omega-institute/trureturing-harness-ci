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

fn xml_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\r' | '\t')
}

// Only consume a complete declaration pseudo-attribute. A failed match must
// leave the cursor in place for an optional attribute or the final check.
fn attribute<'a>(input: &mut &'a str, name: &str) -> Option<&'a str> {
    let rest = input
        .strip_prefix(xml_space)?
        .trim_start_matches(xml_space)
        .strip_prefix(name)?
        .trim_start_matches(xml_space)
        .strip_prefix('=')?
        .trim_start_matches(xml_space);
    let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let (value, tail) = rest[1..].split_once(quote)?;
    if !value.encode_utf16().all(policy::xml_attribute_unit) {
        return None;
    }
    *input = tail;
    Some(value)
}

// roxmltree checks the document structure but discards declaration values.
// Keep the byte order seen by the reader until those values have been checked.
fn declaration_valid(after: &str, detected: policy::Encoding, ascii: bool) -> bool {
    use policy::{Declaration, Encoding::*};
    let Some((mut fields, _)) = after.split_once("?>") else {
        return false;
    };
    let Some(version) = attribute(&mut fields, "version") else {
        return false;
    };
    let label = attribute(&mut fields, "encoding").map(str::to_ascii_lowercase);
    let standalone = attribute(&mut fields, "standalone");
    if !fields.trim_matches(xml_space).is_empty() {
        return false;
    }
    let encoding = match label.as_deref() {
        None | Some("ucs-4") => Declaration::Detected,
        Some("utf-8") => Declaration::Exact(Utf8),
        Some("utf-16" | "ucs-2" | "iso-10646-ucs-2") => Declaration::Utf16,
        Some("utf-16le") => Declaration::Exact(Utf16Le),
        Some("utf-16be") => Declaration::Exact(Utf16Be),
        Some("utf-32" | "utf-32le") => Declaration::Exact(Utf32Le),
        Some("utf-32be") => Declaration::Exact(Utf32Be),
        Some("us-ascii" | "ascii") => Declaration::Ascii,
        Some(_) => Declaration::Unsupported,
    };
    policy::xml_declaration(
        version.as_bytes(),
        standalone.map(str::as_bytes),
        encoding,
        detected,
        ascii,
    )
}

pub(super) fn document(
    path: &Path,
    inspect: impl FnOnce(&roxmltree::Document<'_>) -> Check,
) -> Check {
    let (encoding, text) = crate::read_text(path, true)?;
    let declaration = text
        .strip_prefix("<?xml")
        .filter(|tail| tail.starts_with(xml_space));
    if !policy::xml_start(text.as_bytes())
        || text.starts_with("<?xml?")
        || declaration.is_some_and(|tail| !declaration_valid(tail, encoding, text.is_ascii()))
    {
        return Err((
            FailureKind::UnsupportedSyntax,
            format!(
                "{}: invalid or incompatible XML declaration",
                path.display()
            ),
        ));
    }
    let doc = roxmltree::Document::parse(&text).map_err(|e| {
        (
            FailureKind::UnsupportedSyntax,
            format!("{}: {e}", path.display()),
        )
    })?;
    // A valid leading declaration may appear as a PI when its separator is
    // a tab or line break. Inspect parsed targets, never comment or CDATA text.
    for node in doc.descendants() {
        let Some(pi) = node.pi() else { continue };
        // The parser skips optional spaces. Inspect the raw bytes after the
        // target to distinguish a legal separator from unseparated PI data.
        let span = node.range();
        let suffix = text[span.clone()]
            .strip_prefix("<?")
            .and_then(|s| s.strip_prefix(pi.target))
            .unwrap_or_default();
        if !policy::xml_instruction(
            pi.target.as_bytes(),
            suffix.as_bytes(),
            span.start,
            declaration.is_some(),
        ) {
            let reason = if pi.target.eq_ignore_ascii_case("xml") {
                "reserved"
            } else {
                "invalid"
            };
            return Err((
                FailureKind::UnsupportedSyntax,
                format!(
                    "{}: {reason} XML processing instruction target '{}'",
                    path.display(),
                    pi.target
                ),
            ));
        }
    }
    inspect(&doc)
}

pub fn references(path: &Path, expected: &[&str]) -> Check {
    document(path, |doc| {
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
    })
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
