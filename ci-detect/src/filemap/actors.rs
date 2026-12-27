use super::{
    Result, compiled_judge,
    conform::{Candidate, Finding, add},
    entry::{Entry, Kind, Plane},
    facts::read_text,
    lean_report,
};
use regex::Regex;
use std::{collections::HashSet, path::Path, sync::LazyLock};

const PATH_POLICY: &str = "tools/StrataLint.Engine/Coordinates/RepositoryPathPolicy.cs";

const WORDS: &[&str] = &[
    "GitHub-Actions",
    "Lean",
    "Scribe",
    "StrataLint",
    "agent",
    "architecture-tests",
    "automation",
    "BannedApiAnalyzers",
    "developer",
    "dotnet",
    "git",
    "make-gate",
    "repository-policy",
    "dotnet-build",
    "dotnet-test",
    "lean-build",
    "lean-inspector",
    "reader",
    "harness-gate",
    "none",
];

// RepositoryRules.CreateRegistrations at the fixed FILEMAP reference. RuleId's
// syntax alone also admits IDs that have no descriptor.
const DESCRIPTORS: &[&str] = &[
    "SL-001", "SL-002", "SL-003", "SL-004", "SL-006", "SL-007", "SL-008", "SL-009", "SL-010",
    "SL-011", "SL-012", "SL-013", "SL-014", "SL-015", "SL-017", "SL-019", "SL-020", "SL-021",
    "SL-022", "SL-023", "SL-025", "SL-026", "SL-028", "SL-030", "SL-031", "SL-032", "SL-034",
];

pub(super) const ENGINEERING_READER: &str = "EngineeringProjectRegistry";
const DOMAINS_LOADER: &str = "DomainsLoader";
pub(super) const CI_UNIT_CONTRACT: &str = "CiUnitContract";

const DATA_VERIFIERS: &[(&str, &str)] = &[
    (
        "RegisteredCheckMaterials",
        "tools/StrataLint.Engine/RepositoryIo/RegisteredCheckMaterials.cs",
    ),
    (
        ENGINEERING_READER,
        "tools/StrataLint.Engine/RepositoryIo/EngineeringProjectRegistry.cs",
    ),
    (
        "BackfillInventoryLoader",
        "tools/StrataLint.Engine/Rules/Backfill/BackfillInventoryLoader.cs",
    ),
    (CI_UNIT_CONTRACT, "tools/scripts/workflow/ci_contract.py"),
    (
        "FileMapLoader",
        "tools/StrataLint.Engine/RepositoryIo/FileMapManifest.cs",
    ),
    (
        "FrozenStateRecordLoader",
        "tools/StrataLint.Engine/FrozenState/FrozenStateRecord.cs",
    ),
    (super::gate_authority::LOADER, super::gate_authority::SOURCE),
    (
        "LibraryNoteCatalog",
        "tools/StrataLint.Scribe/Library/LibraryNoteCatalog.cs",
    ),
    (lean_report::VERIFIER, lean_report::SOURCE),
    (compiled_judge::LEAN_BUILD, compiled_judge::SOURCE),
    (
        "lean-inspector",
        "tools/scripts/report/lean-report-scoped.sh",
    ),
    (
        "ToolsRelease",
        "tools/StrataLint.Engine/Snapshot/ToolsRelease.cs",
    ),
    (
        super::archive_paths::VERIFIER,
        "tools/scripts/worktree/lean_actions.py",
    ),
    (
        "ProblemCandidateCatalog",
        "tools/StrataLint.Scribe/Problems/ProblemCandidateCatalog.cs",
    ),
    (
        DOMAINS_LOADER,
        "tools/StrataLint.Configuration/DomainsLoader.cs",
    ),
    (
        "ReportProducerScope",
        super::scribe_sources::REPORT_PRODUCER_SCOPE_PATH,
    ),
    (
        "ScribeEmitter",
        "tools/StrataLint.Scribe/Emission/ScribeEmitter.cs",
    ),
    (
        "ScribeCompiler",
        "tools/StrataLint.Scribe/Scripting/ScribeScriptHost.cs",
    ),
    (
        super::snapshot_decoder::VERIFIER,
        super::snapshot_decoder::SOURCE,
    ),
    (
        "StatementProjectionFixtureLoader",
        "tools/StrataLint.Scribe/Projection/StatementProjection.cs",
    ),
    (
        "YamlSubsetParser",
        "tools/Trureturing.Truth/YamlSubsetParser.cs",
    ),
];

static TYPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:class|record|interface|struct)[\p{Z}\t\n\v\f\r\u{85}]+([A-Za-z_][A-Za-z0-9_]*)",
    )
    .unwrap()
});
pub(super) fn declares_type(bytes: &[u8], name: &str) -> Result<bool> {
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    Ok(TYPES.captures_iter(text).any(|capture| &capture[1] == name))
}

static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\ASL-\d{3}\n?\z").unwrap());

pub(super) fn available_verifiers(candidate: &Candidate) -> Result<HashSet<&'static str>> {
    let mut available = HashSet::new();
    for &(name, path) in DATA_VERIFIERS {
        if !matches!(candidate.registry.matches(path).as_slice(), [entry] if entry.kind == Kind::Program)
        {
            continue;
        }
        let present = match candidate.published_contents(path) {
            Some(bytes) => declares_type(bytes, name)?,
            None => Path::new(path).is_file(),
        };
        if present {
            available.insert(name);
        }
    }
    Ok(available)
}

#[derive(Default)]
pub(super) struct RegistryInputs<'a> {
    pub filemap: HashSet<&'a str>,
    pub domains: bool,
    pub engineering: bool,
    pub lean_report: bool,
    pub reg_inspector: bool,
    pub omega_release: bool,
    pub omega_path_rejected: bool,
    pub admission: bool,
    pub gate_authority: bool,
    pub headroom: Option<&'static str>,
    pub readers: super::admission_readers::Readers,
}

impl RegistryInputs<'_> {
    fn roles(&self, pattern: &str, name: &str) -> crate::policy::RegistryRoles {
        if name == super::headroom::READER {
            return crate::policy::filemap_headroom_roles(
                self.headroom.unwrap_or(""),
                pattern,
                name,
            );
        }
        if let Some(roles) = self.readers.roles(pattern, name) {
            return roles;
        }
        if pattern == super::admission::BINDING {
            return crate::policy::filemap_admission_roles(self.admission, name);
        }
        if pattern == super::gate_authority::CATALOG {
            return crate::policy::filemap_gate_authority_roles(self.gate_authority, name);
        }
        let (loaded, loader, checker) = match pattern {
            super::paths::DOMAIN_PATH => (self.domains, name == DOMAINS_LOADER, false),
            super::dependencies::ENGINEERING => {
                (self.engineering, name == ENGINEERING_READER, false)
            }
            _ => (
                self.filemap.contains(pattern),
                name == "FileMapLoader",
                name == "FileMapPolicy",
            ),
        };
        crate::policy::filemap_registry_roles(loaded, loader, checker)
    }
}

const FILEMAP_PROJECTION: &str = "Generated/FILEMAP.md";
const FILEMAP_ARTIFACT: &str = "A-FILEMAP";
const FILEMAP_EMITTER: &str = "FileMapEmitter";

fn projection_registered(
    registry: &super::Registry,
    generated: &[super::facts::GeneratedRow],
) -> bool {
    let entries = registry.matches(FILEMAP_PROJECTION);
    let [entry] = entries.as_slice() else {
        return false;
    };
    entry.pattern() == FILEMAP_PROJECTION
        && entry.kind == Kind::Generated
        && entry.local()
        && entry.artifact == FILEMAP_ARTIFACT
        && entry.producer() == FILEMAP_EMITTER
        && generated.iter().any(|row| {
            row.path == FILEMAP_PROJECTION
                && row.artifact_id == FILEMAP_ARTIFACT
                && row.producer == FILEMAP_EMITTER
        })
}

pub(super) struct ScribeRoles {
    pub emitter_and_compiler: bool,
    pub release: bool,
    pub fetch: bool,
    pub sdk: bool,
    pub report: bool,
}

