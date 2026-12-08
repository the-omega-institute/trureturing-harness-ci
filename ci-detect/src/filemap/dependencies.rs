use super::{
    RegistryError, Result,
    conform::{Candidate, Finding, add, is_policy_path},
    entry::{Kind, Pattern},
    facts::{read_text, repo_path},
};
use aho_corasick::AhoCorasick;
use regex::Regex;
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fmt,
    marker::PhantomData,
    sync::LazyLock,
};

pub(super) const ENGINEERING: &str = "Meta/engineering-projects.json";

// .NET's \s includes Unicode separators and NEL, but excludes the information separators.
static IMPORT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?m)^[\p{Z}\t\n\v\f\r\u{85}]*import[\p{Z}\t\n\v\f\r\u{85}]+([A-Za-z0-9_.]+)[\p{Z}\t\n\v\f\r\u{85}]*$"
).unwrap()
});

fn machine_path(path: &str) -> bool {
    [".toml", ".yaml", ".yml", ".json", ".scribe.cs"]
        .iter()
        .any(|suffix| path.ends_with(suffix))
}

pub(super) fn inspect(candidate: &Candidate) -> Result<(Vec<Finding>, bool)> {
    let mut engineering_checked = false;
    let generated: Vec<_> = candidate
        .present
        .iter()
        .map(|row| row.path.as_str())
        .filter(|path| matches!(candidate.matches(path), [entry] if entry.kind == Kind::Generated))
        .collect();
    // Preserve overlapping literal matches and the ordinal producer order.
    let search = AhoCorasick::new(&generated).map_err(|error| error.to_string())?;
    let mut findings = Vec::new();
    for row in candidate.selected() {
        let path = row.path.as_str();
        let lean = path.ends_with(".lean");
        let entries = candidate.matches(path);
        let machine = machine_path(path);
        let data = matches!(entries, [entry] if entry.kind == Kind::Data);
        if !lean && !(data && machine) {
            continue;
        }
        let text = row.read_text()?;
        if entries.len() != 1 {
            continue;
        }
        if crate::policy::filemap_data_dependency(data, is_policy_path(path), machine) {
            let content;
            let strings = if path == ENGINEERING {
                content = engineering(&text)?;
                engineering_checked = true;
                let mut strings = Vec::new();
                json_strings(&content, &mut strings);
                strings
            } else {
                vec![text.as_str()]
            };
            let mut matched: Vec<_> = strings
                .into_iter()
                .flat_map(|string| search.find_overlapping_iter(string))
                .map(|found| found.pattern().as_usize())
                .collect();
            matched.sort_unstable();
            matched.dedup();
            for index in matched {
                let artifact = generated[index];
                add(
                    &mut findings,
                    "FILEMAP-DATA-GENERATED-DEPENDENCY",
                    path,
                    format!("machine-readable data references generated artifact {artifact}"),
                );
            }
        }
        if lean {
            for import in IMPORT.captures_iter(&text) {
                let imported = import[1].replace('.', "/") + ".lean";
                if matches!(candidate.registry.matches(&imported).as_slice(), [entry] if entry.kind == Kind::Generated)
                {
                    add(
                        &mut findings,
                        "FILEMAP-LEAN-GENERATED-IMPORT",
                        path,
                        format!("Lean imports generated artifact {imported}"),
                    );
                }
            }
        }
    }
    // Data verifiers apply even when the dependency scope excludes their input.
    // A schema failure propagates above for a selected input. An unselected bad
    // registry supplies no role evidence.
    let registered = candidate
        .registered_judge_data(ENGINEERING)
        .is_some_and(|entry| {
            entry.verifies(super::actors::ENGINEERING_READER)
                || entry
                    .consumers
                    .iter()
                    .any(|name| name == super::actors::ENGINEERING_READER)
        });
    let observed = registered
        && (engineering_checked
            || read_text(ENGINEERING)
                .and_then(|text| engineering(&text))
                .is_ok());
    Ok((findings, observed))
}

