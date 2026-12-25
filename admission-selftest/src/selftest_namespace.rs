// SPDX-License-Identifier: Apache-2.0

mod glob;
mod policy;
mod schema;

pub use glob::FileMapGlob;

use policy::{
    CompileMembership, NamespaceCheck, compile_membership, namespace_check, namespace_conflict,
};
use regex::Regex;
use schema::{MANIFEST_PATH, Manifest, Project};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

static NAMESPACE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*namespace\s+([A-Za-z_][A-Za-z0-9_.]*)\s*(?:;|\{)")
        .expect("the namespace declaration regex is valid")
});

/// Extracts the managed selftest's textual namespace declarations in match order.
pub fn declarations(text: &str) -> Vec<String> {
    NAMESPACE
        .captures_iter(text)
        .map(|capture| capture[1].to_owned())
        .collect()
}

/// Checks the engineering registry against selected non-data project and source paths.
pub fn inspect(
    manifest: &str,
    projects: &BTreeSet<String>,
    sources: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<String>, String> {
    let manifest = Manifest::parse(manifest)?;
    let mut registered = manifest.validate()?;
    registered.sort_by(|a, b| a.path.encode_utf16().cmp(b.path.encode_utf16()));

    let actual = ordinal_paths(projects.iter());
    bind(&registered, &actual, projects)?;
    check_project_inputs(&registered, sources)?;

    let paths = ordinal_paths(sources.keys());
    let members = source_members(&registered, &paths)?;
    let checked = namespace_registrations(&registered, members)?;
    let mut findings = Vec::new();
    for path in paths {
        let Some(&(project, global)) = checked.get(path) else {
            continue;
        };
        let observed = &sources[path];
        let matches_expected = observed
            .first()
            .is_some_and(|name| name == project.root_namespace);
        match namespace_check(observed.len(), global, matches_expected) {
            NamespaceCheck::Accepted => {}
            NamespaceCheck::DeclarationCount => {
                findings.push(format!("{path}: source must declare exactly one namespace"));
            }
            NamespaceCheck::WrongNamespace => {
                findings.push(format!(
                    "{path}: namespace {} does not match {}",
                    observed[0], project.root_namespace
                ));
            }
        }
    }
    Ok(findings)
}

// StringComparer.Ordinal orders UTF-16 code units.
fn ordinal_paths<'a>(paths: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
    let mut paths: Vec<_> = paths.map(String::as_str).collect();
    paths.sort_unstable_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    paths
}