fn scribe_report_role(observed: bool, entry: &Entry, name: &str, field: &str) -> bool {
    crate::policy::filemap_scribe_report_role(
        observed,
        entry.kind == Kind::Data && entry.plane == Plane::Judge,
        entry.row.runtime_disposition == "committed-source",
        entry.pattern(),
        name,
        field,
    )
}

pub(super) fn inspect(
    candidate: &Candidate,
    scribe: ScribeRoles,
    deposit_writer: bool,
    generated: &[super::facts::GeneratedRow],
    registry_inputs: &RegistryInputs<'_>,
    findings: &mut Vec<Finding>,
) -> Result<()> {
    let manifest = candidate.registry;
    let scribe_projection =
        scribe.emitter_and_compiler && projection_registered(manifest, generated);
    let mut declared = HashSet::new();
    if scribe.emitter_and_compiler {
        declared.insert("ScribeEmitter".to_owned());
    }
    for row in &candidate.present {
        if row.path.ends_with(".cs") {
            let text = row.read_text()?;
            declared.extend(
                TYPES
                    .captures_iter(&text)
                    .map(|capture| capture[1].to_owned()),
            );
        }
    }

    let mut composition = None;
    for entry in &manifest.entries {
        let path = entry.pattern();
        let fields = std::iter::once(("produced_by", entry.producer()))
            .chain(
                entry
                    .consumers
                    .iter()
                    .map(|name| ("consumed_by", name.as_str())),
            )
            .chain(
                entry
                    .verifiers
                    .iter()
                    .filter(|_| entry.kind != Kind::Data)
                    .map(|name| ("verified_by", name.as_str())),
            );
        for (field, name) in fields {
            let fallback = crate::policy::filemap_actor_resolves(
                WORDS.contains(&name),
                declared.contains(name)
                    || crate::policy::filemap_deposit_consumer(
                        deposit_writer,
                        entry.kind == Kind::Data
                            && entry.plane == Plane::Content
                            && entry.row.runtime_disposition == "committed-source",
                        path.starts_with("Golden/Frozen/state/") && path.ends_with(".json"),
                        name,
                        field,
                    )
                    || scribe_report_role(scribe.report, entry, name, field)
                    || field == "consumed_by" && registry_inputs.roles(path, name).consumer
                    || crate::policy::filemap_projection_role(
                        scribe_projection && name == FILEMAP_EMITTER,
                        registry_inputs.filemap.contains(path),
                        field == "consumed_by",
                        path == FILEMAP_PROJECTION,
                        matches!(field, "produced_by" | "verified_by"),
                    )
                    || crate::policy::filemap_scribe_generated_role(
                        scribe.release,
                        scribe.sdk,
                        path,
                        entry.kind == Kind::Generated,
                        &entry.row.runtime_disposition,
                        name,
                        field,
                    ),
                entry.kind == Kind::Data && DESCRIPTORS.contains(&name),
                entry.kind == Kind::Ledger && field == "verified_by" && RULE.is_match(name),
            );
            if !crate::policy::filemap_scribe_fetch_role(
                scribe.fetch,
                path,
                entry.kind == Kind::Generated,
                &entry.row.runtime_disposition,
                name,
                field,
                fallback,
            ) {
                add(
                    findings,
                    "FILEMAP-ACTOR-DANGLING",
                    path,
                    format!(
                        "{field} names {name}, which is neither a declared type nor a deliberate word"
                    ),
                );
            }
            if entry.kind == Kind::Program && name == "RepositoryPathPolicy" {
                let live = match composition {
                    Some(live) => live,
                    None => {
                        let live = Path::new(PATH_POLICY).is_file()
                            && read_text(PATH_POLICY)?
                                .contains("IsBlueprintContentCompositionBuildFile");
                        composition = Some(live);
                        live
                    }
                };
                if !live {
                    add(
                        findings,
                        "FILEMAP-PROGRAM-ACTOR",
                        path,
                        format!(
                            "program actor {name} has no live Blueprint composition consumer: {PATH_POLICY}"
                        ),
                    );
                }
            }
        }
    }
    Ok(())
}

