use super::{
    ROOT, Registry, Result,
    entry::{Entry, Kind, Plane},
    facts::{self, FileKind, GeneratedRow, Mode, WorktreeRow},
    lean_report, ordinal,
    scope::Scope,
    source,
};
use crate::policy::{self, Registration};
use std::collections::{HashMap, HashSet};

const RUN_LOCAL_TRACKED: &str = "run-local artifact must be removed from the Git index; the FILEMAP declaration must not be changed to make this finding go away";
const FROZEN_STATE: &str = "Golden/Frozen/state/";
pub(super) const REPORTS: &str = "docs/reports/";
pub(super) const EXPERIMENTAL: &str = "experimental programs, data and reports belong in the separate trureturing-experiments repository; only the reports entrypoint, licenses and notices may remain here";

pub(super) struct Finding {
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

pub(super) fn add(
    findings: &mut Vec<Finding>,
    code: &'static str,
    path: &str,
    message: impl Into<String>,
) {
    findings.push(Finding {
        code,
        path: path.into(),
        message: message.into(),
    });
}

pub(super) fn is_policy_path(path: &str) -> bool {
    path == ROOT || path.strip_prefix("Meta/").is_some_and(source::fragment)
}

pub(super) fn registration(path: &str, count: usize) -> Registration {
    let report = path.strip_prefix(REPORTS);
    let text = report.is_some_and(|relative| relative.ends_with(".txt"));
    let notice = text && {
        let leaf = path.rsplit('/').next().unwrap().to_ascii_uppercase();
        leaf.contains("LICENSE") || leaf.contains("NOTICE")
    };
    policy::filemap_registration(
        path.starts_with("experiments/") || path.starts_with("Evidence/D5/experiments/"),
        report.is_some(),
        report == Some("README.md"),
        report
            .is_some_and(|relative| relative.starts_with("licenses/") && relative.ends_with(".md")),
        text,
        notice,
        count,
    )
}

impl Registry {
    pub fn matches(&self, path: &str) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|entry| entry.matches(path))
            .collect()
    }

    pub(super) fn tracked_judge_program(&self, path: &str, row: Option<&WorktreeRow>) -> bool {
        row.is_some_and(|row| row.kind == FileKind::Regular && row.index_mode == Some(Mode::Plain))
            && self.registered_judge_program(path)
    }

    pub(super) fn registered_judge_program(&self, path: &str) -> bool {
        self.registered_judge_program_pattern(path, path)
    }

    pub(super) fn registered_judge_program_pattern(&self, path: &str, pattern: &str) -> bool {
        matches!(self.matches(path).as_slice(), [entry]
            if entry.pattern() == pattern
                && entry.kind == Kind::Program
                && entry.plane == Plane::Judge
                && entry.row.runtime_disposition == "committed-source"
                && entry.link.is_none())
    }
}

impl Entry {
    pub fn local(&self) -> bool {
        self.row.runtime_disposition == "run-local"
    }

    fn data_keyed(&self) -> bool {
        self.artifact == "none" && self.row.pattern.contains('*')
    }

    pub fn pattern(&self) -> &str {
        &self.row.pattern
    }

    pub fn producer(&self) -> &str {
        &self.row.produced_by
    }

    pub fn verifies(&self, verifier: &str) -> bool {
        self.verifiers.iter().any(|name| name == verifier)
    }
}

pub(super) struct Candidate<'a> {
    pub registry: &'a Registry,
    pub present: Vec<&'a WorktreeRow>,
    scope: &'a Scope,
    by_path: HashMap<&'a str, &'a WorktreeRow>,
    matches: HashMap<&'a str, Vec<&'a Entry>>,
}

impl<'a> Candidate<'a> {
    fn new(registry: &'a Registry, worktree: &'a [WorktreeRow], scope: &'a Scope) -> Self {
        let present: Vec<_> = worktree
            .iter()
            .filter(|row| row.effective_mode.is_some())
            .collect();
        let by_path = present
            .iter()
            .map(|row| (row.path.as_str(), *row))
            .collect();
        let matches = present
            .iter()
            .map(|row| (row.path.as_str(), registry.matches(&row.path)))
            .collect();
        Self {
            registry,
            present,
            scope,
            by_path,
            matches,
        }
    }

    pub(super) fn published_contents(&self, path: &str) -> Option<&[u8]> {
        self.by_path.get(path)?.published_contents.as_deref()
    }

    pub fn matches(&self, path: &str) -> &[&Entry] {
        &self.matches[path]
    }

    fn omega_path_rejected(&self, verified: bool) -> bool {
        let path = super::omega_release::DATA;
        let matches = self.matches.get(path);
        let entry = matches.and_then(|entries| entries.first().copied());
        policy::filemap_omega_path_rejected(
            self.scope.includes(path),
            matches.map(Vec::len),
            entry.map_or("", Entry::pattern),
            entry.is_some_and(|entry| entry.kind == Kind::Data),
            entry.is_some_and(|entry| entry.plane == Plane::Judge),
            verified,
        )
    }

    pub(super) fn registered_judge_data(&self, path: &str) -> Option<&Entry> {
        let row = self.by_path.get(path)?;
        if row.kind != FileKind::Regular
            || !matches!(row.index_mode, Some(Mode::Plain | Mode::Executable))
        {
            return None;
        }
        match self.matches(path) {
            [entry]
                if entry.pattern() == path
                    && entry.kind == Kind::Data
                    && entry.plane == Plane::Judge
                    && !entry.local() =>
            {
                Some(entry)
            }
            _ => None,
        }
    }

    fn declares_verifier(&self, path: &str, verifier: &str) -> bool {
        self.registered_judge_data(path)
            .is_some_and(|entry| entry.verifies(verifier))
    }

    pub(super) fn tracked_judge_program(&self, path: &str) -> bool {
        self.registry
            .tracked_judge_program(path, self.by_path.get(path).copied())
    }

    fn declares_lean_report_verifier(&self) -> bool {
        self.registry.registered_judge_program(lean_report::SOURCE)
            && self
                .registered_judge_data(lean_report::MANIFEST)
                .is_some_and(|entry| {
                    entry.link.is_none()
                        && entry.verifies(lean_report::VERIFIER)
                        && lean_report::verifier_role(true, entry, lean_report::VERIFIER)
                })
    }

