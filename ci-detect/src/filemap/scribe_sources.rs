//! Authenticate source files supplied by the selected FILEMAP Scribe.
use super::{Registry, Result, facts, release};
use std::{os::fd::OwnedFd, path::Path};

struct SourceSet {
    description: &'static str,
    digest_variable: &'static str,
    paths: &'static [&'static str],
}

const FROZEN: SourceSet = SourceSet {
    description: "frozen ledger",
    digest_variable: "TRURETURING_FILEMAP_FROZEN_SOURCES_SHA256",
    paths: &[
        "tools/StrataLint.Engine/Authorization/HeartsAuthorizationLedger.cs",
        "tools/StrataLint.Engine/FrozenState/FrozenStatePath.cs",
        "tools/StrataLint.Engine/FrozenState/FrozenStateRecord.cs",
        "tools/StrataLint.Engine/FrozenState/FrozenStateWriter.cs",
        "tools/StrataLint.Engine/Ledger/Admission/FrozenLedgerDeltaPredicate.cs",
        "tools/StrataLint.Engine/Ledger/Admission/LeanPropositionSourceExtractor.cs",
        "tools/StrataLint.Engine/Ledger/Admission/LeanSourceTokenizer.cs",
        "tools/StrataLint.Engine/Ledger/FrozenContentAddress.cs",
        "tools/StrataLint.Engine/Ledger/FrozenContentModels.cs",
        "tools/StrataLint.Engine/Ledger/FrozenStatementIndex.cs",
    ],
};

const RENDERER: SourceSet = SourceSet {
    description: "renderer",
    digest_variable: "TRURETURING_FILEMAP_RENDERER_SOURCES_SHA256",
    paths: &[
        "tools/StrataLint.Scribe/Library/LibraryNoteCatalog.cs",
        "tools/StrataLint.Scribe/Problems/ProblemCandidateCatalog.cs",
        "tools/StrataLint.Scribe/Projection/StatementProjection.cs",
        "tools/StrataLint.Scribe/Projection/StatementProjectionReconciliation.cs",
        "tools/StrataLint.Scribe/Verification/DescribeRepositoryValidator.cs",
    ],
};

pub(super) const REPORT_PRODUCER_SCOPE_PATH: &str =
    "tools/StrataLint.Engine/RepositoryIo/ReportProducerScope.cs";
const REPORT_PRODUCER: SourceSet = SourceSet {
    description: "report producer",
    digest_variable: "TRURETURING_FILEMAP_REPORT_PRODUCER_SHA256",
    paths: &[REPORT_PRODUCER_SCOPE_PATH],
};

const EMBEDDED_INPUTS: SourceSet = SourceSet {
    description: "embedded Scribe input",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_EMBEDDED_INPUTS_SHA256",
    paths: &[
        "tools/StrataLint.Scribe/Vendor/Katex/katex.min.js",
        "tools/StrataLint.Scribe/packages.lock.json",
    ],
};

const KATEX_NOTICES: SourceSet = SourceSet {
    description: "KaTeX distribution notice",
    digest_variable: "TRURETURING_FILEMAP_KATEX_NOTICES_SHA256",
    paths: &[
        "tools/StrataLint.Scribe/Vendor/Katex/LICENSE",
        "tools/StrataLint.Scribe/Vendor/Katex/README.md",
    ],
};

const SCRIPT_COMPILER: SourceSet = SourceSet {
    description: "Scribe script compiler",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_COMPILER_INPUTS_SHA256",
    paths: &[
        "tools/Architecture/BannedSymbols.Determinism.txt",
        "tools/Architecture/BannedSymbols.Guid.txt",
        "tools/Architecture/BannedSymbols.txt",
        "tools/Architecture/ScribeScriptAllowlist.txt",
    ],
};

const SNAPSHOT_RUNTIME: SourceSet = SourceSet {
    description: "Scribe Git snapshot runtime",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_SNAPSHOT_RUNTIME_SHA256",
    paths: &[
        "tools/StrataLint.Runtime/AssemblyInfo.cs",
        "tools/StrataLint.Runtime/BoundedProcessRunner.cs",
        "tools/StrataLint.Runtime/InfrastructureHangGuard.cs",
        "tools/StrataLint.Runtime/StrataLint.Runtime.csproj",
        "tools/StrataLint.Runtime/packages.lock.json",
    ],
};

