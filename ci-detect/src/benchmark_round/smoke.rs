// The original driver remains the owner of historical trial execution and its cgroup schema.
// This component selects the requested paths and compares their report and consumer evidence.
use super::{CONFIGS, Result, policy, require};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

pub(super) fn check(evidence: &Path, original: bool) -> Result<()> {
    let mut rows = Vec::new();
    for entry in fs::read_dir(evidence)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "json") {
            rows.push(serde_json::from_reader(fs::File::open(path)?)?);
        }
    }
    validate(&rows, original)
}

fn field<'a>(row: &'a Value, key: &str) -> Result<&'a Value> {
    row.get(key)
        .ok_or_else(|| format!("missing benchmark sample field {key}").into())
}

fn validate(rows: &[Value], original: bool) -> Result<()> {
    let mut modes = BTreeSet::new();
    for row in rows {
        let driver = field(row, "driver")?
            .as_str()
            .ok_or("invalid smoke driver")?;
        let workers = field(row, "workers")?
            .as_u64()
            .ok_or("invalid smoke worker count")?;
        modes.insert((driver, workers));
    }
    let single = modes == BTreeSet::from([("historical", 1)]);
    let mut expected = BTreeSet::from([("historical", 1u64)]);
    expected.extend(
        CONFIGS
            .iter()
            .map(|&(name, workers)| (name, workers as u64)),
    );
    require(
        policy::smoke_paths(original, rows.len(), single, modes == expected),
        "incomplete historical smoke",
    )?;
    if original {
        return Ok(());
    }
    let first = &rows[0];
    let first_candidate = rows
        .iter()
        .find(|r| r["driver"] != "historical")
        .ok_or("missing candidate smoke")?;
    for row in rows {
        for key in [
            "consumers",
            "verdicts",
            "snapshot",
            "run",
            "integration",
            "image",
            "input_scope_hash",
            "compiled_sha256",
            "semantic_origins_sha256",
            "source_inputs_sha256",
        ] {
            require(
                field(row, key)? == field(first, key)?,
                format!("different {key} in paired smoke"),
            )?;
        }
        let outputs = field(row, "outputs")?;
        for suffix in ["", ".sha256", ".materials.zip", ".input.attestation"] {
            require(
                field(outputs, suffix)? == field(field(first, "outputs")?, suffix)?,
                format!("original/candidate report differs: {suffix}"),
            )?;
        }
        if row["driver"] != "historical" {
            require(
                outputs == field(first_candidate, "outputs")?,
                "candidate report provenance differs between drivers",
            )?;
        }
    }
    Ok(())
}