    /// Only declarations whose observed files were all read as registry documents.
    fn registry_input_patterns(&self) -> HashSet<&'a str> {
        self.registry
            .entries
            .iter()
            .filter(|entry| {
                if entry.kind != Kind::Data
                    || !(is_policy_path(entry.pattern())
                        || entry.pattern() == "Meta/FILEMAP.*.toml")
                {
                    return false;
                }
                let mut observed = false;
                for row in self
                    .present
                    .iter()
                    .filter(|row| row.path.starts_with("Meta/FILEMAP") && entry.matches(&row.path))
                {
                    if row.kind != FileKind::Regular
                        || self.matches(&row.path).len() != 1
                        || !self.registry.documents.contains(&row.path)
                    {
                        return false;
                    }
                    observed = true;
                }
                observed
            })
            .map(Entry::pattern)
            .collect()
    }

    pub fn selected(&self) -> impl Iterator<Item = &'a WorktreeRow> {
        self.present
            .iter()
            .copied()
            .filter(|row| self.scope.includes(&row.path))
    }

    fn selected_entries(&self) -> impl Iterator<Item = &'a Entry> {
        self.registry.entries.iter().filter(|entry| {
            self.scope
                .paths
                .as_ref()
                .is_none_or(|paths| paths.iter().any(|path| entry.matches(path)))
        })
    }

    fn validate_links(&self) -> Result<()> {
        let links: Vec<_> = self
            .present
            .iter()
            .filter(|row| row.kind == FileKind::Symlink)
            .collect();
        if links.is_empty() {
            return Ok(());
        }
        for path in &self.registry.documents {
            if !self
                .by_path
                .get(path.as_str())
                .is_some_and(|row| row.kind == FileKind::Regular)
            {
                if path == ROOT {
                    return Err(format!(
                        "non-regular repository entry {path}: a plain FILEMAP must be present in the same snapshot"
                    ));
                }
                let error = super::invalid(
                    path,
                    "a plain included FILEMAP must be present in the same snapshot",
                );
                return Err(format!("non-regular repository entry: {error}"));
            }
        }
        super::links::validate(&self.present, &self.by_path, |path| {
            self.registry
                .entries
                .iter()
                .find(|entry| entry.pattern() == path)
                .and_then(|entry| entry.link.as_ref())
        })?;
        Ok(())
    }

    fn coverage(&self, findings: &mut Vec<Finding>) {
        for row in self.selected() {
            let path = row.path.as_str();
            let matches = self.matches(path);
            match registration(path, matches.len()) {
                Registration::External => {
                    add(findings, "FILEMAP-EXPERIMENT-EXTERNAL", path, EXPERIMENTAL)
                }
                Registration::MissingReport => add(
                    findings,
                    "FILEMAP-REPORT-UNREGISTERED",
                    path,
                    "docs/reports files require a matching FILEMAP entry before use",
                ),
                Registration::Missing => add(
                    findings,
                    "FILEMAP-UNCLASSIFIED",
                    path,
                    "tracked repository file matches no FILEMAP pattern",
                ),
                Registration::Unique => {}
                Registration::Ambiguous => add(
                    findings,
                    "FILEMAP-AMBIGUOUS",
                    path,
                    format!(
                        "tracked repository file matches multiple FILEMAP patterns: {}",
                        matches
                            .iter()
                            .map(|entry| entry.pattern())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ),
            }
        }
    }

    fn population(&self, entries: &[&Entry], findings: &mut Vec<Finding>) {
        let reg_configs = ["Reg/lakefile.toml", "Reg/lake-manifest.json"].into_iter().all(|path| {
            self.matches.get(path).is_some_and(|matches| matches!(
                matches.as_slice(), [entry] if entry.kind == Kind::Program && entry.plane == Plane::Judge
            ))
        });
        let populated: HashSet<_> = self
            .matches
            .values()
            .flatten()
            .map(|entry| entry.pattern())
            .collect();
        for entry in entries {
            let pattern = entry.pattern();
            let reg_family = matches!(
                pattern,
                "Reg/D5/**/*.lean" | "Reg/Support/**/*.lean" | "Reg/Catalogs/**/*.lean"
            ) && entry.kind == Kind::Data
                && entry.plane == Plane::Content
                && entry.verifies("lean-build")
                && entry.verifies("lean-inspector")
                && reg_configs;
            if policy::filemap_population(
                entry.local(),
                pattern.starts_with(REPORTS),
                reg_family,
                populated.contains(pattern),
            ) {
                add(
                    findings,
                    "FILEMAP-PATTERN-EMPTY",
                    pattern,
                    "non-run-local FILEMAP pattern matches no tracked repository path",
                );
            }
        }
    }

    fn modes(&self, entries: &[&Entry], findings: &mut Vec<Finding>) {
        for entry in entries {
            if entry.kind != Kind::Generated
                || entry.artifact == "none"
                || entry.row.runtime_disposition != "committed-source"
            {
                continue;
            }
            let actual = self
                .by_path
                .get(entry.pattern())
                .and_then(|row| row.effective_mode)
                .map(Mode::name);
            let declared = entry.mode.as_deref().unwrap();
            if policy::filemap_mode_finding(actual.is_some(), actual == Some(declared)) {
                let reason = match actual {
                    Some(mode) => {
                        format!("declared Git mode {declared} differs from index mode {mode}")
                    }
                    None => "declared committed artifact is absent from the Git index".into(),
                };
                add(findings, "FILEMAP-GENERATED-MODE", entry.pattern(), reason);
            }
        }
    }

    fn directories(&self, findings: &mut Vec<Finding>, release_members: &HashSet<&str>) {
        let mut violations = 0;
        for row in &self.present {
            let path = row.path.as_str();
            let [entry] = self.matches(path) else {
                continue;
            };
            let in_tools = path.starts_with("tools/");
            if in_tools && entry.kind == Kind::Data && entry.residence_violation {
                violations += 1;
            }
            if !self.scope.includes(path) {
                continue;
            }
            if is_policy_path(path) && entry.plane != Plane::Judge {
                add(
                    findings,
                    "FILEMAP-ADMISSION-PLANE-INVALID",
                    path,
                    "FILEMAP policy source must be assigned to the judge admission plane",
                );
            }
            if (path.split('/').any(|part| part == "Generated") && entry.kind != Kind::Generated)
                || ((path.starts_with("Golden/Projection/") || path.starts_with(FROZEN_STATE))
                    && entry.kind != Kind::Data)
            {
                add(
                    findings,
                    "FILEMAP-DIRECTORY-KIND",
                    path,
                    format!("class directory contains {} content", entry.kind.name()),
                );
            }
            let released = match path {
                "tools/ci/ci-units.json" => Some("CiUnitContract"),
                "tools/ci/ci-cache-paths.json" => Some("NativeArchivePaths"),
                "tools/ci/ci-checks.json" => Some("RegisteredCheckMaterials"),
                _ => None,
            }
            .is_some_and(|verifier| {
                entry.pattern() == path
                    && entry.plane == Plane::Judge
                    && entry.verifies(verifier)
                    && release_members.contains(path)
            });
            if policy::filemap_data_residence(
                in_tools,
                path.starts_with("tools/tests/"),
                entry.kind == Kind::Data,
                entry.residence_violation,
                released,
            ) {
                add(
                    findings,
                    "FILEMAP-DATA-RESIDENCE",
                    path,
                    "data must live outside the tools protected program surface",
                );
            }
            if entry.residence_violation && !in_tools {
                add(
                    findings,
                    "FILEMAP-RESIDENCE-MARKER",
                    path,
                    "residence_violation may mark only data in the protected program surface",
                );
            }
        }
        let expected = self.registry.residence_violations;
        if expected != violations {
            add(
                findings,
                "FILEMAP-RESIDENCE-DRIFT",
                ROOT,
                format!("policy freezes {expected} violations but repository has {violations}"),
            );
        }
    }
}