pub(super) fn inspect_verifiers(
    manifest: &super::Registry,
    available: &HashSet<&str>,
    registry_inputs: &RegistryInputs<'_>,
    native_unit_registry: bool,
    native_archive: bool,
    scribe_report: bool,
    scoped_lean_source: bool,
    findings: &mut Vec<Finding>,
) {
    use crate::policy::DataVerifier;
    // A declaration cannot opt out of the path requirement by changing its kind.
    if registry_inputs.omega_path_rejected {
        add(
            findings,
            "FILEMAP-DATA-VERIFIER",
            super::omega_release::DATA,
            "expected a unique literal judge data registration with a verified OmegaMathRelease executable",
        );
    }
    let scoped_lean_program =
        scoped_lean_source && manifest.registered_judge_program(compiled_judge::SOURCE);
    for entry in manifest
        .entries
        .iter()
        .filter(|entry| entry.kind == Kind::Data)
    {
        let path = entry.pattern();
        let resolve = |name: &str| {
            let general = available.contains(name)
                || crate::policy::filemap_scoped_lean_verifier(
                    scoped_lean_program,
                    registry_inputs.reg_inspector,
                    entry.kind == Kind::Data && entry.plane == Plane::Content,
                    entry.row.runtime_disposition == "committed-source",
                    entry.consumers.iter().any(|consumer| consumer == "Lean"),
                    path,
                    name,
                )
                || lean_report::verifier_role(registry_inputs.lean_report, entry, name)
                || scribe_report_role(scribe_report, entry, name, "verified_by")
                || registry_inputs.roles(path, name).data_verifier
                || crate::policy::filemap_registered_verifier(
                    native_archive,
                    path == super::archive_paths::MANIFEST,
                    name == super::archive_paths::VERIFIER,
                )
                || crate::policy::filemap_registered_verifier(
                    native_unit_registry,
                    path == crate::CI_UNIT_REGISTRY,
                    name == CI_UNIT_CONTRACT,
                );
            crate::policy::filemap_data_verifier(
                path,
                name,
                registry_inputs.omega_release,
                general,
                !general && RULE.is_match(name),
            )
        };
        let reported = registry_inputs.omega_path_rejected && path == super::omega_release::DATA;
        if !reported
            && !entry
                .verifiers
                .iter()
                .any(|name| matches!(resolve(name), DataVerifier::Resolved))
        {
            add(
                findings,
                "FILEMAP-DATA-VERIFIER",
                path,
                "data pattern names no existing loader/schema verifier",
            );
        }
        for name in &entry.verifiers {
            if matches!(resolve(name), DataVerifier::Dangling) {
                add(
                    findings,
                    "FILEMAP-DATA-VERIFIER-DANGLING",
                    path,
                    if path == super::omega_release::DATA {
                        format!(
                            "verified_by names {name}, but this data requires OmegaMathRelease alone with a verified executable"
                        )
                    } else {
                        format!(
                            "verified_by names {name}, which is neither a known loader/schema verifier nor a rule id"
                        )
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filemap::{Registry, entry, facts::GeneratedRow};

    #[test]
    fn observed_admission_roles_resolve_the_binding_only() {
        for observed in [false, true] {
            let inputs = RegistryInputs {
                admission: observed,
                ..Default::default()
            };
            for (path, name, consumer, verifier) in [
                (
                    super::super::admission::BINDING,
                    "ProtectedSourceRuleBuildInputs",
                    observed,
                    false,
                ),
                (
                    super::super::admission::BINDING,
                    "trureturing-admission",
                    false,
                    observed,
                ),
                (super::super::admission::BINDING, "other", false, false),
                (
                    "Meta/unrelated.json",
                    "ProtectedSourceRuleBuildInputs",
                    false,
                    false,
                ),
                ("Meta/unrelated.json", "trureturing-admission", false, false),
            ] {
                let roles = inputs.roles(path, name);
                assert_eq!((roles.consumer, roles.data_verifier), (consumer, verifier));
            }
        }
    }

    #[test]
    fn scoped_lean_source_removes_only_the_six_warranted_findings() {
        let data = |pattern: &str, plane: &str, consumer: &str| {
            entry::parse(
                &format!(
                    r#"pattern = "{pattern}"
                    artifact_id = "none"
                    kind = "data"
                    admission_plane = "{plane}"
                    produced_by = "none"
                    consumed_by = ["{consumer}"]
                    verified_by = ["lean-build", "lean-inspector"]
                    runtime_disposition = "committed-source""#,
                )
                .parse()
                .unwrap(),
                "fixture",
            )
            .ok()
            .unwrap()
        };
        let program = entry::parse(
            &r#"pattern = "tools/scripts/worktree/lean-cache-run.sh"
                artifact_id = "none"
                kind = "program"
                admission_plane = "judge"
                produced_by = "none"
                consumed_by = ["automation"]
                verified_by = ["make-gate"]
                runtime_disposition = "committed-source""#
                .parse()
                .unwrap(),
            "fixture",
        )
        .ok()
        .unwrap();
        let mut registry = Registry {
            entries: vec![
                data("Reg/Catalogs/**/*.lean", "content", "Lean"),
                data("Reg/D5/**/*.lean", "content", "Lean"),
                data("Reg/Support/**/*.lean", "content", "Lean"),
                data("Reg/Other/**/*.lean", "content", "Lean"),
                data("Reg/D5/*.lean", "content", "Lean"),
            ],
            residence_violations: 0,
            evidence: vec![],
            documents: vec![],
        };
        let findings = |registry: &Registry, observed, live| {
            let mut findings = vec![];
            inspect_verifiers(
                registry,
                &if live {
                    HashSet::from(["lean-build"])
                } else {
                    HashSet::new()
                },
                &RegistryInputs::default(),
                false,
                false,
                false,
                observed,
                &mut findings,
            );
            findings
                .into_iter()
                .map(|finding| (finding.path, finding.code, finding.message))
                .collect::<Vec<_>>()
        };
        let original = findings(&registry, false, false);
        assert_eq!(original.len(), 15);
        assert_eq!(findings(&registry, true, false), original);

        registry.entries.push(program);
        let observed = findings(&registry, true, false);
        assert_eq!(findings(&registry, false, false), original);
        let mut expected = original.clone();
        expected.retain(|(path, code, message)| {
            !matches!(
                path.as_str(),
                "Reg/Catalogs/**/*.lean" | "Reg/D5/**/*.lean" | "Reg/Support/**/*.lean"
            ) || *code == "FILEMAP-DATA-VERIFIER-DANGLING" && message.contains("lean-inspector")
        });
        assert_eq!(observed, expected);
        assert_eq!(original.len() - observed.len(), 6);
        assert_eq!(findings(&registry, false, true).len(), 5);

        registry.entries[0] = data("Reg/Catalogs/**/*.lean", "judge", "Lean");
        registry.entries[1] = data("Reg/D5/**/*.lean", "content", "reader");
        let observed = findings(&registry, true, false);
        assert_eq!(observed.len(), 13);
        registry.entries[5].kind = Kind::Truth;
        assert_eq!(findings(&registry, true, false), original);
    }

    #[test]
    fn engineering_manifest_roles_are_independent_of_materials_and_domains() {
        let path = super::super::dependencies::ENGINEERING;
        for (observed, pattern, name, expected) in [
            (true, path, ENGINEERING_READER, true),
            (false, path, ENGINEERING_READER, false),
            (true, path, "RegisteredCheckMaterials", false),
            (true, path, DOMAINS_LOADER, false),
            (
                true,
                super::super::paths::DOMAIN_PATH,
                ENGINEERING_READER,
                false,
            ),
        ] {
            let inputs = RegistryInputs {
                engineering: observed,
                ..Default::default()
            };
            let roles = inputs.roles(pattern, name);
            assert_eq!((roles.consumer, roles.data_verifier), (expected, expected));
        }
    }

    #[test]
    fn installed_report_reader_supplies_only_its_named_data_verifier() {
        let data = |pattern| {
            entry::parse(
                &format!(
                    r#"pattern = "{pattern}"
                    artifact_id = "none"
                    kind = "data"
                    admission_plane = "judge"
                    produced_by = "none"
                    consumed_by = ["lean-inspector"]
                    verified_by = ["LeanReportSelection", "OtherReader"]
                    runtime_disposition = "committed-source""#,
                )
                .parse()
                .unwrap(),
                "fixture",
            )
            .ok()
            .unwrap()
        };
        let registry = Registry {
            entries: vec![data(lean_report::MANIFEST), data("other.json")],
            residence_violations: 0,
            evidence: vec![],
            documents: vec![],
        };
        let mut findings = vec![];
        inspect_verifiers(
            &registry,
            &HashSet::new(),
            &RegistryInputs {
                lean_report: true,
                ..Default::default()
            },
            false,
            false,
            false,
            false,
            &mut findings,
        );
        assert_eq!(findings.len(), 4);
        assert_eq!(findings[0].path, lean_report::MANIFEST);
        assert_eq!(findings[0].code, "FILEMAP-DATA-VERIFIER-DANGLING");
        assert!(findings[0].message.contains("OtherReader"));
        assert!(
            findings[1..]
                .iter()
                .all(|finding| finding.path == "other.json")
        );
    }

    #[test]
    fn installed_gate_authority_roles_require_its_catalog_and_verified_input() {
        let catalog = super::super::gate_authority::CATALOG;
        let loader = super::super::gate_authority::LOADER;
        let verifier = super::super::admission::VERIFIER;
        for (path, observed, name, expected) in [
            (catalog, true, loader, (true, false)),
            (catalog, true, verifier, (false, true)),
            (catalog, false, loader, (false, false)),
            (catalog, false, verifier, (false, false)),
            (catalog, true, "FileMapLoader", (false, false)),
            ("Golden/other.toml", true, loader, (false, false)),
            ("Golden/other.toml", true, verifier, (false, false)),
        ] {
            let inputs = RegistryInputs {
                gate_authority: observed,
                ..Default::default()
            };
            let roles = inputs.roles(path, name);
            assert_eq!((roles.consumer, roles.data_verifier), expected);
        }
    }

    #[test]
    fn domain_roles_require_the_observed_input_and_its_exact_loader() {
        let path = super::super::paths::DOMAIN_PATH;
        for (loaded, pattern, name, expected) in [
            (true, path, DOMAINS_LOADER, true),
            (false, path, DOMAINS_LOADER, false),
            (true, path, "FileMapLoader", false),
            (true, path, "Trureturing.DomainsLoader", false),
            (true, "Meta/*.yaml", DOMAINS_LOADER, false),
        ] {
            let inputs = RegistryInputs {
                domains: loaded,
                ..Default::default()
            };
            let roles = inputs.roles(pattern, name);
            assert_eq!((roles.consumer, roles.data_verifier), (expected, expected));
        }
    }

    #[test]
    fn projection_needs_a_unique_literal_declaration_and_matching_scribe_identity() {
        let declaration = r#"
            pattern = "Generated/FILEMAP.md"
            artifact_id = "A-FILEMAP"
            mode = "100644"
            history_requirement = "not-required"
            kind = "generated"
            admission_plane = "content"
            produced_by = "FileMapEmitter"
            consumed_by = ["reader"]
            verified_by = ["FileMapEmitter"]
            runtime_disposition = "run-local"
        "#;
        let entry = |source: &str| {
            entry::parse(&source.parse().unwrap(), "fixture")
                .ok()
                .unwrap()
        };
        let mut registry = Registry {
            entries: vec![entry(declaration)],
            residence_violations: 0,
            evidence: vec![],
            documents: vec![],
        };
        let mut inventory = vec![GeneratedRow {
            path: FILEMAP_PROJECTION.into(),
            producer: FILEMAP_EMITTER.into(),
            artifact_id: FILEMAP_ARTIFACT.into(),
        }];
        assert!(projection_registered(&registry, &inventory));
        assert!(!projection_registered(&registry, &[]));
        inventory[0].artifact_id = "A-OTHER".into();
        assert!(!projection_registered(&registry, &inventory));
        inventory[0].artifact_id = FILEMAP_ARTIFACT.into();
        inventory[0].producer = "OtherProducer".into();
        assert!(!projection_registered(&registry, &inventory));
        inventory[0].producer = FILEMAP_EMITTER.into();
        registry.entries.push(entry(declaration));
        assert!(!projection_registered(&registry, &inventory));
    }
}