fn bind(
    registered: &[Project<'_>],
    actual: &[&str],
    projects: &BTreeSet<String>,
) -> Result<(), String> {
    let registered_paths: HashSet<_> = registered.iter().map(|project| project.path).collect();
    if let Some(path) = actual
        .iter()
        .find(|path| !registered_paths.contains(**path))
    {
        return Err(format!("unregistered engineering project: {path}"));
    }
    if let Some(project) = registered
        .iter()
        .find(|project| !projects.contains(project.path))
    {
        return Err(format!(
            "registered engineering project is absent: {}",
            project.path
        ));
    }
    let mut partitions = HashSet::new();
    for partition in registered
        .iter()
        .filter_map(|project| project.test_partition)
    {
        if !partitions.insert(partition) {
            return Err("duplicate registered test partition".into());
        }
    }
    Ok(())
}

fn check_project_inputs(
    projects: &[Project<'_>],
    sources: &BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    let by_path: HashMap<_, _> = projects
        .iter()
        .map(|project| (project.path, project))
        .collect();
    let mut selected = HashSet::new();
    let mut active = HashSet::new();
    let mut order = Vec::new();

    enum Visit<'a> {
        Enter(&'a str),
        Leave(&'a str),
    }

    // Preserve the managed traversal's first-visit order, including the
    // reference declaration order within each project.
    let mut pending: Vec<_> = projects
        .iter()
        .rev()
        .map(|p| Visit::Enter(p.path))
        .collect();
    while let Some(visit) = pending.pop() {
        match visit {
            Visit::Enter(path) => {
                let project = by_path.get(path).ok_or_else(|| {
                    format!("unregistered producer project reference: {path} (registration {MANIFEST_PATH})")
                })?;
                if active.contains(path) {
                    return Err(format!("cyclic producer project registration: {path}"));
                }
                if selected.insert(path) {
                    active.insert(path);
                    order.push(*project);
                    pending.push(Visit::Leave(path));
                    pending.extend(
                        project
                            .references
                            .iter()
                            .rev()
                            .map(|path| Visit::Enter(path)),
                    );
                }
            }
            Visit::Leave(path) => {
                active.remove(path);
            }
        }
    }

    let mut assemblies = HashSet::new();
    if order
        .iter()
        .any(|project| !assemblies.insert(project.assembly))
    {
        return Err(format!(
            "conflicting selected producer assembly registration: {MANIFEST_PATH}"
        ));
    }
    for project in order {
        for path in project.include.iter().filter_map(FileMapGlob::exact) {
            if !sources.contains_key(path) {
                return Err(format!(
                    "registered Compile input is absent: {}: {path} (registration {MANIFEST_PATH})",
                    project.path
                ));
            }
        }
    }
    Ok(())
}

fn source_members<'a>(
    projects: &[Project<'_>],
    paths: &[&'a str],
) -> Result<Vec<Vec<&'a str>>, String> {
    let mut covered = HashSet::new();
    let mut members = Vec::with_capacity(projects.len());
    for project in projects {
        let mut current = Vec::new();
        for &path in paths {
            let included = matches_any(&project.include, path);
            let excluded = matches_any(&project.exclude, path);
            match compile_membership(included, excluded) {
                CompileMembership::Owned => {
                    covered.insert(path);
                    current.push(path);
                }
                CompileMembership::Excluded => {
                    covered.insert(path);
                }
                CompileMembership::Uncovered => {}
            }
        }
        members.push(current);
    }
    if let Some(path) = paths.iter().find(|path| !covered.contains(**path)) {
        return Err(format!("unregistered engineering source: {path}"));
    }
    Ok(members)
}

fn namespace_registrations<'a, 'p>(
    projects: &'p [Project<'_>],
    members: Vec<Vec<&'a str>>,
) -> Result<HashMap<&'a str, (&'p Project<'p>, bool)>, String> {
    let mut checked: HashMap<&str, (&Project<'_>, bool)> = HashMap::new();
    for (project, owned) in projects.iter().zip(members) {
        for pattern in &project.namespace_exclude {
            if !owned.iter().any(|path| pattern.matches(path)) {
                return Err(format!(
                    "registered namespace exclusion has no owned source: {}: {}",
                    project.path,
                    pattern.pattern()
                ));
            }
        }
        let scoped: Vec<_> = owned
            .into_iter()
            .filter(|path| !matches_any(&project.namespace_exclude, path))
            .collect();
        for path in &project.global_namespace_exceptions {
            if !scoped.contains(path) {
                return Err(format!(
                    "registered global namespace exception is not a checked source of {}: {path}",
                    project.path
                ));
            }
        }
        for path in scoped {
            let global = project.global_namespace_exceptions.contains(&path);
            if let Some(&(previous, previous_global)) = checked.get(path)
                && namespace_conflict(
                    previous.root_namespace == project.root_namespace,
                    previous_global,
                    global,
                )
            {
                return Err(format!(
                    "conflicting namespace registration for {path}: {} and {}",
                    previous.path, project.path
                ));
            }
            checked.insert(path, (project, global));
        }
    }
    Ok(checked)
}

fn matches_any(patterns: &[FileMapGlob], path: &str) -> bool {
    patterns.iter().any(|pattern| pattern.matches(path))
}

#[cfg(test)]
mod tests;
