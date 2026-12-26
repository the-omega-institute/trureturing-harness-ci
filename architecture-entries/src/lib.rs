//! Executable discovery for RetiredLedgerSurfaceTests.
#![forbid(unsafe_code)]

mod policy;
mod projects;
mod sites;

use architecture_policy::{FailureKind, File, assert_ordered};
use projects::Selection;

/// Binding diagnostics mean the assertion could not be evaluated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed { kind: FailureKind, message: String },
    Error { message: String },
}

/// Preserve the selected test identity even if binding fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    pub display_name: String,
    pub outcome: Outcome,
}

#[derive(Debug, PartialEq, Eq)]
enum Failure {
    Method(FailureKind, String),
    Binding(String),
}

impl From<(FailureKind, String)> for Failure {
    fn from((kind, message): (FailureKind, String)) -> Self {
        Self::Method(kind, message)
    }
}
type Result<T> = std::result::Result<T, Failure>;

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
    check: fn(&Selection<'_>, &[&str]) -> Result<Vec<String>>,
}

pub const METHODS: [Method; 1] = [Method {
    class_name: "StrataLint.ArchitectureTests.RetiredLedgerSurfaceTests",
    method_name: "TrackedDotnetExecutableEntryPointsAreEnumerated",
    test_id: "48be99a4-083d-6755-88ed-37b7be6a4b44",
    check: descriptions,
}];

impl Method {
    /// Execute against the caller's complete ordered repository enumeration.
    /// Supply trusted, distinct metadata type names including generic arity.
    /// Each call rereads the selected inputs, including after a previous failure.
    ///
    /// ```
    /// use architecture_entries::{METHODS, Outcome};
    /// use architecture_policy::FailureKind;
    /// let observation = METHODS[0].execute(&[], &[]);
    /// assert!(matches!(observation.outcome,
    ///     Outcome::Failed { kind: FailureKind::Assertion, .. }));
    /// ```
    #[must_use]
    pub fn execute(&self, files: &[File<'_>], references: &[&str]) -> Observation {
        self.observe(
            projects::select(files)
                .map_err(Failure::from)
                .and_then(|s| (self.check)(&s, references)),
        )
    }

    /// Acquire metadata at the compilation boundary. A project or source read
    /// failure precedes reference lookup, even when the catalog is unavailable.
    pub fn execute_with(
        &self,
        files: &[File<'_>],
        acquire: impl FnOnce() -> std::result::Result<Vec<String>, String>,
    ) -> Observation {
        self.observe(
            projects::select(files)
                .map_err(Failure::from)
                .and_then(|selected| {
                    let names = acquire().map_err(Failure::Binding)?;
                    let references: Vec<_> = names.iter().map(String::as_str).collect();
                    (self.check)(&selected, &references)
                }),
        )
    }

    fn observe(&self, descriptions: Result<Vec<String>>) -> Observation {
        let result = descriptions.and_then(|actual| {
            let values: Vec<_> = actual.iter().map(String::as_str).collect();
            assert_ordered(&EXPECTED, &values).map_err(Failure::from)
        });
        Observation {
            assembly: "StrataLint.ArchitectureTests",
            class_name: self.class_name,
            method_name: self.method_name,
            test_id: self.test_id,
            display_name: format!("{}.{}", self.class_name, self.method_name),
            outcome: match result {
                Ok(()) => Outcome::Passed,
                Err(Failure::Method(kind, message)) => Outcome::Failed { kind, message },
                Err(Failure::Binding(message)) => Outcome::Error { message },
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
        return Err(Failure::Method(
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

fn descriptions(selected: &Selection<'_>, references: &[&str]) -> Result<Vec<String>> {
    let mut entries: Vec<_> = selected
        .executables
        .iter()
        .map(|_| Entries::default())
        .collect();
    // Read every required source before claiming a missing entry. A later
    // empty project cannot take precedence over an earlier unexamined one.
    let owners: Vec<_> = selected
        .sources
        .iter()
        .map(|s| s.owners.as_slice())
        .collect();
    if !policy::first_has_source(&owners) {
        return finish(selected, entries);
    }
    sites::discover(&selected.sources, references, |source, site| {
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
    })
    .map_err(Failure::Binding)?;
    finish(selected, entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn references() -> Vec<&'static str> {
        include_str!("../tests/references.txt").lines().collect()
    }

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
            descriptions(&projects::select(&files).unwrap(), &references()).unwrap(),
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
            descriptions(&projects::select(&files).unwrap(), &references()).unwrap(),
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
            descriptions(&projects::select(&files).unwrap(), &references()).unwrap_err(),
            Failure::Method(
                FailureKind::InvalidOperation,
                "tracked executable project has no discovered C# entry point: tools/A/A.csproj"
                    .into()
            )
        );
    }

    #[test]
    fn only_exact_static_main_names_satisfy_the_entry_predicate() {
        assert!(policy::entry(b"Main", true));
        assert!(!policy::entry(b"Main", false));
        assert!(!policy::entry(b"main", true));
        assert!(!policy::entry(b"MainAsync", true));
    }
}
