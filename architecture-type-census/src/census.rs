use crate::{BoundFile, Declaration, DeclarationKind, FailureKind, Outcome, Source, policy};
use std::collections::{HashMap, HashSet};

const ALLOWANCE: &str = "spec A17 declares the producer active with an annual review obligation";
const HEADER: &str = "Production types whose non-declaration references all occur under tools/tests/ (allowlisted census entries are retained below):";

#[derive(Debug, PartialEq, Eq)]
pub struct Finding {
    pub qualified_name: String,
    pub type_name: String,
    pub declaration_paths: Vec<String>,
    pub reference_paths: Vec<String>,
    pub allowlist_reason: Option<&'static str>,
}

#[derive(Default)]
struct Candidate<'a> {
    name: &'a str,
    qualified: &'a str,
    runtime: bool,
    declarations: HashSet<&'a str>,
    references: HashSet<&'a str>,
}

fn ordered(paths: HashSet<&str>) -> Vec<String> {
    let mut paths: Vec<_> = paths.into_iter().map(str::to_owned).collect();
    paths.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    paths
}

impl<'a> Candidate<'a> {
    fn add(&mut self, path: &'a str, declaration: &'a Declaration) -> Result<(), String> {
        if !self.declarations.is_empty()
            && (self.qualified != declaration.qualified_name || self.name != declaration.type_name)
        {
            return Err(format!(
                "inconsistent type identity {} in {path}",
                declaration.id
            ));
        }
        self.name = &declaration.type_name;
        self.qualified = &declaration.qualified_name;
        self.declarations.insert(path);
        self.runtime |= declaration
            .main_members
            .iter()
            .any(|(method, name)| policy::runtime(*method, name.as_bytes()));
        Ok(())
    }

    fn finding(self) -> Option<Finding> {
        let tests: Vec<_> = self
            .references
            .iter()
            .map(|p| policy::test_path(p.as_bytes()))
            .collect();
        policy::report(self.runtime, &tests).then(|| Finding {
            qualified_name: self.qualified.to_owned(),
            type_name: self.name.to_owned(),
            declaration_paths: ordered(self.declarations),
            reference_paths: ordered(self.references),
            allowlist_reason: policy::allowed(self.qualified.as_bytes()).then_some(ALLOWANCE),
        })
    }
}

pub(crate) fn inspect(
    sources: &[Source<'_>],
    bound: Vec<BoundFile>,
    unresolved: Option<String>,
) -> Result<(Outcome, Vec<Finding>), String> {
    if sources.len() != bound.len() {
        return Err(format!(
            "expected {} bound sources, received {}",
            sources.len(),
            bound.len()
        ));
    }
    let mut indices = HashMap::new();
    let mut candidates = Vec::new();
    for (source, file) in sources.iter().zip(&bound) {
        if source.path != file.path {
            return Err(format!(
                "expected bound source {}, received {}",
                source.path, file.path
            ));
        }
        // Keep first insertion order for equal display names, including the
        // original base-type traversal before the delegate traversal.
        for delegate in [false, true] {
            for ty in &file.declarations {
                if (ty.kind == DeclarationKind::Delegate) != delegate
                    || !policy::candidate(source.path.as_bytes(), ty.kind)
                {
                    continue;
                }
                let index = *indices.entry(ty.id).or_insert_with(|| {
                    candidates.push(Candidate::default());
                    candidates.len() - 1
                });
                candidates[index].add(source.path, ty)?;
            }
        }
    }
    // References may precede any or all parts of the declaration.
    for file in &bound {
        let mut record = |id: Option<u64>| {
            if let Some(index) = id.and_then(|id| indices.get(&id)) {
                candidates[*index].references.insert(&file.path);
            }
        };
        for name in &file.names {
            record(policy::referenced_type(*name));
        }
        for call in &file.invocations {
            record(policy::extension(
                call.reduced_from_owner,
                call.is_extension_method,
                call.owner,
            ));
            if let Some(outer) = call.extension_outer
                && policy::external(outer, &call.enclosing_types)
            {
                record(Some(outer));
            }
        }
    }
    let mut covered = Vec::with_capacity(indices.len());
    let mut findings = Vec::new();
    for ty in candidates {
        let finding = ty.finding();
        covered.push(
            finding
                .as_ref()
                .is_none_or(|f| f.allowlist_reason.is_some()),
        );
        findings.extend(finding);
    }
    let verdict = policy::decide(indices.len(), &covered, unresolved.is_some());
    findings.sort_by(|a, b| {
        a.qualified_name
            .encode_utf16()
            .cmp(b.qualified_name.encode_utf16())
    });
    let outcome = match verdict {
        policy::Verdict::Pass => {
            // Do not export a provisional list even when the verdict is final.
            if unresolved.is_some() {
                findings.clear();
            }
            Outcome::Passed
        }
        policy::Verdict::Fail => failure(&findings),
        policy::Verdict::Incomplete => {
            return Err(unresolved.unwrap_or_else(|| "incomplete candidate set".to_owned()));
        }
    };
    Ok((outcome, findings))
}

fn format_finding(finding: &Finding) -> String {
    let allowance = finding
        .allowlist_reason
        .map(|s| format!(" [allowlisted: {s}]"))
        .unwrap_or_default();
    let references = if finding.reference_paths.is_empty() {
        "no non-declaration references".to_owned()
    } else {
        finding.reference_paths.join(", ")
    };
    format!(
        "{}{allowance}; declared: {}; referenced: {references}",
        finding.qualified_name,
        finding.declaration_paths.join(", ")
    )
}

fn failure(findings: &[Finding]) -> Outcome {
    let newline = if cfg!(windows) { "\r\n" } else { "\n" };
    let lines = findings
        .iter()
        .map(format_finding)
        .collect::<Vec<_>>()
        .join(newline);
    Outcome::Failed {
        kind: FailureKind::Assertion,
        message: format!("{HEADER}{newline}{lines}"),
    }
}