const GENERATED_INVENTORY: SourceSet = SourceSet {
    description: "Scribe generated artifact inventory",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_GENERATED_INVENTORY_SHA256",
    paths: &["tools/StrataLint.Engine/Metadata/GeneratedArtifactInventory.cs"],
};

const ENGINE_PROJECT: SourceSet = SourceSet {
    description: "Scribe engine project",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_ENGINE_PROJECT_SHA256",
    paths: &[
        "tools/StrataLint.Engine/AssemblyInfo.cs",
        "tools/StrataLint.Engine/StrataLint.Engine.csproj",
        "tools/StrataLint.Engine/packages.lock.json",
    ],
};

const ENGINEERING_PROJECT: SourceSet = SourceSet {
    description: "Scribe Engineering project",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_ENGINEERING_PROJECT_SHA256",
    paths: &[
        "tools/StrataLint.Engineering/StrataLint.Engineering.csproj",
        "tools/StrataLint.Engineering/packages.lock.json",
    ],
};

const ENGINE_SNAPSHOT: SourceSet = SourceSet {
    description: "Scribe engine snapshot",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_ENGINE_SNAPSHOT_SHA256",
    paths: &[
        "tools/StrataLint.Engine/Snapshot/CanonicalSnapshot.cs",
        "tools/StrataLint.Engine/Snapshot/CanonicalStatementWriter.cs",
        "tools/StrataLint.Engine/Snapshot/GitIndexRepositoryFiles.cs",
        "tools/StrataLint.Engine/Snapshot/HistoricalTheoryPaths.cs",
        "tools/StrataLint.Engine/Snapshot/LeanReportScope.cs",
        "tools/StrataLint.Engine/Snapshot/RawLeanReportArtifact.cs",
        "tools/StrataLint.Engine/Snapshot/RepositorySnapshot.cs",
        "tools/StrataLint.Engine/Snapshot/ToolsRelease.cs",
    ],
};

const ENGINE_DAG: SourceSet = SourceSet {
    description: "Scribe engine DAG",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_ENGINE_DAG_SHA256",
    paths: &[
        "tools/StrataLint.Engine/Dag/LeanImportAdjacency.cs",
        "tools/StrataLint.Engine/Dag/LeanTruthStates.cs",
    ],
};

const ENGINE_COMPILED_RULES: SourceSet = SourceSet {
    description: "Scribe engine rule and anchor",
    digest_variable: "TRURETURING_FILEMAP_SCRIBE_ENGINE_COMPILED_RULES_SHA256",
    paths: &[
        "tools/StrataLint.Engine/Anchors/Anchor.cs",
        "tools/StrataLint.Engine/Anchors/AnchorSchemes.cs",
        "tools/StrataLint.Engine/Anchors/LeanImportClosure.cs",
        "tools/StrataLint.Engine/Rules/Anchors/AnchorReferenceRule.cs",
        "tools/StrataLint.Engine/Rules/CurrentCapacity.cs",
        "tools/StrataLint.Engine/Rules/ModuleStateGateRule.cs",
        "tools/StrataLint.Engine/Rules/RegImplementationBoundary.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.Admission.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.Applicability.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.Content.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.Formulas.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.FrozenState.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.Helpers.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.Ledger.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.Projections.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.StructuredScan.cs",
        "tools/StrataLint.Engine/Rules/RepositoryRules.cs",
        "tools/StrataLint.Engine/Rules/RuleCatalog.cs",
        "tools/StrataLint.Engine/Rules/RuleEngine.cs",
        "tools/StrataLint.Engine/Rules/Scoping/RepositoryRules.Affected.cs",
        "tools/StrataLint.Engine/Rules/Scoping/StrataLintEngineBuildInputs.cs",
        "tools/StrataLint.Engine/Rules/ScribeBudget/RepositoryRules.ScribeBudget.cs",
        "tools/StrataLint.Engine/Rules/ScribeBudget/ScribeLegacyConstructorScanner.cs",
        "tools/StrataLint.Engine/Rules/ScribeNarrative/RepositoryRules.ScribeNarrative.cs",
        "tools/StrataLint.Engine/Rules/ScribeNarrative/ScribeEmissionAttestation.cs",
        "tools/StrataLint.Engine/Rules/ScribeNarrative/ScribeNarrativeScanner.cs",
        "tools/StrataLint.Engine/Rules/TheoryGeneration/DeclaredTemplateBindingRule.cs",
        "tools/StrataLint.Engine/Rules/TheoryGeneration/DuplicateStatementAdvisory.cs",
        "tools/StrataLint.Engine/Rules/TheoryGeneration/LeanDeclarationSourceNames.cs",
        "tools/StrataLint.Engine/Rules/TheoryGeneration/UtilityAdmissionRule.cs",
        "tools/StrataLint.Engine/Rules/TheoryGeneration/UtilityDeclarationValidator.cs",
        "tools/StrataLint.Engine/Rules/TheoryGeneration/UtilitySyntax.cs",
        "tools/StrataLint.Engine/Rules/Trust/JudgeSurfaceGitArguments.cs",
        "tools/StrataLint.Engine/Rules/Trust/JudgeSurfaceGitOptionTables.cs",
        "tools/StrataLint.Engine/Rules/Trust/JudgeSurfaceGitOptions.cs",
        "tools/StrataLint.Engine/Rules/Trust/JudgeSurfaceRevisionScanner.cs",
        "tools/StrataLint.Engine/Rules/Trust/JudgeSurfaceShellLexer.cs",
        "tools/StrataLint.Engine/Rules/Trust/RepositoryRules.JudgeSurface.cs",
    ],
};