pub(super) fn below(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent)
        .is_some_and(|suffix| suffix.starts_with('/'))
}

fn generated_findings(
    candidate: &Candidate,
    generated: &[GeneratedRow],
    findings: &mut Vec<Finding>,
) {
    let inventory_paths: HashSet<_> = generated.iter().map(|row| row.path.as_str()).collect();
    for artifact in generated {
        let path = &artifact.path;
        if !candidate.scope.includes_generated(path) {
            continue;
        }
        let scratch;
        let matches = if let Some(matches) = candidate.matches.get(path.as_str()) {
            matches
        } else {
            scratch = candidate.registry.matches(path);
            &scratch
        };
        let [entry] = matches.as_slice() else {
            add(
                findings,
                "FILEMAP-GENERATED-JOIN",
                path,
                format!(
                    "canonical producer inventory requires exactly one FILEMAP match, found {}",
                    matches.len()
                ),
            );
            continue;
        };
        let before = findings.len();
        if entry.local() && entry.pattern() != path {
            add(
                findings,
                "FILEMAP-GENERATED-LITERAL",
                path,
                format!(
                    "canonical producer inventory requires a literal FILEMAP pattern, found {}",
                    entry.pattern()
                ),
            );
        }
        if entry.kind != Kind::Generated {
            let kind = entry.kind.name();
            let kind = format!("{}{}", kind[..1].to_ascii_uppercase(), &kind[1..]);
            add(
                findings,
                "FILEMAP-GENERATED-KIND",
                path,
                format!("canonical producer inventory requires generated kind, found {kind}"),
            );
        }
        let observed = candidate.by_path.get(path.as_str());
        let indexed = observed.is_some_and(|row| row.index_mode.is_some());
        if policy::filemap_run_local_tracked(entry.local(), indexed) {
            add(
                findings,
                "FILEMAP-RUN-LOCAL-TRACKED",
                path,
                RUN_LOCAL_TRACKED,
            );
        }
        if entry.local()
            && (entry.artifact == "none"
                || entry.mode.as_deref() != Some("100644")
                || entry.history.as_deref() != Some("not-required"))
        {
            add(
                findings,
                "FILEMAP-GENERATED-RUN-LOCAL",
                path,
                "run-local join requires artifact_id, mode 100644, and history_requirement not-required",
            );
        }
        if entry.artifact != artifact.artifact_id {
            add(
                findings,
                "FILEMAP-GENERATED-ARTIFACT-ID",
                path,
                format!(
                    "FILEMAP artifact_id {} differs from inventory artifact_id {}",
                    entry.artifact, artifact.artifact_id
                ),
            );
        }
        if entry.producer() != artifact.producer {
            add(
                findings,
                "FILEMAP-GENERATED-PRODUCER",
                path,
                format!(
                    "FILEMAP producer {} differs from inventory producer {}",
                    entry.producer(),
                    artifact.producer
                ),
            );
        }
        if policy::filemap_stale_generated(
            observed.is_some(),
            entry.local(),
            findings.len() == before,
        ) {
            add(
                findings,
                "FILEMAP-GENERATED-STALE-INVENTORY",
                path,
                "producer inventory output is absent from tracked repository files",
            );
        }
    }
    for row in &candidate.present {
        let path = row.path.as_str();
        if !candidate.scope.includes_generated(path) {
            continue;
        }
        let [entry] = candidate.matches(path) else {
            continue;
        };
        if entry.kind != Kind::Generated {
            continue;
        }
        if entry.data_keyed() {
            if policy::filemap_run_local_tracked(entry.local(), row.index_mode.is_some()) {
                add(
                    findings,
                    "FILEMAP-RUN-LOCAL-TRACKED",
                    path,
                    RUN_LOCAL_TRACKED,
                );
            }
        } else if !inventory_paths.contains(path) {
            add(
                findings,
                "FILEMAP-GENERATED-INVENTORY",
                path,
                "generated file is absent from the canonical producer inventory",
            );
        }
    }
}

