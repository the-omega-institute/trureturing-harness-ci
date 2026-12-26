//! Direct references of the five selected production assemblies.
//! The caller authenticates the assembly directory and selects the project file.
use crate::{Check, FailureKind, Observation, diagnostic, observe, ordinal, policy, projects};
use cildec::{
    Metadata, PeImage, Strictness, TableId,
    tables::{AssemblyRefRow, AssemblyRow},
};
use std::path::Path;

mod metadata;
pub use metadata::{extract_metadata, metadata_only};

#[derive(Clone, Copy, Debug)]
pub struct Inputs<'a> {
    /// Directory containing the production DLLs used by the selected test assembly.
    pub assemblies: &'a Path,
    /// Selected tools/StrataLint.TestEvidence/StrataLint.TestEvidence.csproj.
    pub test_evidence_project: &'a Path,
}

#[derive(Clone, Copy)]
pub struct Method {
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    check: AssemblyCheck,
}

#[derive(Clone, Copy)]
struct AssemblyCheck {
    owner: &'static str,
    expected: &'static [&'static str],
    project: Option<&'static [&'static str]>,
}

impl Method {
    #[must_use]
    pub fn execute(&self, inputs: Inputs<'_>) -> Observation {
        let Ok(row) = self.execute_with(inputs.assemblies, || {
            Ok::<_, std::convert::Infallible>(inputs.test_evidence_project.to_owned())
        });
        row
    }

    /// The simple assembly name used to select and authenticate this input.
    #[must_use]
    pub fn owner(&self) -> &'static str {
        self.check.owner
    }

    /// Logical lookup for the project paired with this dependency check.
    #[must_use]
    pub fn paired_project(&self) -> Option<&'static str> {
        self.check
            .project
            .map(|_| "tools/StrataLint.TestEvidence/StrataLint.TestEvidence.csproj")
    }

    /// Inspect only the authenticated metadata supplied for this method.
    /// Lookup of the paired project stays lazy, after assembly equality.
    pub fn execute_metadata_with<E>(
        self,
        bytes: &[u8],
        project: impl FnOnce() -> Result<std::path::PathBuf, E>,
    ) -> Result<Observation, E> {
        let metadata = metadata_only(bytes, self.owner());
        self.finish(self.check.compare(metadata, self.owner()), project)
    }

    pub(super) fn execute_with<E>(
        self,
        assemblies: &Path,
        project: impl FnOnce() -> Result<std::path::PathBuf, E>,
    ) -> Result<Observation, E> {
        self.finish(self.check.references(assemblies), project)
    }

    fn finish<E>(
        self,
        mut result: Check,
        project: impl FnOnce() -> Result<std::path::PathBuf, E>,
    ) -> Result<Observation, E> {
        if policy::requires_project(result.is_ok(), self.check.project.is_some()) {
            let expected = self.check.project.expect("paired assertion");
            result = projects::references(&project()?, expected);
        }
        Ok(observe(
            self.class_name,
            self.method_name,
            self.test_id,
            result,
        ))
    }
}

pub const METHODS: [Method; 5] = [
    method!(
        "DependencyDirectionTests",
        "EngineReferencesExactlyDeclaredDependencies",
        "e0cc2785-0cea-9b68-e7ac-0f04e139ecaa",
        AssemblyCheck {
            owner: "StrataLint.Engine",
            expected: &[
                "Dunet",
                "Microsoft.CodeAnalysis",
                "Microsoft.CodeAnalysis.CSharp",
                "Pidgin",
                "StrataLint.Engineering",
                "StrataLint.Runtime",
                "Tomlyn",
                "Trureturing.Truth",
                "YamlDotNet",
            ],
            project: None
        }
    ),
    method!(
        "DependencyDirectionTests",
        "CliReferencesExactlyConfigurationEngineScribeTestEvidenceTomlynAndTruth",
        "ce8d24ee-3c2d-d000-14d4-1a4c9051b676",
        AssemblyCheck {
            owner: "StrataLint",
            expected: &[
                "StrataLint.Configuration",
                "StrataLint.Engine",
                "StrataLint.FileMap",
                "StrataLint.Lean",
                "StrataLint.Runtime",
                "StrataLint.Scribe",
                "StrataLint.TestEvidence",
                "Tomlyn",
                "Trureturing.Truth",
            ],
            project: None
        }
    ),
    method!(
        "DependencyDirectionTests",
        "TestEvidenceReferencesOnlyIdentitySchemaAndProcessRuntime",
        "5e7c4204-3fac-4162-7873-6c630b9f48ea",
        AssemblyCheck {
            owner: "StrataLint.TestEvidence",
            expected: &["StrataLint.Engineering", "StrataLint.Runtime"],
            project: Some(&[
                "../StrataLint.Engineering/StrataLint.Engineering.csproj",
                "../StrataLint.Runtime/StrataLint.Runtime.csproj",
            ]),
        }
    ),
    method!(
        "DependencyDirectionTests",
        "ConfigurationReferencesExactlyEngineAndYamlDotNet",
        "8179203c-1324-7919-1500-47807a1e1977",
        AssemblyCheck {
            owner: "StrataLint.Configuration",
            expected: &["StrataLint.Engine", "YamlDotNet"],
            project: None
        }
    ),
    method!(
        "DependencyDirectionTests",
        "ScribeReferencesExactlyEngineJintQuestPdfAndTruth",
        "06f651d0-3239-d35f-7157-d01df6046882",
        AssemblyCheck {
            owner: "StrataLint.Scribe",
            expected: &[
                "Jint",
                "Microsoft.CodeAnalysis",
                "Microsoft.CodeAnalysis.CSharp",
                "QuestPDF",
                "StrataLint.Engine",
                "Trureturing.Truth",
            ],
            project: None
        }
    ),
];

