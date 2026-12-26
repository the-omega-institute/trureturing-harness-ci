//! Direct references of the five selected production assemblies.
//! The caller authenticates the assembly directory and selects the project file.
use crate::{Check, FailureKind, Observation, diagnostic, observe, ordinal, policy, projects};
use cildec::{
    Metadata, PeImage, Strictness, TableId,
    tables::{AssemblyRefRow, AssemblyRow},
};
use std::path::Path;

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
    check: fn(Inputs<'_>) -> Check,
}

impl Method {
    #[must_use]
    pub fn execute(&self, inputs: Inputs<'_>) -> Observation {
        observe(
            self.class_name,
            self.method_name,
            self.test_id,
            (self.check)(inputs),
        )
    }
}

pub const METHODS: [Method; 5] = [
    method!(
        "DependencyDirectionTests",
        "EngineReferencesExactlyDeclaredDependencies",
        "e0cc2785-0cea-9b68-e7ac-0f04e139ecaa",
        |i| i.check(
            "StrataLint.Engine",
            &[
                "Dunet",
                "Microsoft.CodeAnalysis",
                "Microsoft.CodeAnalysis.CSharp",
                "Pidgin",
                "StrataLint.Engineering",
                "StrataLint.Runtime",
                "Tomlyn",
                "Trureturing.Truth",
                "YamlDotNet",
            ]
        )
    ),
    method!(
        "DependencyDirectionTests",
        "CliReferencesExactlyConfigurationEngineScribeTestEvidenceTomlynAndTruth",
        "ce8d24ee-3c2d-d000-14d4-1a4c9051b676",
        |i| i.check(
            "StrataLint",
            &[
                "StrataLint.Configuration",
                "StrataLint.Engine",
                "StrataLint.FileMap",
                "StrataLint.Lean",
                "StrataLint.Runtime",
                "StrataLint.Scribe",
                "StrataLint.TestEvidence",
                "Tomlyn",
                "Trureturing.Truth",
            ]
        )
    ),
    method!(
        "DependencyDirectionTests",
        "TestEvidenceReferencesOnlyIdentitySchemaAndProcessRuntime",
        "5e7c4204-3fac-4162-7873-6c630b9f48ea",
        |i| {
            i.check(
                "StrataLint.TestEvidence",
                &["StrataLint.Engineering", "StrataLint.Runtime"],
            )?;
            projects::references(
                i.test_evidence_project,
                &[
                    "../StrataLint.Engineering/StrataLint.Engineering.csproj",
                    "../StrataLint.Runtime/StrataLint.Runtime.csproj",
                ],
            )
        }
    ),
    method!(
        "DependencyDirectionTests",
        "ConfigurationReferencesExactlyEngineAndYamlDotNet",
        "8179203c-1324-7919-1500-47807a1e1977",
        |i| i.check(
            "StrataLint.Configuration",
            &["StrataLint.Engine", "YamlDotNet"]
        )
    ),
    method!(
        "DependencyDirectionTests",
        "ScribeReferencesExactlyEngineJintQuestPdfAndTruth",
        "06f651d0-3239-d35f-7157-d01df6046882",
        |i| i.check(
            "StrataLint.Scribe",
            &[
                "Jint",
                "Microsoft.CodeAnalysis",
                "Microsoft.CodeAnalysis.CSharp",
                "QuestPDF",
                "StrataLint.Engine",
                "Trureturing.Truth",
            ]
        )
    ),
];

#[must_use]
pub fn evaluate(inputs: Inputs<'_>) -> [Observation; 5] {
    METHODS.map(|m| m.execute(inputs))
}

impl Inputs<'_> {
    fn check(self, owner: &str, expected: &[&str]) -> Check {
        let path = self.assemblies.join(format!("{owner}.dll"));
        let bytes = std::fs::read(&path).map_err(|e| {
            (
                FailureKind::InvalidOperation,
                format!("{}: {e}", path.display()),
            )
        })?;
        let names = references(&bytes, owner).map_err(|e| {
            (
                FailureKind::UnsupportedSyntax,
                format!("{}: {e}", path.display()),
            )
        })?;
        let mut actual = policy::non_platform(&names);
        actual.sort_unstable_by(|a, b| ordinal(a, b));
        diagnostic::ordered(expected, &actual)
    }
}

// Read only metadata. Never load a DLL, execute a method or resolve a transitive reference.
pub fn assembly_metadata<'a>(bytes: &'a [u8], owner: &str) -> Result<Metadata<'a>, String> {
    let image = PeImage::parse_with(bytes, Strictness::Strict).map_err(|e| e.to_string())?;
    // PeImage::metadata clips the directory size to the remaining section.
    // Require the full declared extent and one unambiguous table stream.
    let directory = image.cli_header().map_err(|e| e.to_string())?.metadata;
    let region = image
        .rva_slice(directory.rva, directory.size as usize)
        .map_err(|e| e.to_string())?;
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

fn references<'a>(bytes: &'a [u8], owner: &str) -> Result<Vec<&'a str>, String> {
    let metadata = assembly_metadata(bytes, owner)?;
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
