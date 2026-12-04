use super::{Result, dependencies, facts};
use std::{
    io::{Seek, SeekFrom},
    process::{Command, Stdio},
};

pub(super) const BINDING: &str = "Meta/ReportProducers/source-rule-build-inputs.json";
pub(super) const PROFILE: &str = "Meta/current-admission/mise.toml";
pub(super) const CONSUMER: &str = "ProtectedSourceRuleBuildInputs";
pub(super) const VERIFIER: &str = "trureturing-admission";

pub(super) enum Observation {
    Absent,
    Rejected(String),
    Verified,
}

pub(super) fn pinned() -> Result<bool> {
    let pins: toml::Table = toml::from_str(&facts::read_text(PROFILE)?)
        .map_err(|error| format!("{PROFILE}: {error}"))?;
    Ok(pins
        .get("tools")
        .and_then(|tools| tools.get("http:trureturing-admission"))
        .and_then(|tool| tool.get("version"))
        .and_then(toml::Value::as_str)
        .is_some_and(|version| !version.is_empty()))
}

/// Query only this binding's three actual registration inputs. The full protected
/// source gate selects the complete rule build inputs for its own snapshot.
pub(super) fn observe() -> Result<Observation> {
    if !pinned()? {
        return Ok(Observation::Absent);
    }
    let files = [dependencies::ENGINEERING, BINDING, PROFILE];
    let request = serde_json::json!({
        "inputs": [],
        "paths": files,
        "retirement": { "binding": facts::read_text(BINDING)?, "inventoried": files }
    });
    let mut input = tempfile::tempfile().map_err(|error| error.to_string())?;
    serde_json::to_writer(&mut input, &request).map_err(|error| error.to_string())?;
    input
        .seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let output = Command::new("mise")
        .args([
            "-C",
            "Meta/current-admission",
            "exec",
            "http:trureturing-admission",
            "--",
            VERIFIER,
            "rule-build-inputs",
        ])
        .stdin(Stdio::from(input))
        .output()
        .map_err(|error| format!("{VERIFIER} rule-build-inputs: {error}"))?;
    if output.status.code() == Some(1) && output.stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(message) = stderr.lines().find(|message| {
            message.starts_with("invalid protected rule build input binding")
                && message.contains(BINDING)
        }) {
            return Ok(Observation::Rejected(message.to_owned()));
        }
    }
    facts::decode_output("trureturing-admission rule-build-inputs", &output, |json| {
        let selected: Vec<String> =
            serde_json::from_slice(json).map_err(|error| error.to_string())?;
        if selected != files {
            return Err("selector did not return the three registered binding inputs".into());
        }
        Ok(Observation::Verified)
    })
}
