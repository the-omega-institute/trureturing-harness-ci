// SPDX-License-Identifier: Apache-2.0

use super::{FileMapGlob, policy::external_owner_matches};
use serde::Deserialize;
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use std::collections::HashSet;
use std::fmt;
use std::marker::PhantomData;

pub(super) const MANIFEST_PATH: &str = "Meta/engineering-projects.json";
const INVALID_REGISTRATION: &str = "invalid engineering project registration";

// Serde also permits positional struct deserialization. The managed wire
// contract requires object shape at each record boundary.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    version: i32,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    projects: Option<Vec<Option<Object<Registration>>>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    historical_projects: Option<Vec<Option<Object<Registration>>>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    rule_build_inputs: Option<Vec<Option<String>>>,
    #[serde(default)]
    external_owned_tests: Vec<Option<Object<ExternalOwnedTest>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExternalOwnedTest {
    path: String,
    assembly: String,
    test_partition: String,
    owner: Object<Owner>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    path: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    assembly: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    path: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    assembly: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    role: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    include: Option<Vec<Option<String>>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    exclude: Option<Vec<Option<String>>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    references: Option<Vec<Option<String>>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    owner: Option<Object<Owner>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    owned_test_assembly: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    test_partition: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    root_namespace: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    namespace_exclude: Option<Vec<Option<String>>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    global_namespace_exceptions: Option<Vec<Option<String>>>,
}

struct Identity<'a> {
    path: &'a str,
    assembly: &'a str,
    references: Vec<&'a str>,
    test_partition: Option<&'a str>,
}

pub(super) struct Project<'a> {
    pub path: &'a str,
    pub assembly: &'a str,
    pub references: Vec<&'a str>,
    pub test_partition: Option<&'a str>,
    pub root_namespace: &'a str,
    pub include: Vec<FileMapGlob>,
    pub exclude: Vec<FileMapGlob>,
    pub namespace_exclude: Vec<FileMapGlob>,
    pub global_namespace_exceptions: Vec<&'a str>,
}

impl Manifest {
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str::<Option<Object<Self>>>(text)
            .map_err(|error| format!("{INVALID_REGISTRATION}: {error}"))?
            .map(|object| object.0)
            .ok_or_else(invalid_version)
    }

    pub(super) fn validate(&self) -> Result<Vec<Project<'_>>, String> {
        let (Some(projects), Some(historical)) = (&self.projects, &self.historical_projects) else {
            return Err(invalid_version());
        };
        if self.version != 1 {
            return Err(invalid_version());
        }
        if !self.rule_build_inputs.as_ref().is_some_and(|inputs| {
            unique(inputs)
                && inputs
                    .iter()
                    .all(|path| path.as_deref().is_some_and(valid_rule_input))
        }) {
            return Err("invalid or duplicate input registration: rule_build_inputs".into());
        }

        let mut paths = HashSet::new();
        let mut declarations = Vec::with_capacity(projects.len() + historical.len());
        for project in projects.iter().chain(historical) {
            let Some(Object(project)) = project else {
                return Err("invalid or duplicate engineering project registration: ".into());
            };
            let identity = project.identity(&mut paths)?;
            declarations.push((project, identity));
        }

        // Historical declarations take part in the same schema and pattern
        // validation. Only active declarations bind current project/source paths.
        let mut registered = Vec::with_capacity(projects.len());
        for (index, (declaration, identity)) in declarations.into_iter().enumerate() {
            let project = declaration.project(identity)?;
            if index < projects.len() {
                registered.push(project);
            }
        }
        self.validate_external_owned_tests(projects)?;
        Ok(registered)
    }

    fn validate_external_owned_tests(
        &self,
        projects: &[Option<Object<Registration>>],
    ) -> Result<(), String> {
        if self.external_owned_tests.is_empty() {
            return Ok(());
        }
        // The physical declarations have already passed identity validation.
        // Historical declarations may retain a retired selector, but cannot
        // supply an owner or participate in the current test plan.
        let current: Vec<_> = projects.iter().flatten().map(|p| &p.0).collect();
        let mut paths: HashSet<_> = current.iter().filter_map(|p| p.path.as_deref()).collect();
        let mut assemblies: HashSet<_> = current
            .iter()
            .filter_map(|p| p.assembly.as_deref())
            .map(assembly_key)
            .collect();
        let mut partitions: HashSet<_> = current
            .iter()
            .filter_map(|p| p.test_partition.as_deref())
            .collect();
        for row in &self.external_owned_tests {
            let Some(Object(test)) = row else {
                return Err("invalid or duplicate external owned test identity: ".into());
            };
            let path = test.path.as_str();
            if !valid_project_path(path)
                || !valid_assembly(&test.assembly)
                || !trimmed_nonempty(&test.test_partition)
                || !paths.insert(path)
                || !assemblies.insert(assembly_key(&test.assembly))
                || !partitions.insert(&test.test_partition)
            {
                return Err(format!(
                    "invalid or duplicate external owned test identity: {path}"
                ));
            }
            let owner = &test.owner.0;
            if !owner.path.as_deref().is_some_and(valid_project_path)
                || !owner.assembly.as_deref().is_some_and(valid_assembly)
                || !current.iter().any(|product| {
                    external_owner_matches(
                        product.role.as_deref() == Some("production"),
                        product.path == owner.path,
                        product.assembly.as_deref().map(assembly_key)
                            == owner.assembly.as_deref().map(assembly_key),
                        product.owned_test_assembly.as_deref().map(assembly_key)
                            == Some(assembly_key(&test.assembly)),
                    )
                })
            {
                return Err(format!(
                    "invalid production owner for external owned test: {path}"
                ));
            }
        }
        Ok(())
    }
}

