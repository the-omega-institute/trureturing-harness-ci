use super::{
    HashSet, INVALID, Identities, IndexSet, Result, Snapshot, Value,
    materials::{self, ENGINEERING},
    ordinal, topology,
};
use std::collections::HashMap;

#[derive(serde::Deserialize)]
pub(super) struct Project {
    pub path: String,
    pub assembly: String,
    pub role: String,
    pub references: Vec<String>,
    pub owner: Option<Owner>,
    pub owned_test_assembly: Option<String>,
    test_partition: Option<String>,
}

#[derive(serde::Deserialize)]
pub(super) struct Owner {
    pub path: String,
    pub assembly: String,
}

pub(super) fn read(
    base: &Snapshot,
    current: &Snapshot,
    before: &Identities,
    after: &Identities,
) -> Result<(Vec<Project>, Vec<Project>)> {
    let manifest = materials::engineering_manifest(current)?;
    let registrations = manifest["projects"].as_array().ok_or(INVALID)?;
    let available: HashSet<_> = current
        .files
        .keys()
        .chain(after.keys())
        .map(String::as_str)
        .collect();
    let candidate = bind(registrations.iter(), &available, true)?;
    validate_inputs(&candidate, registrations, &available)?;
    let previous = base
        .files
        .keys()
        .chain(before.keys())
        .map(String::as_str)
        .collect();
    let mut baseline = if base.files.contains_key(ENGINEERING) {
        let rows = materials::base_declarations(base.text(ENGINEERING)?)?;
        bind(rows.iter(), &previous, true)?
    } else {
        // Before the first registration the candidate's historical declarations
        // can identify a project which has since disappeared.
        let historical = manifest["historical_projects"].as_array().ok_or(INVALID)?;
        bind(registrations.iter().chain(historical), &previous, false)?
    };
    let surviving: HashSet<_> = candidate.iter().map(|p| p.path.as_str()).collect();
    baseline.retain(|p| surviving.contains(p.path.as_str()));
    Ok((baseline, candidate))
}

fn bind<'a>(
    declarations: impl Iterator<Item = &'a Value>,
    available: &HashSet<&str>,
    require_all: bool,
) -> Result<Vec<Project>> {
    let mut projects = declarations
        .map(|p| serde_json::from_value::<Project>(p.clone()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>>>()?;
    projects.sort_by(|a, b| ordinal(&a.path, &b.path));
    let registered: HashSet<_> = projects.iter().map(|p| p.path.as_str()).collect();
    let missing = available
        .iter()
        .copied()
        .filter(|p| p.ends_with(".csproj") && !registered.contains(p))
        .min_by(|a, b| ordinal(a, b));
    let absent = projects
        .iter()
        .find(|p| !available.contains(p.path.as_str()));
    match topology::coverage(missing.is_some(), require_all, absent.is_some()) {
        0 => (),
        1 => {
            return Err(format!(
                "unregistered engineering project: {}",
                missing.ok_or(INVALID)?
            ));
        }
        2 => {
            return Err(format!(
                "registered engineering project is absent: {}",
                absent.ok_or(INVALID)?.path
            ));
        }
        _ => return Err(INVALID.into()),
    }
    projects.retain(|p| available.contains(p.path.as_str()));
    let mut partitions = HashSet::new();
    for row in &projects {
        if let Some(partition) = &row.test_partition
            && !partitions.insert(partition)
        {
            return Err("duplicate registered test partition".into());
        }
    }
    Ok(projects)
}

// ProjectInputs performs depth-first traversal in registered reference
// order. Validate the compile inputs in discovery order only afterwards.
fn validate_inputs(projects: &[Project], rows: &[Value], available: &HashSet<&str>) -> Result<()> {
    let by_path: HashMap<_, _> = projects.iter().map(|p| (p.path.as_str(), p)).collect();
    let mut selected = IndexSet::new();
    let mut active = HashSet::new();
    for project in projects {
        let mut stack = vec![(project.path.as_str(), false)];
        while let Some((path, done)) = stack.pop() {
            if done {
                active.remove(path);
                continue;
            }
            let row = by_path.get(path).ok_or_else(|| {
                format!(
                    "unregistered producer project reference: {path} (registration {ENGINEERING})"
                )
            })?;
            if active.contains(path) {
                return Err(format!("cyclic producer project registration: {path}"));
            }
            if selected.insert(path) {
                active.insert(path);
                stack.push((path, true));
                stack.extend(row.references.iter().rev().map(|p| (p.as_str(), false)));
            }
        }
    }
    let mut assemblies = HashSet::new();
    if selected
        .iter()
        .any(|&p| !assemblies.insert(&by_path[p].assembly))
    {
        return Err(format!(
            "conflicting selected producer assembly registration: {ENGINEERING}"
        ));
    }
    let includes: HashMap<_, _> = rows
        .iter()
        .filter_map(|r| Some((r["path"].as_str()?, r["include"].as_array()?)))
        .collect();
    for path in selected {
        for item in *includes.get(path).ok_or(INVALID)? {
            let pattern = item.as_str().ok_or(INVALID)?;
            if !pattern.contains('*') && !available.contains(pattern) {
                return Err(format!(
                    "registered Compile input is absent: {path}: {pattern} (registration {ENGINEERING})"
                ));
            }
        }
    }
    Ok(())
}