#[must_use]
pub fn evaluate(inputs: Inputs<'_>) -> [Observation; 5] {
    METHODS.map(|m| m.execute(inputs))
}

impl AssemblyCheck {
    fn references(self, assemblies: &Path) -> Check {
        let path = assemblies.join(format!("{}.dll", self.owner));
        let bytes = architecture_checkout::read_input(&path).map_err(|e| {
            (
                FailureKind::InvalidOperation,
                format!("{}: {e}", path.display()),
            )
        })?;
        self.compare(assembly_metadata(&bytes, self.owner), path.display())
    }

    fn compare(
        self,
        metadata: Result<Metadata<'_>, String>,
        label: impl std::fmt::Display,
    ) -> Check {
        let names = metadata
            .and_then(references)
            .map_err(|e| (FailureKind::UnsupportedSyntax, format!("{label}: {e}")))?;
        let mut actual = policy::non_platform(&names);
        actual.sort_unstable_by(|a, b| ordinal(a, b));
        diagnostic::ordered(self.expected, &actual)
    }
}

/// Inspect a managed PE only. Never load a DLL, execute a method or resolve a transitive reference.
pub fn assembly_metadata<'a>(bytes: &'a [u8], owner: &str) -> Result<Metadata<'a>, String> {
    parse_metadata(pe_region(bytes)?.0, owner)
}

fn pe_region(bytes: &[u8]) -> Result<(&[u8], cildec::CliHeader), String> {
    let image = PeImage::parse_with(bytes, Strictness::Strict).map_err(|e| e.to_string())?;
    // PeImage::metadata clips the directory size to the remaining section.
    // Require the full declared extent and one unambiguous table stream.
    let cli = image.cli_header().map_err(|e| e.to_string())?;
    let directory = cli.metadata;
    let region = image
        .rva_slice(directory.rva, directory.size as usize)
        .map_err(|e| e.to_string())?;
    Ok((region, cli))
}

fn parse_metadata<'a>(region: &'a [u8], owner: &str) -> Result<Metadata<'a>, String> {
    let metadata = Metadata::parse_with(region, Strictness::Strict).map_err(|e| e.to_string())?;
    if metadata.stream("#~").is_some() && metadata.stream("#-").is_some() {
        return Err("Multiple assembly table streams.".into());
    }
    let tables = metadata.tables();
    let strings = metadata.strings();
    if strings.data().first() != Some(&0) || strings.data().last() != Some(&0) {
        return Err("Invalid assembly string heap boundary.".into());
    }
    if tables.row_count(TableId::Assembly) != 1 {
        return Err("Expected one assembly definition.".into());
    }
    let definition = tables.row::<AssemblyRow>(1).map_err(|e| e.to_string())?;
    if strings.str_opt(definition.name) != Some(owner) {
        return Err(format!("Expected assembly {owner}."));
    }
    Ok(metadata)
}

fn references(metadata: Metadata<'_>) -> Result<Vec<&str>, String> {
    let strings = metadata.strings();
    metadata
        .tables()
        .iter::<AssemblyRefRow>()
        .map(|(_, row)| {
            let index = row.map_err(|e| e.to_string())?.name;
            let name = strings.str(index).map_err(|e| e.to_string())?;
            if name.is_empty() {
                return Err("Assembly reference has no name.".into());
            }
            Ok(name)
        })
        .collect()
}
