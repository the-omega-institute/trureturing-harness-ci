//! The strict wire contract and the part of ProjectInputs observable by Read.
use super::MANIFEST;
use crate::policy;
use serde::{
    Deserialize,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    marker::PhantomData,
};

// Unlike Serde's default struct representation, the registration reader
// never accepts positional arrays. Preserve duplicate detection in the map.
#[derive(Debug)]
struct Object<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Record<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Record<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<M: MapAccess<'de>>(self, m: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(m)).map(Object)
            }
        }
        d.deserialize_map(Record(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: i32,
    projects: Vec<Object<Project>>,
    historical_projects: Vec<Object<Project>>,
    rule_build_inputs: Vec<String>,
    #[serde(default)]
    external_owned_tests: Vec<Object<External>>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct Owner {
    pub path: String,
    pub assembly: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct External {
    pub path: String,
    pub assembly: String,
    test_partition: String,
    owner: Object<Owner>,
}
impl External {
    pub fn owner(&self) -> &Owner {
        &self.owner.0
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Project {
    pub path: String,
    pub assembly: String,
    pub role: String,
    pub references: Vec<String>,
    // Required parameters may be null. Missing keys are invalid.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    owner: Option<Object<Owner>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub owned_test_assembly: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub test_partition: Option<String>,
    pub include: Vec<String>,
    exclude: Vec<String>,
    pub root_namespace: String,
    namespace_exclude: Vec<String>,
    global_namespace_exceptions: Vec<String>,
}
impl Project {
    pub fn test(&self) -> bool {
        matches!(self.role.as_str(), "owned-test" | "cross-cutting-test")
    }
    pub fn owner(&self) -> Option<&Owner> {
        self.owner.as_ref().map(|o| &o.0)
    }
    fn validate(&self, paths: &mut HashSet<String>) -> Result<(), String> {
        let path = &self.path;
        if !project_path(path) || !paths.insert(path.clone()) {
            return Err(format!(
                "invalid or duplicate engineering project registration: {path}"
            ));
        }
        if !assembly(&self.assembly)
            || !matches!(
                self.role.as_str(),
                "production"
                    | "owned-test"
                    | "cross-cutting-test"
                    | "test-support"
                    | "compile-fail-proof"
            )
        {
            return Err(format!("invalid engineering identity or role: {path}"));
        }
        if (self.role == "production") != self.owned_test_assembly.is_some()
            || self
                .owned_test_assembly
                .as_deref()
                .is_some_and(|a| !assembly(a))
        {
            return Err(format!("invalid registered owned test identity: {path}"));
        }
        if (self.role == "owned-test") != self.owner.is_some()
            || self
                .owner()
                .is_some_and(|o| !project_path(&o.path) || !assembly(&o.assembly))
        {
            return Err(format!("invalid registered production owner: {path}"));
        }
        if self.test() != self.test_partition.is_some()
            || self.test_partition.as_deref().is_some_and(|s| !trimmed(s))
        {
            return Err(format!("invalid registered test partition: {path}"));
        }
        if self.references.iter().any(|r| !project_path(r)) || duplicates(&self.references) {
            return Err(format!(
                "invalid or duplicate registered project reference: {path}"
            ));
        }
        Ok(())
    }
    fn validate_patterns(&self) -> Result<(), String> {
        let path = &self.path;
        let patterns = |items: &[String]| {
            if duplicates(items) {
                return Err(format!(
                    "missing or duplicate registered source patterns: {path}"
                ));
            }
            for p in items {
                if !p.ends_with(".cs") || p.contains(':') {
                    return Err(format!("invalid registered source pattern: {path}: {p}"));
                }
                if !safe(p) {
                    return Err(format!(
                        "invalid engineering project registration: unsafe FILEMAP pattern: {p}"
                    ));
                }
            }
            Ok(())
        };
        patterns(&self.include)?;
        patterns(&self.exclude)?;
        if !self.root_namespace.split('.').all(|part| {
            part.as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        }) {
            return Err(format!(
                "invalid registered root_namespace: {path}: {}",
                self.root_namespace
            ));
        }
        patterns(&self.namespace_exclude)?;
        patterns(&self.global_namespace_exceptions)?;
        if self
            .global_namespace_exceptions
            .iter()
            .any(|p| p.contains('*'))
        {
            return Err(format!(
                "registered global namespace exceptions must be exact source paths: {path}"
            ));
        }
        Ok(())
    }
}

fn duplicates<T: std::hash::Hash + Eq>(values: &[T]) -> bool {
    let mut seen = HashSet::new();
    values.iter().any(|s| !seen.insert(s))
}
fn trimmed(s: &str) -> bool {
    !s.is_empty() && s.trim() == s
}
fn repository_path(s: &str) -> bool {
    !s.contains(['\\', '\0']) && s.split('/').all(|part| !matches!(part, "" | "." | ".."))
}
fn safe(s: &str) -> bool {
    trimmed(s)
        && repository_path(s)
        && !s.contains('?')
        && s.bytes().all(|b| (32..=126).contains(&b))
}
fn project_path(s: &str) -> bool {
    repository_path(s) && s.ends_with(".csproj") && !s.contains([':', '*'])
}
fn assembly(s: &str) -> bool {
    trimmed(s) && !s.contains(['/', '\\', ':']) && !s.contains(char::is_control)
}

// OrdinalIgnoreCase uses one-to-one casing, never a full case expansion.
pub(super) fn identity(s: &str) -> String {
    s.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            let fallback = match (upper.next(), upper.next()) {
                (Some(u), None) => u,
                _ => c,
            };
            char::from_u32(policy::ordinal_upper(c as u32, fallback as u32))
                .expect("ordinal casing preserves Unicode scalars")
        })
        .collect()
}

pub(super) struct Registry {
    pub projects: Vec<Project>,
    pub external: Vec<External>,
}
impl Registry {
    pub fn parse(text: &str, files: &HashSet<&str>) -> Result<Self, String> {
        let Object(m): Object<Manifest> = serde_json::from_str(text)
            .map_err(|e| format!("invalid engineering project registration: {e}"))?;
        if m.version != 1 {
            return Err("invalid engineering project registration version or projects".into());
        }
        if duplicates(&m.rule_build_inputs)
            || m.rule_build_inputs
                .iter()
                .any(|p| !safe(p) || p.contains([':', '*']))
        {
            return Err("invalid or duplicate input registration: rule_build_inputs".into());
        }
        let mut paths = HashSet::new();
        for p in m.projects.iter().chain(&m.historical_projects) {
            p.0.validate(&mut paths)?
        }
        let mut registry = Self {
            projects: m.projects.into_iter().map(|p| p.0).collect(),
            external: m.external_owned_tests.into_iter().map(|t| t.0).collect(),
        };
        registry.validate_external()?;
        for p in registry
            .projects
            .iter()
            .chain(m.historical_projects.iter().map(|p| &p.0))
        {
            p.validate_patterns()?
        }
        registry
            .projects
            .sort_by(|a, b| crate::ordinal(&a.path, &b.path));
        registry.bind(files)?;
        Ok(registry)
    }
    fn validate_external(&self) -> Result<(), String> {
        let by_path: HashMap<_, _> = self.projects.iter().map(|p| (p.path.as_str(), p)).collect();
        let mut paths: HashSet<_> = by_path.keys().copied().collect();
        let mut assemblies: HashSet<_> = self
            .projects
            .iter()
            .map(|p| identity(&p.assembly))
            .collect();
        let mut partitions: HashSet<_> = self
            .projects
            .iter()
            .filter_map(|p| p.test_partition.as_deref())
            .collect();
        for t in &self.external {
            if !project_path(&t.path)
                || !assembly(&t.assembly)
                || !trimmed(&t.test_partition)
                || !paths.insert(&t.path)
                || !assemblies.insert(identity(&t.assembly))
                || !partitions.insert(&t.test_partition)
            {
                return Err(format!(
                    "invalid or duplicate external owned test identity: {}",
                    t.path
                ));
            }
            let o = t.owner();
            if !by_path.get(o.path.as_str()).is_some_and(|p| {
                p.role == "production"
                    && identity(&p.assembly) == identity(&o.assembly)
                    && p.owned_test_assembly
                        .as_deref()
                        .is_some_and(|a| identity(a) == identity(&t.assembly))
            }) {
                return Err(format!(
                    "invalid production owner for external owned test: {}",
                    t.path
                ));
            }
        }
        Ok(())
    }

    fn bind(&self, files: &HashSet<&str>) -> Result<(), String> {
        let map: HashMap<_, _> = self.projects.iter().map(|p| (p.path.as_str(), p)).collect();
        if let Some(extra) = files
            .iter()
            .copied()
            .filter(|p| p.ends_with(".csproj") && !map.contains_key(p))
            .min_by(|a, b| crate::ordinal(a, b))
        {
            return Err(format!("unregistered engineering project: {extra}"));
        }
        if let Some(p) = self
            .projects
            .iter()
            .find(|p| !files.contains(p.path.as_str()))
        {
            return Err(format!(
                "registered engineering project is absent: {}",
                p.path
            ));
        }
        let mut partitions = HashSet::new();
        if self
            .projects
            .iter()
            .filter_map(|p| p.test_partition.as_deref())
            .any(|p| !partitions.insert(p))
        {
            return Err("duplicate registered test partition".into());
        }
        // Ordered DFS with explicit exits preserves the first reference error
        // without relying on the process stack for deep graphs.
        let mut seen = HashSet::new();
        let mut active = HashSet::new();
        let mut order = Vec::new();
        for project in &self.projects {
            let mut stack = vec![(project.path.as_str(), false)];
            while let Some((path, exit)) = stack.pop() {
                if exit {
                    active.remove(path);
                    continue;
                }
                let Some(&p) = map.get(path) else {
                    return Err(format!(
                        "unregistered producer project reference: {path} (registration {MANIFEST})"
                    ));
                };
                if active.contains(path) {
                    return Err(format!("cyclic producer project registration: {path}"));
                }
                if seen.insert(path) {
                    active.insert(path);
                    order.push(p);
                    stack.push((path, true));
                    stack.extend(p.references.iter().rev().map(|r| (r.as_str(), false)));
                }
            }
        }
        let mut assemblies = HashSet::new();
        if order.iter().any(|p| !assemblies.insert(&p.assembly)) {
            return Err(format!(
                "conflicting selected producer assembly registration: {MANIFEST}"
            ));
        }
        // Read discards the glob expansion. Only exact inputs require a hit.
        for p in order {
            for input in &p.include {
                if !input.contains('*') && !files.contains(input.as_str()) {
                    return Err(format!(
                        "registered Compile input is absent: {}: {input} (registration {MANIFEST})",
                        p.path
                    ));
                }
            }
        }
        Ok(())
    }
}