fn json_strings<'a>(value: &'a Value, strings: &mut Vec<&'a str>) {
    match value {
        Value::String(string) => strings.push(string),
        Value::Array(items) => items.iter().for_each(|value| json_strings(value, strings)),
        Value::Object(fields) => fields
            .values()
            .for_each(|value| json_strings(value, strings)),
        _ => {}
    }
}

fn required_nullable<'de, D, T>(deserializer: D) -> std::result::Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EngineeringManifest {
    version: i32,
    #[serde(deserialize_with = "required_nullable")]
    projects: Option<Vec<Option<Project>>>,
    #[serde(deserialize_with = "required_nullable")]
    historical_projects: Option<Vec<Option<Project>>>,
    #[serde(deserialize_with = "required_nullable")]
    rule_build_inputs: Option<Vec<Option<String>>>,
    #[serde(default = "no_external_owned_tests")]
    external_owned_tests: Option<Vec<Option<Object<ExternalOwnedTest>>>>,
}

fn no_external_owned_tests() -> Option<Vec<Option<Object<ExternalOwnedTest>>>> {
    Some(Vec::new())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExternalOwnedTest {
    #[serde(deserialize_with = "required_nullable")]
    path: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    assembly: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    test_partition: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    owner: Option<Object<Owner>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    #[serde(deserialize_with = "required_nullable")]
    path: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    assembly: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    #[serde(deserialize_with = "required_nullable")]
    path: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    assembly: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    role: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    include: Option<Vec<Option<String>>>,
    #[serde(deserialize_with = "required_nullable")]
    exclude: Option<Vec<Option<String>>>,
    #[serde(deserialize_with = "required_nullable")]
    references: Option<Vec<Option<String>>>,
    #[serde(deserialize_with = "required_nullable")]
    owner: Option<Owner>,
    #[serde(deserialize_with = "required_nullable")]
    owned_test_assembly: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    test_partition: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    root_namespace: Option<String>,
    #[serde(deserialize_with = "required_nullable")]
    namespace_exclude: Option<Vec<Option<String>>>,
    #[serde(deserialize_with = "required_nullable")]
    global_namespace_exceptions: Option<Vec<Option<String>>>,
}

fn assembly(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        !value.is_empty()
            && value.trim() == value
            && !value
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':'))
    })
}

fn project_path(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        repo_path(value) && value.ends_with(".csproj") && !value.contains([':', '*'])
    })
}

fn test_partition(value: Option<&str>) -> bool {
    value.is_some_and(|name| !name.is_empty() && name.trim() == name)
}

fn test_role(role: &str) -> bool {
    matches!(role, "owned-test" | "cross-cutting-test")
}

fn unique(values: Option<&[Option<String>]>) -> bool {
    values.is_some_and(|values| values.iter().collect::<HashSet<_>>().len() == values.len())
}

