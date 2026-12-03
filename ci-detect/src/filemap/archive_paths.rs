use super::{Result, facts};
use serde::Deserialize;
use std::{fs, io, path::Path, process::Command};

pub(super) const MANIFEST: &str = "Meta/ci-cache-paths.json";
pub(super) const VERIFIER: &str = "NativeArchivePaths";
const TOOL: &str = "trureturing-dependency-cache";
const PIN: &str = "Meta/filemap-producer/mise.toml";

pub(super) enum Observation {
    Unselected,
    Rejected(String),
    Verified,
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Layers {
    dependency: Vec<String>,
    project: Vec<String>,
}

fn verify_response(bytes: &[u8], registration: &[u8]) -> Result<()> {
    // Serde structs also accept positional arrays. The producer contract is a JSON object.
    let raw: &serde_json::value::RawValue =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if !raw.get().starts_with('{') {
        return Err("expected an object containing dependency and project paths".into());
    }
    let result: Layers = serde_json::from_str(raw.get()).map_err(|error| error.to_string())?;
    facts::ordered_paths(
        "dependency archive",
        result.dependency.iter().map(String::as_str),
    )?;
    facts::ordered_paths("project archive", result.project.iter().map(String::as_str))?;
    #[derive(Deserialize)]
    struct Registration {
        layers: Layers,
    }
    let Registration { mut layers } =
        serde_json::from_slice(registration).map_err(|error| format!("{MANIFEST}: {error}"))?;
    layers.dependency.sort();
    layers.project.sort();
    if result != layers {
        return Err(format!(
            "archive reader returned different paths from {MANIFEST}"
        ));
    }
    Ok(())
}

pub(super) fn observe() -> Result<Observation> {
    let text = match fs::read_to_string(PIN) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Observation::Unselected);
        }
        Err(error) => return Err(facts::read_error(Path::new(PIN), error)),
    };
    let pins: toml::Table = toml::from_str(&text).map_err(|error| format!("{PIN}: {error}"))?;
    if pins
        .get("tools")
        .and_then(|tools| tools.get("http:trureturing-dependency-cache"))
        .is_none()
    {
        return Ok(Observation::Unselected);
    }
    let repository = std::env::current_dir().map_err(|error| error.to_string())?;
    let output = Command::new("mise")
        .args([
            "-C",
            "Meta/filemap-producer",
            "exec",
            "http:trureturing-dependency-cache",
            "--",
            TOOL,
            "archive-paths",
            "--repository",
        ])
        .arg(repository)
        .output()
        .map_err(|error| format!("{TOOL} archive-paths: {error}"))?;
    if output.status.code() == Some(2) && output.stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(reason) = stderr
            .lines()
            .find_map(|line| line.strip_prefix("CI_INPUT_FAILED "))
            && !reason.is_empty()
            && !reason.starts_with("usage: ")
        {
            return Ok(Observation::Rejected(reason.into()));
        }
    }
    facts::decode_output(TOOL, &output, |bytes| {
        verify_response(bytes, &facts::read_bytes(MANIFEST)?)
    })?;
    Ok(Observation::Verified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_must_match_both_registered_layers_in_order() {
        let manifest = br#"{"layers":{"dependency":[".lake/packages"],"project":[".lake/build/b",".lake/build/a"]}}"#;
        let good =
            r#"{"dependency":[".lake/packages"],"project":[".lake/build/a",".lake/build/b"]}"#;
        assert!(verify_response(good.as_bytes(), manifest).is_ok());
        for bad in [
            good.replace(".lake/build/b", ".lake/build/a"),
            good.replace(".lake/build/b", ".lake/build/x"),
            good.replace("project", "other"),
            r#"[[".lake/packages"],[".lake/build/a",".lake/build/b"]]"#.into(),
            r#"{"dependency":[],"project":[]}"#.into(),
            r#"{"project":[],"project":[],"dependency":[]}"#.into(),
        ] {
            assert!(verify_response(bad.as_bytes(), manifest).is_err(), "{bad}");
        }
    }
}