pub(super) fn inspect(
    registry: &Registry,
    worktree: &[WorktreeRow],
    release_members: &HashSet<&str>,
    scoped_lean_source: bool,
    scope: &Scope,
) -> Result<Vec<Finding>> {
    let candidate = Candidate::new(registry, worktree, scope);
    candidate.validate_links()?;
    let lean_report = if candidate.declares_lean_report_verifier() {
        lean_report::observe(
            !release_members.is_empty(),
            candidate.tracked_judge_program(lean_report::WORKSPACE_PROFILE),
            candidate
                .by_path
                .get(lean_report::SOURCE)
                .is_some_and(|row| row.published_contents.is_some()),
        )?
    } else {
        lean_report::Observation::Unselected
    };
    let entries: Vec<_> = candidate.selected_entries().collect();
    let (dependencies, engineering) = super::dependencies::inspect(&candidate)?;
    let scribe_bindings = facts::selected_scribe_bindings()?;
    let report_binding = facts::selected_scribe_report_binding()?;
    let scribe = super::actors::ScribeRoles {
        emitter_and_compiler: scribe_bindings,
        release: facts::selected_scribe_release_binding()?,
        fetch: facts::selected_scribe_fetch_binding()?,
        sdk: facts::selected_scribe_sdk_binding()?,
        report: report_binding,
    };
    let mut available = super::actors::available_verifiers(&candidate)?;
    if release_members.is_empty()
        && !available.contains(super::snapshot_decoder::VERIFIER)
        && candidate.tracked_judge_program(super::snapshot_decoder::PROFILE)
        && matches!(registry.matches(super::snapshot_decoder::SOURCE).as_slice(), [entry] if entry.kind == Kind::Program)
        && super::snapshot_decoder::selected(worktree)?
    {
        available.insert(super::snapshot_decoder::VERIFIER);
    }
    if scribe_bindings {
        available.extend(["ScribeEmitter", "ScribeCompiler"]);
    }
    let domains = super::paths::read_domains()?;
    use super::admission;
    let admission_selected = candidate
        .registered_judge_data(admission::BINDING)
        .is_some_and(|entry| {
            entry.row.runtime_disposition == "committed-source"
                && entry.link.is_none()
                && (entry.verifies(admission::VERIFIER)
                    || entry
                        .consumers
                        .iter()
                        .any(|name| name == admission::CONSUMER))
        })
        && candidate.tracked_judge_program(admission::PROFILE)
        && candidate
            .registered_judge_data(super::dependencies::ENGINEERING)
            .is_some();
    let admission = if admission_selected {
        admission::observe()?
    } else {
        admission::Observation::Absent
    };
    use super::gate_authority;
    let gate_authority = if candidate
        .registered_judge_data(gate_authority::CATALOG)
        .is_some_and(|entry| {
            entry.row.runtime_disposition == "committed-source"
                && entry.link.is_none()
                && entry.verifies(admission::VERIFIER)
                && entry
                    .consumers
                    .iter()
                    .any(|name| name == gate_authority::LOADER)
        })
        && candidate.tracked_judge_program(admission::PROFILE)
    {
        gate_authority::observe()?
    } else {
        admission::Observation::Absent
    };
    let reg_inspector = registry.entries.iter().any(|entry| {
        crate::policy::filemap_scoped_lean_verifier(
            false,
            true,
            entry.kind == Kind::Data && entry.plane == Plane::Content,
            entry.row.runtime_disposition == "committed-source",
            entry.consumers.iter().any(|name| name == "Lean"),
            entry.pattern(),
            "lean-inspector",
        ) && entry.verifies("lean-inspector")
    }) && lean_report::reg_inspector_selected(candidate.registry, worktree)?;
    let (counts, headroom) = super::headroom::observe(&candidate)?;
    let omega_release = super::omega_release::selected(&candidate)?;
    let registry_inputs = super::actors::RegistryInputs {
        omega_release,
        omega_path_rejected: candidate.omega_path_rejected(omega_release),
        headroom: policy::filemap_verified_headroom(
            counts,
            matches!(headroom, admission::Observation::Verified),
        ),
        reg_inspector,
        readers: super::admission_readers::selected(&candidate, worktree)?,
        gate_authority: matches!(gate_authority, admission::Observation::Verified),
        admission: matches!(admission, admission::Observation::Verified),
        filemap: candidate.registry_input_patterns(),
        engineering,
        domains: domains.is_ok()
            && candidate
                .registered_judge_data(super::paths::DOMAIN_PATH)
                .is_some(),
        lean_report: !matches!(lean_report, lean_report::Observation::Unselected),
    };

    let mut findings = Vec::new();
    if let admission::Observation::Rejected(reason) = headroom {
        for path in std::iter::once(super::headroom::DECLARATION).chain(counts) {
            if scope.includes(path) {
                add(
                    &mut findings,
                    "FILEMAP-HEADROOM-INPUT",
                    path,
                    reason.clone(),
                );
            }
        }
    }
    if let admission::Observation::Rejected(reason) = gate_authority
        && scope.includes(gate_authority::CATALOG)
    {
        add(
            &mut findings,
            "FILEMAP-GATE-AUTHORITY",
            gate_authority::CATALOG,
            reason,
        );
    }
    if let admission::Observation::Rejected(reason) = admission
        && scope.includes(admission::BINDING)
    {
        add(
            &mut findings,
            "FILEMAP-SOURCE-RULE-BUILD-INPUTS",
            admission::BINDING,
            reason,
        );
    }
    if let lean_report::Observation::Rejected(reason) = lean_report
        && scope.includes(lean_report::MANIFEST)
    {
        add(
            &mut findings,
            "FILEMAP-LEAN-REPORT-INPUTS",
            lean_report::MANIFEST,
            reason,
        );
    }
    candidate.coverage(&mut findings);
    candidate.population(&entries, &mut findings);
    super::paths::inspect(&candidate, domains, &mut findings);
    let generated = facts::read_generated()?;
    if scope.actors {
        super::actors::inspect(
            &candidate,
            scribe,
            super::deposit::selected(
                &std::env::current_dir().map_err(|error| error.to_string())?,
                registry,
                worktree,
            )?,
            &generated,
            &registry_inputs,
            &mut findings,
        )?;
    }
    // The native checker reads this exact file. A rejected contract supplies no verifier evidence.
    let native_unit_registry = !available.contains(super::actors::CI_UNIT_CONTRACT)
        && candidate.declares_verifier(crate::CI_UNIT_REGISTRY, super::actors::CI_UNIT_CONTRACT)
        && crate::read_registry(None).is_ok();
    use super::archive_paths::{self, Observation};
    let archive = if candidate.declares_verifier(archive_paths::MANIFEST, archive_paths::VERIFIER) {
        archive_paths::observe()?
    } else {
        Observation::Unselected
    };
    let native_archive = matches!(archive, Observation::Verified);
    if let Observation::Rejected(reason) = archive {
        add(
            &mut findings,
            "FILEMAP-CACHE-PATHS",
            archive_paths::MANIFEST,
            reason,
        );
    }
    super::actors::inspect_verifiers(
        registry,
        &available,
        &registry_inputs,
        native_unit_registry,
        native_archive,
        report_binding,
        scoped_lean_source,
        &mut findings,
    );
    generated_findings(&candidate, &generated, &mut findings);
    candidate.modes(&entries, &mut findings);
    candidate.directories(&mut findings, release_members);
    findings.extend(dependencies);

    let gitignore = facts::read_text(".gitignore")?;
    let lines: HashSet<_> = gitignore.split(['\r', '\n']).collect();
    for required in [".caller-review-prompt.md", ".echo-review.md", ".sshx-*"] {
        if !lines.contains(required) {
            add(
                &mut findings,
                "FILEMAP-GITIGNORE",
                ".gitignore",
                format!("required run-local scaffold ignore is absent: {required}"),
            );
        }
    }

    findings.sort_by(|a, b| ordinal(&a.path, &b.path).then_with(|| ordinal(a.code, b.code)));
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scribe_fetch_evidence_resolves_only_the_resource_rule_roles() {
        let resource = "Generated/scribe-resources/**";
        let fetch = "trureturing-scribe-fetch";
        let handler = "ScribeResourceCommands";
        for (binding, producer, consumer, verifiers, expected) in [
            (true, fetch, handler, &[handler, fetch][..], &[][..]),
            (
                false,
                fetch,
                handler,
                &[handler, fetch][..],
                &["produced_by", "consumed_by", "verified_by", "verified_by"][..],
            ),
            (true, handler, handler, &[handler][..], &["produced_by"][..]),
            (true, fetch, fetch, &[fetch][..], &["consumed_by"][..]),
        ] {
            let mut consumers = [consumer, "reader"];
            consumers.sort();
            let source = format!(
                r#"
                pattern = "{resource}"
                kind = "generated"
                admission_plane = "content"
                produced_by = "{producer}"
                consumed_by = {consumers:?}
                verified_by = {verifiers:?}
                artifact_id = "none"
                runtime_disposition = "run-local"
                "#
            );
            let registry = Registry {
                entries: vec![
                    super::super::entry::parse(&source.parse().unwrap(), "fixture").unwrap_or_else(
                        |error| {
                            use super::super::RegistryError;
                            let message = match error {
                                RegistryError::Finding { message, .. }
                                | RegistryError::Infrastructure(message) => message,
                            };
                            panic!("{source}: {message}")
                        },
                    ),
                ],
                residence_violations: 0,
                evidence: Vec::new(),
                documents: Vec::new(),
            };
            let scope = Scope::WHOLE_TREE;
            let candidate = Candidate::new(&registry, &[], &scope);
            let mut findings = Vec::new();
            super::super::actors::inspect(
                &candidate,
                super::super::actors::ScribeRoles {
                    emitter_and_compiler: false,
                    release: false,
                    fetch: binding,
                    sdk: false,
                    report: false,
                },
                false,
                &[],
                &super::super::actors::RegistryInputs::default(),
                &mut findings,
            )
            .unwrap();
            let observed: Vec<_> = findings
                .iter()
                .map(|finding| {
                    assert_eq!(finding.code, "FILEMAP-ACTOR-DANGLING");
                    assert_eq!(finding.path, resource);
                    finding.message.split_once(' ').unwrap().0
                })
                .collect();
            assert_eq!(observed, expected, "{source}");
        }
    }

    #[test]
    fn report_roles_resolve_only_their_authored_fields_and_declarations() {
        for path in [
            "Meta/ReportProducers/scribe-content.json",
            "Meta/ReportProducers/scribe-published-inputs.json",
        ] {
            let resolves = |seen, judge_data, committed, actor, field| {
                crate::policy::filemap_scribe_report_role(
                    seen, judge_data, committed, path, actor, field,
                )
            };
            assert!(resolves(
                true,
                true,
                true,
                "StatementProjectionReconciliation",
                "consumed_by"
            ));
            assert!(resolves(
                true,
                true,
                true,
                "ReportProducerScope",
                "verified_by"
            ));
            assert!(!resolves(
                true,
                true,
                true,
                "ReportProducerScope",
                "produced_by"
            ));
            assert!(!resolves(
                true,
                true,
                true,
                "StatementProjectionReconciliation",
                "verified_by"
            ));
            assert!(!resolves(
                false,
                true,
                true,
                "ReportProducerScope",
                "verified_by"
            ));
            assert!(!resolves(
                true,
                false,
                true,
                "ReportProducerScope",
                "verified_by"
            ));
            assert!(!resolves(
                true,
                true,
                false,
                "ReportProducerScope",
                "verified_by"
            ));
        }
        assert!(!crate::policy::filemap_scribe_report_role(
            true,
            true,
            true,
            "Meta/ReportProducers/*.json",
            "ReportProducerScope",
            "verified_by"
        ));
    }

    #[test]
    fn scribe_fetch_roles_require_exact_authored_names_and_scope() {
        let resource = "Generated/scribe-resources/**";
        let fetch = "trureturing-scribe-fetch";
        let handler = "ScribeResourceCommands";
        for (actor, field, expected) in [
            (handler, "produced_by", false),
            (fetch, "consumed_by", false),
            (handler, "consumed_by", true),
            (fetch, "verified_by", true),
            ("reader", "consumed_by", true),
        ] {
            assert_eq!(
                policy::filemap_scribe_fetch_role(
                    true,
                    resource,
                    true,
                    "run-local",
                    actor,
                    field,
                    true
                ),
                expected
            );
        }
        for (pattern, generated, disposition, actor, field) in [
            (
                "Generated/scribe-resources/*",
                true,
                "run-local",
                fetch,
                "produced_by",
            ),
            (
                "Generated/scribe-release/**",
                true,
                "run-local",
                handler,
                "verified_by",
            ),
            (resource, false, "run-local", fetch, "produced_by"),
            (resource, true, "committed-source", handler, "consumed_by"),
            (
                resource,
                true,
                "run-local",
                "Trureturing-scribe-fetch",
                "produced_by",
            ),
            (
                resource,
                true,
                "run-local",
                "StrataLint.Scribe.ScribeResourceCommands",
                "verified_by",
            ),
            (
                resource,
                true,
                "run-local",
                "scribeResourceCommands",
                "consumed_by",
            ),
            (resource, true, "run-local", handler, "Verified_by"),
        ] {
            assert!(!policy::filemap_scribe_fetch_role(
                true,
                pattern,
                generated,
                disposition,
                actor,
                field,
                false,
            ));
        }
    }

    fn data(pattern: &str) -> Entry {
        let text = format!(
            r#"
            pattern = "{pattern}"
            kind = "data"
            admission_plane = "judge"
            produced_by = "none"
            consumed_by = ["FileMapPolicy"]
            verified_by = ["FileMapLoader"]
            artifact_id = "none"
            runtime_disposition = "committed-source"
        "#
        );
        super::super::entry::parse(&text.parse().unwrap(), "fixture")
            .ok()
            .unwrap()
    }

    fn row(path: &str) -> WorktreeRow {
        WorktreeRow {
            path: path.into(),
            index_mode: Some(Mode::Plain),
            kind: FileKind::Regular,
            effective_mode: Some(Mode::Plain),
            link_target: None,
            published_contents: None,
        }
    }

    #[test]
    fn omega_release_requires_a_unique_tracked_pair_and_resolves_only_its_own_data() {
        use super::super::{actors, omega_release};
        const DATA: &str = "Meta/omegamath-release.json";
        const PROFILE: &str = "Meta/omegamath-verifier/mise.toml";
        let release = |path| {
            let mut entry = data(path);
            entry.verifiers = vec!["OmegaMathRelease".into()];
            entry
        };
        let program = |path| {
            let mut entry = data(path);
            entry.kind = Kind::Program;
            entry
        };
        let mut registry = Registry {
            entries: vec![release(DATA), release("Meta/other.json"), program(PROFILE)],
            residence_violations: 0,
            evidence: vec![],
            documents: vec![],
        };
        let mut rows = [row(DATA), row(PROFILE)];
        let registered = |registry: &Registry, rows: &[WorktreeRow]| {
            omega_release::registered(&Candidate::new(registry, rows, &Scope::WHOLE_TREE))
        };
        let findings = |registry: &Registry, selected, path: &str| {
            let mut findings = Vec::new();
            let inventory = [row(DATA), row(PROFILE)];
            let scope = Scope::WHOLE_TREE;
            let candidate = Candidate::new(registry, &inventory, &scope);
            actors::inspect_verifiers(
                registry,
                &HashSet::from(["ScribeCompiler", "ScribeEmitter"]),
                &actors::RegistryInputs {
                    omega_release: selected,
                    omega_path_rejected: candidate.omega_path_rejected(selected),
                    ..Default::default()
                },
                false,
                false,
                false,
                false,
                &mut findings,
            );
            findings
                .into_iter()
                .filter(|f| f.path == path)
                .map(|f| f.code)
                .collect::<Vec<_>>()
        };
        let rejected = ["FILEMAP-DATA-VERIFIER", "FILEMAP-DATA-VERIFIER-DANGLING"];
        assert!(registered(&registry, &rows));
        assert_eq!(findings(&registry, false, DATA), rejected);
        assert!(findings(&registry, true, DATA).is_empty());
        assert_eq!(findings(&registry, true, "Meta/other.json"), rejected);
        for i in 0..2 {
            rows[i].index_mode = None;
            assert!(!registered(&registry, &rows));
            rows[i].index_mode = Some(Mode::Plain);
        }
        for overlap in [release("Meta/*.json"), program("Meta/*/mise.toml")] {
            registry.entries.push(overlap);
            assert!(!registered(&registry, &rows));
            registry.entries.pop();
        }
        let profile = registry.entries.pop().unwrap();
        assert!(!registered(&registry, &rows));
        registry.entries.push(profile);
        registry.entries[2].plane = Plane::Content;
        assert!(!registered(&registry, &rows));
        registry.entries[2].plane = Plane::Judge;
        registry.entries[0].row.runtime_disposition = "run-local".into();
        assert!(!registered(&registry, &rows));
        registry.entries[0] = release(DATA);
        registry.entries[0].verifiers = vec!["OtherVerifier".into()];
        assert!(!registered(&registry, &rows));
        assert_eq!(findings(&registry, true, DATA), rejected);
        for other in ["ScribeCompiler", "ScribeEmitter", "SL-002"] {
            registry.entries[0].verifiers = vec![other.into()];
            assert!(!registered(&registry, &rows));
            for selected in [false, true] {
                assert_eq!(findings(&registry, selected, DATA), rejected);
            }
            registry.entries[0]
                .verifiers
                .insert(0, "OmegaMathRelease".into());
            assert!(!registered(&registry, &rows));
            assert_eq!(
                findings(&registry, true, DATA),
                ["FILEMAP-DATA-VERIFIER-DANGLING"]
            );
        }
        registry.entries[1].verifiers = vec![
            "SL-002".into(),
            "ScribeCompiler".into(),
            "ScribeEmitter".into(),
        ];
        assert!(findings(&registry, false, "Meta/other.json").is_empty());
        registry.entries[0] = program(DATA);
        for verifier in ["repository-policy", "ScribeEmitter", "OmegaMathRelease"] {
            registry.entries[0].verifiers = vec![verifier.into()];
            assert!(!registered(&registry, &rows));
            assert_eq!(findings(&registry, false, DATA), ["FILEMAP-DATA-VERIFIER"]);
        }
        registry.entries[0] = release(DATA);
        assert!(registered(&registry, &rows));
        assert!(findings(&registry, true, DATA).is_empty());
    }

    #[test]
    fn omega_release_path_requires_one_literal_judge_data_match_in_scope() {
        use super::super::omega_release::DATA;
        let mut scope = Scope::WHOLE_TREE;
        scope.actors = false;
        scope.paths = Some(HashSet::from([DATA.to_owned()]));
        let mut registry = Registry {
            entries: vec![],
            residence_violations: 0,
            evidence: vec![],
            documents: vec![],
        };
        let mut rows = [row(DATA)];
        let rejected = |registry: &Registry, rows: &[WorktreeRow], scope: &Scope, verified| {
            Candidate::new(registry, rows, scope).omega_path_rejected(verified)
        };
        assert!(!rejected(&registry, &[], &scope, false));
        assert!(rejected(&registry, &rows, &scope, true));
        registry.entries.push(data("Meta/*.json"));
        assert!(rejected(&registry, &rows, &scope, true));
        registry.entries.insert(0, data(DATA));
        assert!(rejected(&registry, &rows, &scope, true));
        registry.entries.pop();
        registry.entries[0].plane = Plane::Content;
        assert!(rejected(&registry, &rows, &scope, true));
        registry.entries[0].plane = Plane::Judge;
        assert!(!rejected(&registry, &rows, &scope, true));
        assert!(rejected(&registry, &rows, &scope, false));
        registry.entries[0].kind = Kind::Program;
        assert!(rejected(&registry, &rows, &scope, true));
        rows[0].effective_mode = None;
        rows[0].kind = FileKind::Absent;
        assert!(!rejected(&registry, &rows, &scope, false));
        scope.paths = Some(HashSet::from(["Meta/other.json".to_owned()]));
        assert!(!rejected(&registry, &[row(DATA)], &scope, false));
    }

    #[test]
    fn published_csharp_supplies_the_actual_frozen_actors_and_verifier() {
        let name = "FrozenStateRecordLoader";
        let path = "tools/StrataLint.Engine/FrozenState/FrozenStateRecord.cs";
        let mut program = data(path);
        program.kind = Kind::Program;
        program.consumers = vec!["FrozenStateCatalog".into()];
        let registry = Registry {
            entries: vec![program],
            residence_violations: 0,
            evidence: vec![],
            documents: vec![],
        };
        for (text, expected) in [
            (
                "class FrozenStateCatalog {} class FrozenStateRecordLoader {}",
                true,
            ),
            ("class DifferentType {}", false),
        ] {
            let mut source = row(path);
            source.index_mode = None;
            source.published_contents = Some(text.as_bytes().to_vec());
            let rows = [source];
            let scope = Scope::WHOLE_TREE;
            let candidate = Candidate::new(&registry, &rows, &scope);
            let verifiers = super::super::actors::available_verifiers(&candidate).unwrap();
            assert_eq!(verifiers.contains(name), expected);
            let mut findings = Vec::new();
            super::super::actors::inspect(
                &candidate,
                super::super::actors::ScribeRoles {
                    emitter_and_compiler: false,
                    release: false,
                    fetch: false,
                    sdk: false,
                    report: false,
                },
                false,
                &[],
                &super::super::actors::RegistryInputs::default(),
                &mut findings,
            )
            .unwrap();
            assert_eq!(
                findings.iter().any(|f| f.code == "FILEMAP-ACTOR-DANGLING"
                    && f.message.contains("FrozenStateCatalog")),
                !expected
            );
        }
    }

    #[test]
    fn deposit_writer_resolves_only_the_frozen_consumer_and_preserves_empty_patterns() {
        let name = "DagLedgerAlignWriter";
        let mut entries: Vec<_> = [
            "Golden/Frozen/state/**/*.json",
            "Golden/Frozen/state/Example.lean.json",
            "Golden/Other.json",
        ]
        .into_iter()
        .map(|path| {
            let mut entry = data(path);
            entry.plane = Plane::Content;
            entry.consumers = vec![name.to_owned()];
            entry.row.produced_by = name.to_owned();
            entry
        })
        .collect();
        let mut source = data("tools/StrataLint.Cli/Commands/Ledger/DagLedgerAlignWriter.cs");
        source.kind = Kind::Program;
        entries.push(source);
        let registry = Registry {
            entries,
            residence_violations: 0,
            evidence: vec![],
            documents: vec![],
        };
        let scope = Scope::WHOLE_TREE;
        let candidate = Candidate::new(&registry, &[], &scope);
        for selected in [false, true] {
            let mut findings = vec![];
            super::super::actors::inspect(
                &candidate,
                super::super::actors::ScribeRoles {
                    emitter_and_compiler: false,
                    release: false,
                    fetch: false,
                    sdk: false,
                    report: false,
                },
                selected,
                &[],
                &super::super::actors::RegistryInputs::default(),
                &mut findings,
            )
            .unwrap();
            candidate.population(&registry.entries.iter().collect::<Vec<_>>(), &mut findings);
            assert_eq!(
                findings
                    .iter()
                    .filter(|f| f
                        .message
                        .starts_with("consumed_by names DagLedgerAlignWriter"))
                    .count(),
                if selected { 1 } else { 3 }
            );
            assert_eq!(
                findings
                    .iter()
                    .filter(|f| f
                        .message
                        .starts_with("produced_by names DagLedgerAlignWriter"))
                    .count(),
                3
            );
            assert!(findings.iter().any(|f| f.code == "FILEMAP-PATTERN-EMPTY"
                && f.path.ends_with("DagLedgerAlignWriter.cs")));
        }
    }

    #[test]
    fn published_lean_contents_are_checked_for_generated_imports() {
        let path = "tools/lean-inspector-interface/Contract.lean";
        let mut generated = data("Generated/Source.lean");
        generated.kind = Kind::Generated;
        let registry = Registry {
            entries: vec![data(path), generated],
            residence_violations: 0,
            evidence: Vec::new(),
            documents: Vec::new(),
        };
        let mut source = row(path);
        source.index_mode = None;
        source.published_contents = Some(b"import Generated.Source\n".to_vec());
        let rows = [source];
        let scope = Scope::WHOLE_TREE;
        let candidate = Candidate::new(&registry, &rows, &scope);
        let (findings, _) = super::super::dependencies::inspect(&candidate).unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].code, "FILEMAP-LEAN-GENERATED-IMPORT");
        assert_eq!(findings[0].path, path);
    }

    #[test]
    fn headroom_uses_only_the_declared_registered_census_and_a_tracked_profile() {
        use super::super::{admission::Observation, headroom};
        use std::{
            os::unix::process::ExitStatusExt,
            process::{ExitStatus, Output},
        };

        const DECL: &str = headroom::DECLARATION;
        const PROFILE: &str = "Meta/tool-source-headroom/mise.toml";
        const ROWS: &str = "Meta/headroom-input.rows.json";
        const GZIP: &str = "Meta/headroom-input.json.gz";
        const PIN: &str = r#"tools."http:trureturing-tool-headroom".version = "1""#;
        let census = |path| {
            let mut entry = data(path);
            entry.verifiers = vec![headroom::READER.into()];
            entry
        };
        let mut program = data(PROFILE);
        program.kind = Kind::Program;
        let mut registry = Registry {
            entries: vec![program, census(DECL), census(ROWS), census(GZIP)],
            residence_violations: 0,
            evidence: Vec::new(),
            documents: vec![],
        };
        let rows = [row(DECL), row(PROFILE), row(ROWS), row(GZIP)];
        let observe =
            |registry: &Registry, rows: &[WorktreeRow], inputs: &[&str], expected: Option<&str>| {
                let mut reads = [DECL, PROFILE].into_iter().zip(inputs);
                let result = headroom::observe_with(
                    &Candidate::new(registry, rows, &Scope::WHOLE_TREE),
                    |path| {
                        let (next, text) = reads.next().expect("unexpected FILEMAP read");
                        assert_eq!(path, next);
                        Ok((*text).to_owned())
                    },
                    |cmd| {
                        let path = expected.expect("unexpected Git call");
                        assert_eq!(cmd.get_args().nth(6).unwrap(), path);
                        Ok(ExitStatus::from_raw(0))
                    },
                    |_| {
                        assert!(expected.is_some());
                        Ok(Output {
                            status: ExitStatus::from_raw(0),
                            stdout: "rev=HEAD  行数硬线=1000\n--- 目录(按余量升序) ---\n"
                                .as_bytes()
                                .to_vec(),
                            stderr: Vec::new(),
                        })
                    },
                );
                assert!(reads.next().is_none());
                result
            };
        let absent = |registry: &Registry, rows: &[WorktreeRow], inputs: &[&str]| {
            assert!(matches!(
                observe(registry, rows, inputs, None),
                Ok((None, Observation::Absent))
            ));
        };
        absent(&registry, &rows[1..], &[]);
        absent(&registry, &rows[..1], &[]);
        let mut untracked = row(PROFILE);
        untracked.index_mode = None;
        absent(&registry, &[row(DECL), untracked], &[]);

        assert!(matches!(observe(&registry, &rows, &["{"], None),
            Ok((None, Observation::Rejected(reason))) if reason.starts_with(DECL)));
        for invalid in ["{}", r#"{"path":1}"#, r#"{"path":"Meta/unrelated.json"}"#] {
            assert!(matches!(observe(&registry, &rows, &[invalid], None),
                Ok((None, Observation::Rejected(reason))) if reason == "capacity declaration must select a registered census"));
        }
        let gzip = format!(r#"{{"path":"{GZIP}"}}"#);
        absent(&registry, &rows[..3], &[&gzip]);
        assert!(
            matches!(observe(&registry, &rows, &[&gzip, "["], None), Err(e) if e.starts_with(PROFILE))
        );
        for unpinned in [
            "",
            r#"tools."http:trureturing-tool-headroom".version = """#,
            r#"tools."http:trureturing-tool-headroom".version = 1"#,
        ] {
            absent(&registry, &rows, &[&gzip, unpinned]);
        }
        for path in [GZIP, ROWS, GZIP] {
            let declaration = format!(r#"{{"path":"{path}"}}"#);
            assert!(
                matches!(observe(&registry, &rows, &[&declaration, PIN], Some(path)),
                Ok((Some(selected), Observation::Verified)) if selected == path)
            );
        }
        registry.entries[3].verifiers.clear();
        absent(&registry, &rows, &[&gzip]);
        registry.entries[1].row.runtime_disposition = "committed-ledger".into();
        absent(&registry, &rows, &[]);
    }

    #[test]
    fn unit_contract_requires_the_registered_regular_judge_input() {
        let path = crate::CI_UNIT_REGISTRY;
        let mut registry = Registry {
            entries: vec![data(path)],
            residence_violations: 0,
            evidence: Vec::new(),
            documents: vec![ROOT.into()],
        };
        let declares = |registry: &Registry, rows: &[WorktreeRow]| {
            Candidate::new(registry, rows, &Scope::WHOLE_TREE)
                .declares_verifier(path, super::super::actors::CI_UNIT_CONTRACT)
        };
        assert!(!declares(&registry, &[row(path)]));
        registry.entries[0].verifiers = vec![super::super::actors::CI_UNIT_CONTRACT.into()];
        assert!(declares(&registry, &[row(path)]));
        assert!(!declares(&registry, &[]));
        let mut untracked = row(path);
        untracked.index_mode = None;
        assert!(!declares(&registry, &[untracked]));
        let mut indexed_link = row(path);
        indexed_link.index_mode = Some(Mode::Symlink);
        assert!(!declares(&registry, &[indexed_link]));
        let mut symlink = row(path);
        symlink.kind = FileKind::Symlink;
        assert!(!declares(&registry, &[symlink]));
        registry.entries.push(data("Meta/*.json"));
        assert!(!declares(&registry, &[row(path)]));
    }

    #[test]
    fn lean_report_binding_requires_both_exact_registrations_and_a_tracked_manifest() {
        let path = lean_report::MANIFEST;
        let source = lean_report::SOURCE;
        let verifier = lean_report::VERIFIER;
        let mut manifest = data(path);
        manifest.verifiers = vec![verifier.into()];
        manifest.consumers = vec!["lean-inspector".into()];
        let mut program = data(source);
        program.kind = Kind::Program;
        let mut registry = Registry {
            entries: vec![manifest, program],
            residence_violations: 0,
            evidence: Vec::new(),
            documents: vec![],
        };
        let declares = |registry: &Registry, rows: &[WorktreeRow]| {
            Candidate::new(registry, rows, &Scope::WHOLE_TREE).declares_lean_report_verifier()
        };
        let tracked = [row(path)];
        assert!(declares(&registry, &tracked));
        assert!(!declares(&registry, &[]));
        let mut untracked = row(path);
        untracked.index_mode = None;
        assert!(!declares(&registry, &[untracked]));
        let mut indexed_link = row(path);
        indexed_link.index_mode = Some(Mode::Symlink);
        assert!(!declares(&registry, &[indexed_link]));

        registry.entries[0].row.runtime_disposition = "committed-ledger".into();
        assert!(!declares(&registry, &tracked));
        registry.entries[0].row.runtime_disposition = "committed-source".into();
        registry.entries[0].plane = Plane::Content;
        assert!(!declares(&registry, &tracked));
        registry.entries[0].plane = Plane::Judge;
        registry.entries[0].consumers = vec!["reader".into(), verifier.into()];
        assert!(!declares(&registry, &tracked));
        registry.entries[0].consumers = vec!["lean-inspector".into()];
        registry.entries[0].verifiers.clear();
        assert!(!declares(&registry, &tracked));
        registry.entries[0].verifiers = vec![verifier.into()];
        registry.entries[1].kind = Kind::Data;
        assert!(!declares(&registry, &tracked));
        registry.entries[1].kind = Kind::Program;
        registry.entries[1].plane = Plane::Content;
        assert!(!declares(&registry, &tracked));
        registry.entries[1].plane = Plane::Judge;
        registry.entries.push(data("tools/scripts/report/*.py"));
        assert!(!declares(&registry, &tracked));
        registry.entries.pop();
        registry.entries.push(data("*.json"));
        assert!(!declares(&registry, &tracked));
    }

    #[test]
    fn native_reader_requires_loaded_and_uniquely_observed_documents() {
        let fragment = "Meta/FILEMAP.docs.toml";
        let pattern = "Meta/FILEMAP.*.toml";
        let mut registry = Registry {
            entries: vec![data(ROOT), data(pattern), data("Meta/other.toml")],
            residence_violations: 0,
            evidence: Vec::new(),
            documents: vec![ROOT.into(), fragment.into()],
        };
        let mut rows = vec![row(ROOT), row("Meta/other.toml")];
        let observed = |registry: &Registry, rows: &[WorktreeRow]| {
            Candidate::new(registry, rows, &Scope::WHOLE_TREE)
                .registry_input_patterns()
                .into_iter()
                .map(str::to_owned)
                .collect::<HashSet<_>>()
        };
        assert_eq!(observed(&registry, &rows), HashSet::from([ROOT.into()]));
        rows.push(row(fragment));
        assert_eq!(
            observed(&registry, &rows),
            HashSet::from([ROOT.into(), pattern.into()])
        );
        rows.push(row("Meta/FILEMAP.unused.toml"));
        assert_eq!(observed(&registry, &rows), HashSet::from([ROOT.into()]));
        rows.pop();
        registry.entries.push(data(fragment));
        assert_eq!(observed(&registry, &rows), HashSet::from([ROOT.into()]));
    }
}
