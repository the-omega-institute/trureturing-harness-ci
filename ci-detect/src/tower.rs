// Schema shared with selftest_governance_policy at 13ecd64 (#463).
// SL-019 only checks the structure. Architecture findings belong to selftest.
pub(crate) mod yaml;
use std::collections::BTreeMap;
use yaml::Value;

type Mapping = BTreeMap<String, Value>;

fn mapping<'a>(value: &'a Value, label: &str, keys: &[&str]) -> Result<&'a Mapping, String> {
    let Value::Map(map) = value else {
        return Err(format!("tower {label} must be a mapping"));
    };
    let present: Vec<_> = keys.iter().map(|key| map.contains_key(*key)).collect();
    if !crate::policy::tower_keys(map.len(), &present) {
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

pub fn validate(text: &str) -> Result<(), String> {
    let document = yaml::parse(text)?;
    let root = mapping(
        &document,
        "root",
        &["schema_version", "components", "bootstrap"],
    )?;
    integer(root, "schema_version", "root")?;
    for (i, component) in sequence(root, "components", "root")?.iter().enumerate() {
        let label = format!("components[{i}]");
        let map = mapping(
            component,
            &label,
            &["id", "kind", "members", "judged_by", "verification"],
        )?;
        string(map, "id", &label)?;
        string(map, "kind", &label)?;
        strings(map, "members", &label)?;
        strings(map, "judged_by", &label)?;
        string(map, "verification", &label)?;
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate;

    const INPUT: &str = "schema_version: 1
components:
  - id: csharp-architecture
    kind: test
    members: []
    judged_by: []
    verification: pending
bootstrap:
  id: root
  judge: review
  reason: |
    external
  commit: abc
  pull_request: 12
  verification: pending
";

    #[test]
    fn accepts_structure_without_selftest_governance() {
        assert_eq!(validate(INPUT), Ok(()));
    }

    #[test]
    fn rejects_noncanonical_keys_and_wrong_field_types_in_order() {
        for (from, to, message) in [
            ("bootstrap:", "other:", "tower root keys are not canonical"),
            (
                "    kind: test\n",
                "",
                "tower components[0] keys are not canonical",
            ),
            (
                "  id: root",
                "  extra: 3\n  id: root",
                "tower bootstrap keys are not canonical",
            ),
            (
                "  id: root",
                "  id: root\n  id: second",
                "duplicate key 'id' on line 10",
            ),
            (
                "    members: []",
                "    members:\n      - 1",
                "tower components[0].members[0] must be a string",
            ),
            (
                "pull_request: 12",
                "pull_request: 2147483648",
                "tower bootstrap.pull_request must be an integer",
            ),
            (
                "schema_version: 1",
                "schema_version: -1",
                "tower root.schema_version must be an integer",
            ),
        ] {
            assert_eq!(validate(&INPUT.replace(from, to)).unwrap_err(), message);
        }
    }
}