impl SourceSet {
    fn members(&self, package: &OwnedFd, expected: &str) -> Result<Vec<(String, Vec<u8>)>> {
        if !crate::policy::tools_release_digest(expected.as_bytes()) {
            return Err(format!(
                "{}: expected a SHA-256 digest",
                self.digest_variable
            ));
        }
        let mut files = Vec::with_capacity(self.paths.len());
        let mut records = Vec::new();
        for &path in self.paths {
            let bytes = release::read_plain_source(package, path)?;
            records.extend_from_slice(path.as_bytes());
            records.extend_from_slice(b"\x00100644\x00");
            records.extend_from_slice(crate::sha256_hex(&bytes).as_bytes());
            records.push(0);
            files.push((path.to_owned(), bytes));
        }
        if crate::sha256_hex(&records) != expected {
            return Err(format!(
                "{} sources differ from the registered Scribe package",
                self.description
            ));
        }
        Ok(files)
    }
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    let selected: Vec<_> = [
        &FROZEN,
        &RENDERER,
        &REPORT_PRODUCER,
        &EMBEDDED_INPUTS,
        &SCRIPT_COMPILER,
        &KATEX_NOTICES,
        &SNAPSHOT_RUNTIME,
        &GENERATED_INVENTORY,
        &ENGINE_PROJECT,
        &ENGINEERING_PROJECT,
        &ENGINE_SNAPSHOT,
        &ENGINE_DAG,
        &ENGINE_COMPILED_RULES,
    ]
    .into_iter()
    .filter_map(|set| std::env::var_os(set.digest_variable).map(|digest| (set, digest)))
    .collect();
    let profile = super::snapshot_decoder::PROFILE;
    if selected.is_empty()
        || !registry.tracked_judge_program(profile, rows.iter().find(|row| row.path == profile))
    {
        return Ok(());
    }
    let files = facts::with_filemap_scribe(|package| {
        let directory = release::open_root(package)?;
        let mut files = Vec::new();
        for (set, digest) in &selected {
            let expected = digest
                .to_str()
                .ok_or_else(|| format!("{}: invalid digest", set.digest_variable))?;
            files.extend(set.members(&directory, expected)?);
        }
        Ok(files)
    })?;
    facts::supply_published(root, rows, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn embedded_inputs_require_both_registered_resources() {
        check_required_members(&EMBEDDED_INPUTS);
    }

    #[test]
    fn katex_distribution_requires_the_license_and_source_notice() {
        check_required_members(&KATEX_NOTICES);
    }

    #[test]
    fn script_compiler_requires_all_four_deployed_inputs() {
        assert_eq!(SCRIPT_COMPILER.paths.len(), 4);
        check_required_members(&SCRIPT_COMPILER);
    }

    #[test]
    fn snapshot_runtime_requires_its_compiled_sources_project_and_lock() {
        check_required_members(&SNAPSHOT_RUNTIME);
    }

    #[test]
    fn generated_inventory_requires_the_registered_engine_document() {
        check_required_members(&GENERATED_INVENTORY);
    }

    #[test]
    fn engine_project_requires_the_assembly_declarations_project_and_lock() {
        check_required_members(&ENGINE_PROJECT);
    }

    #[test]
    fn engineering_project_requires_its_selected_project_and_lock() {
        check_required_members(&ENGINEERING_PROJECT);
    }

    #[test]
    fn engine_snapshot_requires_all_eight_compiled_sources() {
        check_required_members(&ENGINE_SNAPSHOT);
    }

    #[test]
    fn engine_dag_requires_both_compiled_sources() {
        check_required_members(&ENGINE_DAG);
    }

    #[test]
    fn engine_rules_require_each_compiler_document() {
        check_required_members(&ENGINE_COMPILED_RULES);
    }

    fn check_required_members(set: &SourceSet) {
        let install = tempfile::tempdir().unwrap();
        let mut records = Vec::new();
        for &path in set.paths {
            let source = install.path().join(path);
            fs::create_dir_all(source.parent().unwrap()).unwrap();
            fs::write(source, path).unwrap();
            records.extend(
                format!(
                    "{path}\x00100644\x00{}\x00",
                    crate::sha256_hex(path.as_bytes())
                )
                .bytes(),
            );
        }
        let directory = release::open_root(install.path()).unwrap();
        let digest = crate::sha256_hex(&records);
        let rows = set.members(&directory, &digest).unwrap();
        assert_eq!(
            rows.iter()
                .map(|(path, _)| path.as_str())
                .collect::<Vec<_>>(),
            set.paths
        );
        for &path in set.paths {
            let source = install.path().join(path);
            fs::write(&source, b"changed").unwrap();
            assert!(set.members(&directory, &digest).is_err());
            fs::remove_file(&source).unwrap();
            assert!(set.members(&directory, &digest).is_err());
            fs::write(source, path).unwrap();
        }
        assert_eq!(set.members(&directory, &digest).unwrap(), rows);
    }

    #[test]
    fn frozen_inputs_bind_paths_git_modes_and_content() {
        let install = tempfile::tempdir().unwrap();
        let directory = install.path();
        let mut records = Vec::new();
        let bytes = b"namespace StrataLint.Engine; public class Fixture {}";
        for &name in FROZEN.paths {
            let path = directory.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, bytes).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o664)).unwrap();
            records.extend(format!("{name}\x00100644\x00{}\x00", crate::sha256_hex(bytes)).bytes());
        }
        let root = release::open_root(directory).unwrap();
        let expected = crate::sha256_hex(&records);
        assert_eq!(
            FROZEN.members(&root, &expected).unwrap().len(),
            FROZEN.paths.len()
        );
        let path = directory.join(FROZEN.paths[0]);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(FROZEN.members(&root, &expected).is_ok());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(FROZEN.members(&root, &expected).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(&path, b"changed").unwrap();
        assert!(FROZEN.members(&root, &expected).is_err());
        fs::remove_file(&path).unwrap();
        assert!(FROZEN.members(&root, &expected).is_err());
        symlink(directory.join(FROZEN.paths[1]), &path).unwrap();
        assert!(FROZEN.members(&root, &expected).is_err());
    }
    #[test]
    fn renderer_inputs_are_bound_to_their_own_registered_set() {
        let install = tempfile::tempdir().unwrap();
        let mut records = Vec::new();
        for &path in RENDERER.paths {
            let file = install.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, path.as_bytes()).unwrap();
            records.extend(
                format!(
                    "{path}\x00100644\x00{}\x00",
                    crate::sha256_hex(path.as_bytes())
                )
                .bytes(),
            );
        }
        let root = release::open_root(install.path()).unwrap();
        let digest = crate::sha256_hex(&records);
        let members = RENDERER.members(&root, &digest).unwrap();
        assert_eq!(members.len(), RENDERER.paths.len());
        assert!(members.iter().all(|(path, bytes)| path.as_bytes() == bytes));
        assert!(FROZEN.members(&root, &digest).is_err());
        fs::write(install.path().join(RENDERER.paths[0]), b"changed").unwrap();
        assert!(RENDERER.members(&root, &digest).is_err());
    }
}
