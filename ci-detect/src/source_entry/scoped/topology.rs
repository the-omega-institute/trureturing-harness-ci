//! Protected and current engineering registrations feed the existing issued
//! graph. A rejected graph is a check result, not an infrastructure error.
mod registry;
#[cfg(test)]
mod tests;

use super::{
    Inputs, Output, Result,
    git::PIN,
    render,
    snapshot::{Snapshot, fold_path},
    timed,
};
use crate::{
    policy::topology,
    source_entry::{materials, process},
    topology_debt, topology_projects,
};
use indexmap::IndexSet;
use registry::Project;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    path::Path,
};

const BINDING: &str = "Meta/ReportProducers/engineering-project-inventory.json";
const INVALID: &str = "invalid native topology decision";
type Identities = BTreeMap<String, String>;

pub(super) fn check(inputs: &Inputs, managed: &Path) -> std::result::Result<(), Output> {
    let result = timed(
        "test-topology",
        || {
            let configured =
                env::var_os("TRURETURING_ENGINEERING_PROJECT_FILES").is_some_and(|s| !s.is_empty());
            evaluate(inputs, |snapshot, other| {
                released(snapshot, other, configured, |wire| {
                    let selector = managed.with_file_name("trureturing-admission");
                    let reply = process::helper(
                        managed,
                        selector
                            .to_str()
                            .ok_or("invalid admission executable path")?,
                        &["topology-projects"],
                        wire,
                        4 * 1024 * 1024,
                    )?;
                    if reply.code != 0 {
                        return Err(format!(
                            "topology project inventory: {}",
                            String::from_utf8_lossy(&reply.error).trim_end()
                        ));
                    }
                    Ok(reply.data)
                })
            })
        },
        Option::is_some,
    );
    finish(inputs, result)
}

fn finish(inputs: &Inputs, result: Result<Option<String>>) -> std::result::Result<(), Output> {
    let Some(reason) = result.map_err(|e| inputs.failure(e))? else {
        return Ok(());
    };
    let mut stdout = render::json(None, &inputs.observations).map_err(|e| inputs.failure(e))?;
    stdout.extend_from_slice(format!("TEST_PROJECT_TOPOLOGY {reason}\n").as_bytes());
    Err(Output {
        exit: 1,
        stdout,
        stderr: String::new(),
    })
}

fn released(
    snapshot: &Snapshot,
    other: &Snapshot,
    configured: bool,
    select: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
) -> Result<Identities> {
    let binding = snapshot.files.get(BINDING);
    let regular = snapshot.index_mode(BINDING) == Some("100644")
        && binding.is_some_and(|e| e.mode != "120000" && e.body.is_some());
    match topology::inventory(
        configured,
        snapshot.files.contains_key(PIN),
        binding.is_some(),
        regular,
        snapshot.inventory.contains_key(PIN),
    ) {
        0 => return Ok(Identities::new()),
        1 => {
            return Err(format!(
                "invalid tracked engineering project binding: {BINDING}"
            ));
        }
        2 => (),
        _ => return Err(INVALID.into()),
    }
    let observed: IndexSet<_> = snapshot
        .files
        .keys()
        .chain(snapshot.inventory.keys())
        .filter(|p| p.ends_with(".csproj"))
        .map(String::as_str)
        .collect();
    let tracked: IndexSet<_> = other
        .inventory
        .iter()
        .filter(|(p, mode)| mode.is_some() && p.ends_with(".csproj"))
        .map(|(p, _)| p.as_str())
        .collect();
    let wire = serde_json::to_vec(
        &json!({"binding":snapshot.text(BINDING)?,"observed":observed,"other_tracked":tracked}),
    )
    .map_err(|e| e.to_string())?;
    let bytes = select(&wire)?;
    let result = serde_json::from_slice::<Option<Identities>>(&bytes)
        .map_err(|e| e.to_string())?
        .ok_or("missing topology project identities")?;
    if result
        .keys()
        .any(|p| observed.contains(p.as_str()) || tracked.contains(p.as_str()))
    {
        return Err("published project overlaps a tracked topology endpoint".into());
    }
    Ok(result)
}

