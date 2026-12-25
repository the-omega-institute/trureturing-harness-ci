//! Executable discovery for RetiredLedgerSurfaceTests.
#![forbid(unsafe_code)]

mod policy;
mod projects;
mod sites;

use architecture_policy::{FailureKind, File, Observation, Outcome, ordered};
use projects::{Result, Selection};

/// Expected descriptions from RetiredLedgerSurfaceTests. Membership and
/// actual descriptions are derived independently from the selected files.
const EXPECTED: [&str; 5] = [
    "tools/StrataLint.Cli/StrataLint.Cli.csproj::StrataLint.Cli.Program.Main(string[])",
    "tools/StrataLint.FileMap/StrataLint.FileMap.csproj::StrataLint.FileMap.FileMapProgram.Main(string[])",
    "tools/StrataLint.Lean/StrataLint.Lean.csproj::StrataLint.EngineeringScope.LeanProgram.Main(string[])",
    "tools/StrataLint.Scribe/StrataLint.Scribe.csproj::StrataLint.Scribe.ScribeProgram.Main(string[])",
    "tools/StrataLint.TestEvidence/StrataLint.TestEvidence.csproj::StrataLint.TestEvidence.Program.Main(string[])",
];

/// The project runner selects and times this method independently.
#[derive(Clone, Copy)]
pub struct Method {
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    check: fn(&[File<'_>]) -> Result<Vec<String>>,
}

pub const METHODS: [Method; 1] = [Method {
    class_name: "StrataLint.ArchitectureTests.RetiredLedgerSurfaceTests",
    method_name: "TrackedDotnetExecutableEntryPointsAreEnumerated",
    test_id: "48be99a4-083d-6755-88ed-37b7be6a4b44",
    check: descriptions,
}];

impl Method {
    /// Execute against the caller's complete ordered repository enumeration.
    /// Each call rereads the selected inputs, including after a previous failure.
    ///
    /// ```
    /// use architecture_entries::METHODS;
    /// use architecture_policy::{FailureKind, Outcome};
    /// let observation = METHODS[0].execute(&[]);
    /// assert!(matches!(observation.outcome,
    ///     Outcome::Failed { kind: FailureKind::Assertion, .. }));
    /// ```
    #[must_use]
    pub fn execute(&self, files: &[File<'_>]) -> Observation {
        let result = (self.check)(files).and_then(|actual| {
            let values: Vec<_> = actual.iter().map(String::as_str).collect();
            ordered(&EXPECTED, &values)
        });
        Observation {
            assembly: "StrataLint.ArchitectureTests",
            class_name: self.class_name,
            method_name: self.method_name,
            test_id: self.test_id,
            display_name: format!("{}.{}", self.class_name, self.method_name),
            outcome: match result {
                Ok(()) => Outcome::Passed,
                Err((kind, message)) => Outcome::Failed { kind, message },
            },
        }
    }
}

/// Collect each observed site for the executable projects that own its file.
/// Library-only sources have no executable owner.
#[derive(Default)]
struct Entries {
    methods: Vec<String>,
    globals: Vec<String>,
}

fn finish(selection: &Selection<'_>, projects: Vec<Entries>) -> Result<Vec<String>> {
    let counts: Vec<_> = projects
        .iter()
        .map(|e| (e.methods.len(), e.globals.len()))
        .collect();
    if let Some(index) = policy::first_missing(&counts) {
        return Err((
            FailureKind::InvalidOperation,
            format!(
                "tracked executable project has no discovered C# entry point: {}",
                selection.executables[index]
            ),
        ));
    }
    let mut actual: Vec<_> = projects
        .into_iter()
        .flat_map(|entries| entries.methods.into_iter().chain(entries.globals))
        .collect();
    // Intermediate method and site order is unobservable after Distinct + Order.
    actual.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    actual.dedup();
    Ok(actual)
}

fn descriptions(files: &[File<'_>]) -> Result<Vec<String>> {
    let selected = projects::select(files)?;
    let mut entries: Vec<_> = selected
        .executables
        .iter()
        .map(|_| Entries::default())
        .collect();
    sites::discover(&selected.sources, |source, site| {
        for &owner in &source.owners {
            let project = selected.executables[owner];
            match site {
                sites::Site::Method(ref display) => {
                    entries[owner].methods.push(format!("{project}::{display}"))
                }
                sites::Site::Global => entries[owner]
                    .globals
                    .push(format!("{project}::top-level:{}", source.path)),
            }
        }
    })?;
    finish(&selected, entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn descriptions_retain_nested_owners_signatures_and_one_global_per_path() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        let first = root.path().join("first");
        let other = root.path().join("other");
        fs::write(&project, "<P><OutputType>WinExe</OutputType></P>").unwrap();
        fs::write(&first, "return 1; return 2;").unwrap();
        fs::write(
            &other,
            r#"namespace A.B {
            class C {
                struct D { static int Main(int a, bool b) => 0; }
                static void Main(string[] args) { }
                static void Main() { }
            }
        }"#,
        )
        .unwrap();
        let files = [
            ("tools/A/first.cs", &first),
            ("tools/A/other.cs", &other),
            ("tools/A/app.csproj", &project),
            ("tools/A/second.cs", &first),
        ]
        .map(|(relative_path, full_path)| File {
            relative_path,
            full_path,
        });
        assert_eq!(
            descriptions(&files).unwrap(),
            [
                "tools/A/app.csproj::A.B.C.D.Main(int, bool)",
                "tools/A/app.csproj::A.B.C.Main()",
                "tools/A/app.csproj::A.B.C.Main(string[])",
                "tools/A/app.csproj::top-level:tools/A/first.cs",
                "tools/A/app.csproj::top-level:tools/A/second.cs",
            ]
        );
    }

    #[test]
    fn shared_graph_declarations_are_assigned_by_source_across_projects() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("p");
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::write(&p, "<P><OutputType>Exe</OutputType></P>").unwrap();
        fs::write(
            &a,
            "namespace A; static class First { static int Main(int arg) => arg; }",
        )
        .unwrap();
        fs::write(&b, "namespace B; static class Second { static bool Main() => true; static int Other() => 1; }").unwrap();
        let files = [
            ("tools/B/B.cs", &b),
            ("tools/A/A.csproj", &p),
            ("tools/B/B.csproj", &p),
            ("tools/A/A.cs", &a),
        ]
        .map(|(relative_path, full_path)| File {
            relative_path,
            full_path,
        });
        assert_eq!(
            descriptions(&files).unwrap(),
            [
                "tools/A/A.csproj::A.First.Main(int)",
                "tools/B/B.csproj::B.Second.Main()"
            ]
        );
        fs::write(
            &a,
            "namespace A; static class First { static int Other(int arg) => arg; }",
        )
        .unwrap();
        assert_eq!(
            descriptions(&files).unwrap_err(),
            (
                FailureKind::InvalidOperation,
                "tracked executable project has no discovered C# entry point: tools/A/A.csproj"
                    .into()
            )
        );
    }
}
