use super::{Result, admission::Observation, conform::Candidate, facts};
use std::{env, path::Path, process::Command};

pub(super) const DECLARATION: &str = "Meta/headroom-input.json";
const HISTORICAL_COUNTS: &str = "Meta/headroom-input.json.gz";
const COUNTS: &str = "Meta/headroom-input.rows.json";
const PROFILE: &str = "Meta/tool-source-headroom/mise.toml";
pub(super) const READER: &str = "trureturing-tool-headroom";

pub(super) fn observe(candidate: &Candidate<'_>) -> Result<(Option<&'static str>, Observation)> {
    let registered = |path| {
        candidate.registered_judge_data(path).is_some_and(|entry| {
            entry.row.runtime_disposition == "committed-source"
                && entry.link.is_none()
                && entry.verifies(READER)
        })
    };
    if !registered(DECLARATION) || !candidate.tracked_judge_program(PROFILE) {
        return Ok((None, Observation::Absent));
    }
    let declaration: serde_json::Value = match serde_json::from_str(&facts::read_text(DECLARATION)?)
    {
        Ok(value) => value,
        Err(error) => {
            return Ok((
                None,
                Observation::Rejected(format!("{DECLARATION}: {error}")),
            ));
        }
    };
    let counts = match declaration.get("path").and_then(|path| path.as_str()) {
        Some(COUNTS) => COUNTS,
        Some(HISTORICAL_COUNTS) => HISTORICAL_COUNTS,
        _ => {
            return Ok((
                None,
                Observation::Rejected(
                    "capacity declaration must select a registered census".into(),
                ),
            ));
        }
    };
    if !registered(counts) {
        return Ok((None, Observation::Absent));
    }
    let profile: toml::Table = toml::from_str(&facts::read_text(PROFILE)?)
        .map_err(|error| format!("{PROFILE}: {error}"))?;
    if !profile
        .get("tools")
        .and_then(|tools| tools.get("http:trureturing-tool-headroom"))
        .and_then(|tool| tool.get("version"))
        .and_then(toml::Value::as_str)
        .is_some_and(|version| !version.is_empty())
    {
        return Ok((None, Observation::Absent));
    }
    let root = env::current_dir().map_err(|error| error.to_string())?;
    Ok((Some(counts), verify_revision(&root, counts)?))
}

fn verify_revision(repository: &Path, counts: &str) -> Result<Observation> {
    let clean = Command::new("git")
        .current_dir(repository)
        .args([
            "diff",
            "--quiet",
            "--no-ext-diff",
            "HEAD",
            "--",
            DECLARATION,
            counts,
            PROFILE,
            "Meta/tools-release.json",
        ])
        .status()
        .map_err(|error| error.to_string())?;
    if !clean.success() {
        return Ok(Observation::Rejected(
            "capacity inputs and tool profile must match the selected revision".into(),
        ));
    }
    let output = Command::new("mise")
        .current_dir(repository)
        .args([
            "-C",
            "Meta/tool-source-headroom",
            "exec",
            "http:trureturing-tool-headroom",
            "--",
            "/usr/bin/env",
            "-C",
        ])
        .arg(repository)
        .args([READER, "HEAD", "0"])
        .env("MISE_ACTIVATE_AGGRESSIVE", "1")
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Ok(Observation::Rejected(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let report = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
    if !report.starts_with("rev=HEAD  行数硬线=")
        || !report
            .lines()
            .any(|line| line == "--- 目录(按余量升序) ---")
    {
        return Ok(Observation::Rejected(
            "capacity reader returned an invalid survey".into(),
        ));
    }
    Ok(Observation::Verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_verified_capacity_material_has_the_reader_role() {
        for path in [
            DECLARATION,
            COUNTS,
            HISTORICAL_COUNTS,
            "Meta/unrelated.json",
        ] {
            for name in [READER, "reader"] {
                for verified_census in ["", COUNTS, HISTORICAL_COUNTS, "Meta/unrelated.json"] {
                    let result = crate::policy::filemap_headroom_roles(verified_census, path, name);
                    let wanted = matches!(verified_census, COUNTS | HISTORICAL_COUNTS)
                        && (path == DECLARATION || path == verified_census)
                        && name == READER;
                    assert_eq!(result.consumer, wanted);
                    assert_eq!(result.data_verifier, wanted);
                }
            }
        }
    }

    #[test]
    #[ignore = "runs the public native tool from the release integration job"]
    fn released_reader_accepts_its_projection_and_rejects_a_bad_digest() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(output.status.success(), "{:?}", output);
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        let commit = |msg: &str| {
            git(&["add", "-A"]);
            git(&[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@invalid",
                "commit",
                "-qm",
                msg,
            ]);
        };
        git(&["init", "--quiet"]);
        let rule = root.join("tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs");
        fs::create_dir_all(rule.parent().unwrap()).unwrap();
        fs::write(rule,"class Limits { const int ArtifactHardLineLimit = 1000; const int DirectoryFileLimit = 96; }\n").unwrap();
        fs::create_dir_all(root.join("Meta/tool-source-headroom")).unwrap();
        fs::write(
            root.join(PROFILE),
            include_bytes!("../../tests/fixtures/tool-headroom/mise.toml"),
        )
        .unwrap();
        fs::write(root.join("LICENSE"), "capacity-reader fixture\n").unwrap();
        commit("A tracked Tools source");
        let rev = git(&["rev-parse", "HEAD"]);
        let trust = Command::new("mise")
            .args(["trust", "Meta/tool-source-headroom/mise.toml"])
            .current_dir(root)
            .output()
            .unwrap();
        assert!(trust.status.success(), "{:?}", trust);
        let exported = Command::new("mise")
            .current_dir(root)
            .args([
                "-C",
                "Meta/tool-source-headroom",
                "exec",
                "http:trureturing-tool-headroom",
                "--",
                "/usr/bin/env",
                "-C",
            ])
            .arg(root)
            .args([READER, "export", "--source", &rev, "--output-dir", "Meta"])
            .output()
            .unwrap();
        assert!(exported.status.success(), "{:?}", exported);
        fs::remove_dir_all(root.join("tools")).unwrap();
        commit("Use only the committed capacity data");
        assert!(matches!(
            verify_revision(root, COUNTS).unwrap(),
            Observation::Verified
        ));
        fs::write(root.join(COUNTS), "corrupt").unwrap();
        assert!(matches!(
            verify_revision(root, COUNTS).unwrap(),
            Observation::Rejected(_)
        ));
        commit("Commit data with the wrong digest");
        assert!(matches!(
            verify_revision(root, COUNTS).unwrap(),
            Observation::Rejected(_)
        ));
    }
}