fn evaluate(
    inputs: &Inputs,
    mut select: impl FnMut(&Snapshot, &Snapshot) -> Result<Identities>,
) -> Result<Option<String>> {
    let current = &inputs.current;
    let base = inputs
        .baseline
        .as_ref()
        .ok_or("missing protected snapshot")?;
    let after = select(current, base)?;
    let before;
    let prior = match &inputs.historical_projects {
        Some(files) => files,
        None => {
            before = select(base, current)?;
            &before
        }
    };
    let (baseline, candidate) = registry::read(base, current, prior, &after)?;
    let mut slots = Slots::default();
    let request = json!({
        "baseline": slots.projects(base, &baseline, prior)?,
        "candidate": slots.projects(current, &candidate, &after)?
    });
    let data = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    let reply = topology_debt::evaluate(&data).map_err(|_| INVALID)?;
    slots.reason(&reply)
}

// StringComparer.Ordinal IDs span both snapshots. Case-insensitive assembly
// identities are separate from the first spelling used in each diagnostic.
#[derive(Default)]
struct Slots {
    values: IndexSet<String>,
    names: IndexSet<String>,
}

impl Slots {
    fn slot(&mut self, value: &str) -> usize {
        self.values.insert_full(value.to_owned()).0
    }
    fn name(&mut self, value: &str) -> [usize; 2] {
        [self.slot(value), self.names.insert_full(fold_path(value)).0]
    }

    fn projects(
        &mut self,
        snapshot: &Snapshot,
        rows: &[Project],
        published: &Identities,
    ) -> Result<Vec<Value>> {
        let mut projects = Vec::new();
        for row in rows {
            let path = &row.path;
            let digest = published.get(path);
            let bytes = snapshot
                .files
                .get(path)
                .and_then(|file| file.body.as_deref());
            // Allocate ordinal slots in the issued reader's exact order.
            let path_slot = self.slot(path);
            let content = match topology::identity(digest.is_some(), bytes.is_some()) {
                1 => self.slot(digest.ok_or(INVALID)?),
                2 => self.slot(&topology_projects::hash(bytes.ok_or(INVALID)?)),
                _ => {
                    return Err(format!(
                        "registered project contents are unavailable: {path}"
                    ));
                }
            };
            let assembly = self.name(&row.assembly);
            let owner = row
                .owner
                .as_ref()
                .map(|p| (self.slot(&p.path), self.name(&p.assembly)));
            let expected = row.owned_test_assembly.as_deref().map(|s| self.name(s));
            let references: Vec<_> = row.references.iter().map(|s| self.slot(s)).collect();
            projects.push(json!({
                "path": path_slot, "content": content, "assembly": assembly, "role": row.role,
                "owner": owner, "expected": expected, "references": references
            }));
        }
        Ok(projects)
    }

    fn reason(&self, reply: &[u8]) -> Result<Option<String>> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Report {
            accepted: bool,
            introduced: Vec<[usize; 3]>,
        }
        let report: Report = serde_json::from_slice(reply).map_err(|e| e.to_string())?;
        if report.accepted {
            return Ok(None);
        }
        if report.introduced.is_empty() {
            return Ok(Some(
                "candidate touches inherited topology debt without strictly reducing it".into(),
            ));
        }
        let kinds = [
            "duplicate-production-identity",
            "missing-owned-project",
            "orphan-owned-project",
            "missing-expected-production-reference",
            "extra-production-reference",
            "owned-test-to-owned-test-reference",
        ];
        let mut rows = Vec::new();
        for [kind, subject, related] in report.introduced {
            rows.push((
                *kinds.get(kind).ok_or(INVALID)?,
                self.values.get_index(subject).ok_or(INVALID)?,
                self.values.get_index(related).ok_or(INVALID)?,
            ));
        }
        rows.sort_by(|a, b| {
            a.0.cmp(b.0)
                .then_with(|| ordinal(a.1, b.1))
                .then_with(|| ordinal(a.2, b.2))
        });
        let details = rows
            .iter()
            .map(|(kind, name, other)| format!("{kind} {name} -> {other}"))
            .collect::<Vec<_>>()
            .join(", ");
        Ok(Some(format!(
            "candidate introduces topology debt: {details}"
        )))
    }
}

fn ordinal(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
