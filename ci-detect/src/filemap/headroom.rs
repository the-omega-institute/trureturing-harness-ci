use super::{Result, admission::Observation, conform::Candidate, facts};
use std::{env, path::Path, process::Command};

pub(super) const DECLARATION: &str = "Meta/headroom-input.json";
pub(super) const COUNTS: &str = "Meta/headroom-input.json.gz";
const PROFILE: &str = "Meta/tool-source-headroom/mise.toml";
pub(super) const READER: &str = "trureturing-tool-headroom";

pub(super) fn observe(candidate: &Candidate<'_>) -> Result<Observation> {
    let registered = [DECLARATION, COUNTS].iter().all(|path| {
        candidate.registered_judge_data(path).is_some_and(|entry| {
            entry.row.runtime_disposition == "committed-source"
                && entry.link.is_none()
                && entry.verifies(READER)
        })
    });
    if !registered || !candidate.tracked_judge_program(PROFILE) {
        return Ok(Observation::Absent);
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
        return Ok(Observation::Absent);
    }
    verify_revision(&env::current_dir().map_err(|error| error.to_string())?)
}

fn verify_revision(repository: &Path) -> Result<Observation> {
    let clean = Command::new("git")
        .current_dir(repository)
        .args([
            "diff",
            "--quiet",
            "--no-ext-diff",
            "HEAD",
            "--",
            DECLARATION,
            COUNTS,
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
        for path in [DECLARATION, COUNTS, "Meta/unrelated.json"] {
            for name in [READER, "reader"] {
                for observed in [false, true] {
                    let result = crate::policy::filemap_headroom_roles(observed, path, name);
                    let wanted = observed && matches!(path, DECLARATION | COUNTS) && name == READER;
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
            verify_revision(root).unwrap(),
            Observation::Verified
        ));
        fs::write(root.join(COUNTS), "corrupt").unwrap();
        assert!(matches!(
            verify_revision(root).unwrap(),
            Observation::Rejected(_)
        ));
        commit("Commit data with the wrong digest");
        assert!(matches!(
            verify_revision(root).unwrap(),
            Observation::Rejected(_)
        ));
    }
}