fn project_declarations(manifest: &EngineeringManifest) -> Result<Vec<&Project>> {
    if manifest.version != 1
        || manifest.projects.is_none()
        || manifest.historical_projects.is_none()
    {
        return Err("invalid engineering project registration version or projects".into());
    }
    let inputs = manifest.rule_build_inputs.as_deref();
    if !unique(inputs)
        || inputs.unwrap().iter().any(|path| {
            !path.as_deref().is_some_and(|path| {
                repo_path(path)
                    && path.trim() == path
                    && path.bytes().all(|byte| {
                        (b' '..=b'~').contains(&byte) && !matches!(byte, b':' | b'*' | b'?')
                    })
            })
        })
    {
        return Err("invalid or duplicate input registration: rule_build_inputs".into());
    }

    let mut paths = HashSet::new();
    let mut declarations = Vec::new();
    for project in manifest
        .projects
        .as_ref()
        .unwrap()
        .iter()
        .chain(manifest.historical_projects.as_ref().unwrap())
    {
        let Some(project) = project else {
            return Err("invalid or duplicate engineering project registration: ".into());
        };
        let path = project.path.as_deref().unwrap_or_default();
        if !project_path(project.path.as_deref()) || !paths.insert(path) {
            return Err(format!(
                "invalid or duplicate engineering project registration: {path}"
            ));
        }
        let role = project.role.as_deref().unwrap_or_default();
        if !assembly(project.assembly.as_deref())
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
        let owned = project.owned_test_assembly.as_deref();
        if (role == "production" && !assembly(owned)) || (role != "production" && owned.is_some()) {
            return Err(format!("invalid registered owned test identity: {path}"));
        }
        let valid_owner = if role == "owned-test" {
            project.owner.as_ref().is_some_and(|owner| {
                project_path(owner.path.as_deref()) && assembly(owner.assembly.as_deref())
            })
        } else {
            project.owner.is_none()
        };
        if !valid_owner {
            return Err(format!("invalid registered production owner: {path}"));
        }
        let partition = project.test_partition.as_deref();
        let valid_partition = if test_role(role) {
            test_partition(partition)
        } else {
            partition.is_none()
        };
        if !valid_partition {
            return Err(format!("invalid registered test partition: {path}"));
        }
        let references = project.references.as_deref();
        if !unique(references)
            || references
                .unwrap()
                .iter()
                .any(|reference| !project_path(reference.as_deref()))
        {
            return Err(format!(
                "invalid or duplicate registered project reference: {path}"
            ));
        }
        declarations.push(project);
    }
    Ok(declarations)
}

fn assembly_identity(value: &str) -> String {
    // OrdinalIgnoreCase uses one-to-one uppercase mappings and preserves these
    // two non-ASCII characters whose uppercase forms would be ASCII.
    value
        .chars()
        .map(|ch| match ch {
            '\u{0131}' | '\u{017f}' => ch,
            // Rust applies full casing, including expansions of Greek iota subscripts.
            '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => {
                char::from_u32(u32::from(ch) + 8).unwrap()
            }
            '\u{1fb3}' => '\u{1fbc}',
            '\u{1fc3}' => '\u{1fcc}',
            '\u{1ff3}' => '\u{1ffc}',
            _ => {
                let mut upper = ch.to_uppercase();
                let first = upper.next().unwrap();
                if upper.next().is_none() { first } else { ch }
            }
        })
        .collect()
}

fn validate_external_owned_tests(manifest: &EngineeringManifest) -> Result<()> {
    let tests = manifest
        .external_owned_tests
        .as_ref()
        .ok_or("invalid external_owned_tests registration")?;
    if tests.is_empty() {
        return Ok(());
    }

    // The declaration pass has validated both project lists. Only current
    // projects can own external tests or collide with their identities.
    let projects = manifest.projects.as_ref().unwrap().iter().flatten();
    let by_path: HashMap<_, _> = projects
        .clone()
        .map(|project| (project.path.as_deref().unwrap(), project))
        .collect();
    let mut paths: HashSet<_> = by_path.keys().copied().collect();
    let mut assemblies: HashSet<_> = projects
        .clone()
        .map(|project| assembly_identity(project.assembly.as_deref().unwrap()))
        .collect();
    let mut partitions: HashSet<_> = projects
        .filter(|project| test_role(project.role.as_deref().unwrap()))
        .map(|project| project.test_partition.as_deref().unwrap())
        .collect();

    for test in tests {
        let Some(Object(test)) = test else {
            return Err("invalid or duplicate external owned test identity: ".into());
        };
        let path = test.path.as_deref().unwrap_or_default();
        let name = test.assembly.as_deref();
        let partition = test.test_partition.as_deref();
        if !project_path(test.path.as_deref())
            || !assembly(name)
            || !test_partition(partition)
            || !paths.insert(path)
            || !assemblies.insert(assembly_identity(name.unwrap()))
            || !partitions.insert(partition.unwrap())
        {
            return Err(format!(
                "invalid or duplicate external owned test identity: {path}"
            ));
        }

        let valid_owner = test.owner.as_ref().is_some_and(|Object(owner)| {
            let owner_path = owner.path.as_deref();
            let owner_name = owner.assembly.as_deref();
            project_path(owner_path)
                && assembly(owner_name)
                && by_path.get(owner_path.unwrap()).is_some_and(|product| {
                    product.role.as_deref() == Some("production")
                        && assembly_identity(owner_name.unwrap())
                            == assembly_identity(product.assembly.as_deref().unwrap())
                        && assembly_identity(name.unwrap())
                            == assembly_identity(product.owned_test_assembly.as_deref().unwrap())
                })
        });
        if !valid_owner {
            return Err(format!(
                "invalid production owner for external owned test: {path}"
            ));
        }
    }
    Ok(())
}

