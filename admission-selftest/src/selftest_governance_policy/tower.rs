use super::decision::tower_findings;
use super::yaml::{self, Value};
use std::collections::BTreeMap;

type Mapping = BTreeMap<String, Value>;

fn mapping<'a>(value: &'a Value, label: &str, keys: &[&str]) -> Result<&'a Mapping, String> {
    let Value::Map(map) = value else {
        return Err(format!("tower {label} must be a mapping"));
    };
    if keys.len() != map.len() || !keys.iter().all(|key| map.contains_key(*key)) {
        return Err(format!("tower {label} keys are not canonical"));
    }
    Ok(map)
}

// Key-set validation precedes each access.
fn string<'a>(map: &'a Mapping, key: &str, label: &str) -> Result<&'a str, String> {
    match &map[key] {
        Value::Text(value) => Ok(value),
        _ => Err(format!("tower {label}.{key} must be a string")),
    }
}

fn integer(map: &Mapping, key: &str, label: &str) -> Result<(), String> {
    match map[key] {
        Value::Integer => Ok(()),
        _ => Err(format!("tower {label}.{key} must be an integer")),
    }
}

fn sequence<'a>(map: &'a Mapping, key: &str, label: &str) -> Result<&'a [Value], String> {
    match &map[key] {
        Value::List(value) => Ok(value),
        _ => Err(format!("tower {label}.{key} must be a sequence")),
    }
}

fn strings<'a>(map: &'a Mapping, key: &str, label: &str) -> Result<Vec<&'a str>, String> {
    sequence(map, key, label)?
        .iter()
        .enumerate()
        .map(|(i, value)| match value {
            Value::Text(s) => Ok(s.as_str()),
            _ => Err(format!("tower {label}.{key}[{i}] must be a string")),
        })
        .collect()
}

pub(super) fn inspect(text: &str) -> Result<Vec<String>, String> {
    let document = yaml::parse(text)?;
    let root = mapping(
        &document,
        "root",
        &["schema_version", "components", "bootstrap"],
    )?;
    integer(root, "schema_version", "root")?;
    let mut count = 0;
    let mut canonical = false;
    let mut verified = false;
    for (i, component) in sequence(root, "components", "root")?.iter().enumerate() {
        let label = format!("components[{i}]");
        let map = mapping(
            component,
            &label,
            &["id", "kind", "members", "judged_by", "verification"],
        )?;
        let id = string(map, "id", &label)?;
        string(map, "kind", &label)?;
        strings(map, "members", &label)?;
        let judges = strings(map, "judged_by", &label)?;
        let status = string(map, "verification", &label)?;
        if id == "csharp-architecture" {
            count += 1;
            canonical = judges
                == [
                    "architecture-tests",
                    "banned-api-analyzers",
                    "engineering-ci",
                ];
            verified = status == "verified";
        }
    }
    let bootstrap = mapping(
        &root["bootstrap"],
        "bootstrap",
        &[
            "id",
            "judge",
            "reason",
            "commit",
            "pull_request",
            "verification",
        ],
    )?;
    for key in ["id", "judge", "reason", "commit"] {
        string(bootstrap, key, "bootstrap")?;
    }
    integer(bootstrap, "pull_request", "bootstrap")?;
    string(bootstrap, "verification", "bootstrap")?;
    let reject = tower_findings(count, canonical, verified);
    let mut findings = Vec::new();
    for (invalid, message) in [
        (
            reject.0,
            "TOWER: expected exactly one csharp-architecture component",
        ),
        (
            reject.1,
            "TOWER: csharp-architecture judged_by chain is not canonical",
        ),
        (
            reject.2,
            "TOWER: csharp-architecture verification must be verified",
        ),
    ] {
        if invalid {
            findings.push(message.to_owned());
        }
    }
    Ok(findings)
}