fn assembly_key(assembly: &str) -> String {
    // Ordinal assembly identity ignores case without expanding one character
    // into several (for example, sharp s is distinct from SS).
    assembly
        .chars()
        .map(|ch| {
            let mut uppercase = ch.to_uppercase();
            let first = uppercase.next().unwrap();
            if uppercase.next().is_none() && (ch.is_ascii() || !first.is_ascii()) {
                first
            } else {
                ch
            }
        })
        .collect()
}

impl Registration {
    fn identity<'a>(&'a self, paths: &mut HashSet<&'a str>) -> Result<Identity<'a>, String> {
        let path = self.path.as_deref().unwrap_or_default();
        if !valid_project_path(path) || !paths.insert(path) {
            return Err(format!(
                "invalid or duplicate engineering project registration: {path}"
            ));
        }
        let assembly = self.assembly.as_deref().unwrap_or_default();
        let role = self.role.as_deref().unwrap_or_default();
        if !valid_assembly(assembly)
            || !matches!(
                role,
                "production"
                    | "owned-test"
                    | "cross-cutting-test"
                    | "test-support"
                    | "compile-fail-proof"
            )
        {
            return Err(format!("invalid engineering identity or role: {path}"));
        }
        let owned_test = self.owned_test_assembly.as_deref();
        if if role == "production" {
            !owned_test.is_some_and(valid_assembly)
        } else {
            owned_test.is_some()
        } {
            return Err(format!("invalid registered owned test identity: {path}"));
        }
        if if role == "owned-test" {
            !self.owner.as_ref().is_some_and(|Object(owner)| {
                owner.path.as_deref().is_some_and(valid_project_path)
                    && owner.assembly.as_deref().is_some_and(valid_assembly)
            })
        } else {
            self.owner.is_some()
        } {
            return Err(format!("invalid registered production owner: {path}"));
        }
        let test_partition = self.test_partition.as_deref();
        if if matches!(role, "owned-test" | "cross-cutting-test") {
            !test_partition.is_some_and(trimmed_nonempty)
        } else {
            test_partition.is_some()
        } {
            return Err(format!("invalid registered test partition: {path}"));
        }
        let references = self.references.as_deref().filter(|references| {
            references
                .iter()
                .all(|path| path.as_deref().is_some_and(valid_project_path))
                && unique(references)
        });
        let Some(references) = references else {
            return Err(format!(
                "invalid or duplicate registered project reference: {path}"
            ));
        };
        Ok(Identity {
            path,
            assembly,
            references: references.iter().filter_map(Option::as_deref).collect(),
            test_partition,
        })
    }

    fn project<'a>(&'a self, identity: Identity<'a>) -> Result<Project<'a>, String> {
        let path = identity.path;
        let include = patterns(self.include.as_deref(), path)?;
        let exclude = patterns(self.exclude.as_deref(), path)?;
        let root_namespace = self.root_namespace.as_deref().unwrap_or_default();
        if !root_namespace.split('.').all(valid_identifier) {
            return Err(format!(
                "invalid registered root_namespace: {path}: {root_namespace}"
            ));
        }
        let namespace_exclude = patterns(self.namespace_exclude.as_deref(), path)?;
        let globals = patterns(self.global_namespace_exceptions.as_deref(), path)?;
        if globals.iter().any(|glob| glob.exact().is_none()) {
            return Err(format!(
                "registered global namespace exceptions must be exact source paths: {path}"
            ));
        }

        Ok(Project {
            path,
            assembly: identity.assembly,
            references: identity.references,
            test_partition: identity.test_partition,
            root_namespace,
            include,
            exclude,
            namespace_exclude,
            global_namespace_exceptions: self
                .global_namespace_exceptions
                .iter()
                .flatten()
                .filter_map(Option::as_deref)
                .collect(),
        })
    }
}

fn patterns(
    patterns: Option<&[Option<String>]>,
    project: &str,
) -> Result<Vec<FileMapGlob>, String> {
    let Some(patterns) = patterns.filter(|patterns| unique(patterns)) else {
        return Err(format!(
            "missing or duplicate registered source patterns: {project}"
        ));
    };
    patterns
        .iter()
        .map(|pattern| {
            let pattern = pattern.as_deref().unwrap_or_default();
            if !pattern.ends_with(".cs") || pattern.contains(':') {
                return Err(format!(
                    "invalid registered source pattern: {project}: {pattern}"
                ));
            }
            FileMapGlob::compile(pattern)
                .map_err(|error| format!("{INVALID_REGISTRATION}: {error}"))
        })
        .collect()
}

fn invalid_version() -> String {
    "invalid engineering project registration version or projects".into()
}

fn unique(values: &[Option<String>]) -> bool {
    let mut seen = HashSet::new();
    values.iter().all(|value| seen.insert(value.as_deref()))
}

fn valid_repository_path(path: &str) -> bool {
    !path.contains(['\\', '\0']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn valid_project_path(path: &str) -> bool {
    valid_repository_path(path) && path.ends_with(".csproj") && !path.contains([':', '*'])
}

fn valid_rule_input(path: &str) -> bool {
    valid_repository_path(path)
        && path == path.trim()
        && path.bytes().all(|byte| (b' '..=b'~').contains(&byte))
        && !path.contains([':', '*', '?'])
}

fn trimmed_nonempty(text: &str) -> bool {
    !text.is_empty() && text == text.trim()
}

fn valid_assembly(assembly: &str) -> bool {
    trimmed_nonempty(assembly)
        && !assembly.contains(['/', '\\', ':'])
        && !assembly.chars().any(char::is_control)
}

fn valid_identifier(part: &str) -> bool {
    let mut bytes = part.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}