fn patterns(values: Option<&[Option<String>]>, path: &str) -> Result<()> {
    if !unique(values) {
        return Err(format!(
            "missing or duplicate registered source patterns: {path}"
        ));
    }
    for pattern in values.unwrap() {
        let pattern = pattern.as_deref().unwrap_or_default();
        if !pattern.ends_with(".cs") || pattern.contains(':') {
            return Err(format!(
                "invalid registered source pattern: {path}: {pattern}"
            ));
        }
        Pattern::parse(pattern).map_err(|error| match error {
            RegistryError::Infrastructure(message) | RegistryError::Finding { message, .. } => {
                format!("invalid engineering project registration: {message}")
            }
        })?;
    }
    Ok(())
}

fn identifier(part: &str) -> bool {
    part.as_bytes()
        .first()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn invalid_json(text: &str, error: serde_path_to_error::Error<serde_json::Error>) -> String {
    let json = error.inner();
    let line = json.line().saturating_sub(1);
    let byte = json.column().saturating_sub(1);
    if json.to_string().starts_with("expected value")
        && let Some(token) = text
            .as_bytes()
            .split(|value| *value == b'\n')
            .nth(line)
            .and_then(|line| line.get(byte))
            .copied()
            .filter(u8::is_ascii_graphic)
    {
        let path = error.path().to_string();
        let path = if path == "." {
            "$".into()
        } else if path.starts_with('[') {
            format!("${path}")
        } else {
            format!("$.{path}")
        };
        return format!(
            "invalid engineering project registration: '{}' is an invalid start of a value. Path: {path} | LineNumber: {line} | BytePositionInLine: {byte}.",
            char::from(token)
        );
    }
    format!("invalid engineering project registration: {json}")
}

fn engineering(text: &str) -> Result<Value> {
    let mut reader = serde_json::Deserializer::from_str(text);
    let manifest: Option<EngineeringManifest> =
        serde_path_to_error::deserialize(&mut reader).map_err(|error| invalid_json(text, error))?;
    reader
        .end()
        .map_err(|error| format!("invalid engineering project registration: {error}"))?;
    let manifest =
        manifest.ok_or("invalid engineering project registration version or projects")?;
    let declarations = project_declarations(&manifest)?;
    validate_external_owned_tests(&manifest)?;
    for project in declarations {
        let path = project.path.as_deref().unwrap();
        patterns(project.include.as_deref(), path)?;
        patterns(project.exclude.as_deref(), path)?;
        if !project
            .root_namespace
            .as_deref()
            .is_some_and(|namespace| namespace.split('.').all(identifier))
        {
            let namespace = project.root_namespace.as_deref().unwrap_or_default();
            return Err(format!(
                "invalid registered root_namespace: {path}: {namespace}"
            ));
        }
        patterns(project.namespace_exclude.as_deref(), path)?;
        patterns(project.global_namespace_exceptions.as_deref(), path)?;
        if project
            .global_namespace_exceptions
            .as_ref()
            .unwrap()
            .iter()
            .flatten()
            .any(|pattern| pattern.contains('*'))
        {
            return Err(format!(
                "registered global namespace exceptions must be exact source paths: {path}"
            ));
        }
    }
    serde_json::from_str(text)
        .map_err(|error| format!("invalid engineering project registration: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_path_and_code_keep_import_order() {
        let source = "import Made.Zeta\nimport Made.Alpha\n";
        let modules = IMPORT
            .captures_iter(source)
            .map(|capture| capture[1].to_owned())
            .collect::<Vec<_>>();
        assert_eq!(modules, ["Made.Zeta", "Made.Alpha"]);
    }

    #[test]
    fn only_json_values_supply_dependency_text() {
        let source = serde_json::json!({"Generated/Key": ["Generated/Value", {"Field": "Generated/Nested"}]});
        let mut strings = Vec::new();
        json_strings(&source, &mut strings);
        strings.sort_by(|a, b| super::super::ordinal(a, b));
        assert_eq!(strings, ["Generated/Nested", "Generated/Value"]);
    }

    fn external_manifest() -> Value {
        let external = serde_json::json!({
            "path": "tests/Core.Tests.csproj",
            "assembly": "CORE.TESTS",
            "test_partition": "tests/Core",
            "owner": {"path": "src/Core.csproj", "assembly": "CORE"}
        });
        let mut legacy = external.clone();
        legacy["role"] = "owned-test".into();
        legacy["references"] = serde_json::json!(["src/Core.csproj"]);
        legacy["owned_test_assembly"] = Value::Null;
        legacy["include"] = serde_json::json!([]);
        legacy["exclude"] = serde_json::json!([]);
        legacy["root_namespace"] = "Core.Tests".into();
        legacy["namespace_exclude"] = serde_json::json!([]);
        legacy["global_namespace_exceptions"] = serde_json::json!([]);
        serde_json::json!({
            "version": 1,
            "projects": [{
                "path": "src/Core.csproj", "assembly": "Core", "role": "production",
                "references": [], "owner": null, "owned_test_assembly": "Core.Tests",
                "test_partition": null, "include": [], "exclude": [],
                "root_namespace": "Core", "namespace_exclude": [], "global_namespace_exceptions": []
            }],
            "historical_projects": [legacy],
            "rule_build_inputs": [],
            "external_owned_tests": [external]
        })
    }

    #[test]
    fn external_owned_tests_validate_current_owners_and_keep_dependency_text() {
        let manifest = external_manifest();
        let parsed = engineering(&manifest.to_string()).unwrap();
        let mut strings = Vec::new();
        json_strings(&parsed["external_owned_tests"], &mut strings);
        assert_eq!(
            strings,
            [
                "tests/Core.Tests.csproj",
                "CORE.TESTS",
                "tests/Core",
                "src/Core.csproj",
                "CORE"
            ]
        );

        let mut legacy = manifest.clone();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("external_owned_tests");
        assert_eq!(engineering(&legacy.to_string()).unwrap(), legacy);
        legacy["external_owned_tests"] = serde_json::json!([]);
        assert_eq!(engineering(&legacy.to_string()).unwrap(), legacy);

        for (field, value) in [
            ("path", "src/Missing.csproj"),
            ("path", "tests/Core.Tests.csproj"),
            ("assembly", "Other"),
        ] {
            let mut invalid = manifest.clone();
            invalid["external_owned_tests"][0]["owner"][field] = value.into();
            assert_eq!(
                engineering(&invalid.to_string()).unwrap_err(),
                "invalid production owner for external owned test: tests/Core.Tests.csproj"
            );
        }
        let mut invalid = manifest.clone();
        invalid["external_owned_tests"][0]["assembly"] = "Core.OtherTests".into();
        assert_eq!(
            engineering(&invalid.to_string()).unwrap_err(),
            "invalid production owner for external owned test: tests/Core.Tests.csproj"
        );
        let mut invalid = manifest.clone();
        let product = invalid["projects"].as_array_mut().unwrap().pop().unwrap();
        invalid["historical_projects"]
            .as_array_mut()
            .unwrap()
            .push(product);
        assert_eq!(
            engineering(&invalid.to_string()).unwrap_err(),
            "invalid production owner for external owned test: tests/Core.Tests.csproj"
        );
        assert_eq!(engineering(&manifest.to_string()).unwrap(), manifest);
    }

    #[test]
    fn external_owned_tests_reject_active_identity_collisions_and_invalid_rows() {
        let manifest = external_manifest();
        let external = manifest["external_owned_tests"][0].clone();
        for field in ["path", "assembly", "test_partition"] {
            let mut invalid = manifest.clone();
            let mut local = manifest["historical_projects"][0].clone();
            local["path"] = "tests/Local.csproj".into();
            local["assembly"] = "Local.Tests".into();
            local["test_partition"] = "tests/Local".into();
            local[field] = external[field].clone();
            if field == "assembly" {
                local[field] = "Core.Tests".into();
            }
            invalid["projects"].as_array_mut().unwrap().push(local);
            if field == "path" {
                invalid["historical_projects"] = serde_json::json!([]);
            }
            assert_eq!(
                engineering(&invalid.to_string()).unwrap_err(),
                "invalid or duplicate external owned test identity: tests/Core.Tests.csproj",
                "{field}"
            );
        }

        for (value, error) in [
            (Value::Null, "invalid external_owned_tests registration"),
            (
                serde_json::json!([null]),
                "invalid or duplicate external owned test identity: ",
            ),
            (
                serde_json::json!([external, external]),
                "invalid or duplicate external owned test identity: tests/Core.Tests.csproj",
            ),
        ] {
            let mut invalid = manifest.clone();
            invalid["external_owned_tests"] = value;
            assert_eq!(engineering(&invalid.to_string()).unwrap_err(), error);
        }

        let mut invalid = manifest.clone();
        invalid["external_owned_tests"][0]["owner"] = Value::Null;
        assert_eq!(
            engineering(&invalid.to_string()).unwrap_err(),
            "invalid production owner for external owned test: tests/Core.Tests.csproj"
        );
        invalid["external_owned_tests"][0]["owner"] =
            serde_json::json!(["src/Core.csproj", "Core"]);
        assert!(
            engineering(&invalid.to_string())
                .unwrap_err()
                .contains("expected a JSON object")
        );
        invalid["external_owned_tests"] = serde_json::json!([[
            "tests/Core.Tests.csproj", "CORE.TESTS", "tests/Core", {"path": "src/Core.csproj", "assembly": "Core"}
        ]]);
        assert!(
            engineering(&invalid.to_string())
                .unwrap_err()
                .contains("expected a JSON object")
        );

        let text = manifest.to_string();
        for (invalid, diagnostic) in [
            (
                text.replace("\"CORE.TESTS\"", "\"CORE.TESTS\",\"unexpected\":null"),
                "unknown field `unexpected`",
            ),
            (
                text.replace("\"CORE.TESTS\"", "\"CORE.TESTS\",\"assembly\":\"Other\""),
                "duplicate field `assembly`",
            ),
            (
                text.replace("\"assembly\":\"CORE.TESTS\",", ""),
                "missing field `assembly`",
            ),
        ] {
            let error = engineering(&invalid).unwrap_err();
            assert!(error.contains(diagnostic), "{error}");
        }
    }

    #[test]
    fn assembly_identity_uses_ordinal_case_without_expansion() {
        assert_eq!(assembly_identity("ᾀ.Core.é"), assembly_identity("ᾈ.core.É"));
        for (left, right) in [("ſ", "S"), ("ı", "I"), ("ß", "SS"), ("K", "K")] {
            assert_ne!(assembly_identity(left), assembly_identity(right));
        }
    }
}
