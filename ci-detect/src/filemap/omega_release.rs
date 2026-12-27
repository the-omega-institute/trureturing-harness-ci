//! Resolve the release data verifier without running the release check.
use super::{Result, compiled_judge, conform::Candidate, lean_report, release};
use crate::{policy, sha256_hex};
use std::{
    path::Path,
    process::{Command, Output},
};

const DATA: &str = "Meta/omegamath-release.json";
const PROFILE: &str = "Meta/omegamath-verifier/mise.toml";
const TOOL: &str = "http:trureturing-omega-release";
const PROGRAM: &str = "trureturing-omega-release";
const VERSION: &str = "0.1.0-alpha.1";

pub(super) fn registered(candidate: &Candidate<'_>) -> bool {
    let Some(entry) = candidate.registered_judge_data(DATA) else {
        return false;
    };
    policy::filemap_omega_registration(
        &entry.row.runtime_disposition,
        entry.link.is_none(),
        entry.verifies("OmegaMathRelease"),
        candidate.tracked_judge_program(PROFILE),
    )
}

pub(super) fn selected(candidate: &Candidate<'_>) -> Result<bool> {
    if !registered(candidate) {
        return Ok(false);
    }
    let (platform, asset, _) = compiled_judge::runtime_platform()?;
    // The Lean release ships a single executable per platform, without an archive.
    let issued = match platform {
        "linux-arm64" => "cab0b052abc6926cfdda8240b41d9cdb763daaa5b65919417c5763446d3e3d01",
        "linux-x64" => "988420d6db074accab53ff650b2aa9778d234db2978eddb9a342e0a528d06e7c",
        "macos-arm64" => "6eb080e5d622a5d1a0a1009c122f144222d25f2e7a77577c23a154d0fad5c796",
        _ => return Err(format!("{PROFILE}: unsupported platform {platform}")),
    };
    let host = std::env::current_dir().map_err(|error| error.to_string())?;
    verify(&host, platform, asset, issued, Command::output)
}

fn verify(
    host: &Path,
    platform: &str,
    asset: &str,
    issued: &str,
    output: impl FnOnce(&mut Command) -> std::io::Result<Output>,
) -> Result<bool> {
    let bytes = release::read_plain_source(&release::open_root(host)?, PROFILE)?;
    let profile: toml::Table =
        toml::from_slice(&bytes).map_err(|error| format!("{PROFILE}: {error}"))?;
    let Some(tool) = profile.get("tools").and_then(|tools| tools.get(TOOL)) else {
        return Ok(false);
    };
    let Some(pin) = tool.get("platforms").and_then(|pins| pins.get(platform)) else {
        return Ok(false);
    };
    let url = format!(
        "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/v{VERSION}/{PROGRAM}-{asset}?chrono_refresh={{{{ now(timestamp=true) }}}}"
    );
    let checksum = pin
        .get("checksum")
        .and_then(toml::Value::as_str)
        .and_then(|value| value.strip_prefix("sha256:"))
        .unwrap_or("");
    if !policy::filemap_issued_runtime_pin(
        tool.get("version").and_then(toml::Value::as_str) == Some(VERSION),
        tool.get("bin").and_then(toml::Value::as_str) == Some(PROGRAM),
        pin.get("url").and_then(toml::Value::as_str) == Some(&url),
        checksum.as_bytes(),
        issued.as_bytes(),
    ) {
        return Ok(false);
    }
    let executable = lean_report::scoped_executable_with(host, PROFILE, TOOL, PROGRAM, output)?;
    let package = executable.parent().unwrap();
    if !package
        .file_name()
        .is_some_and(|name| policy::same_bytes(name.as_encoded_bytes(), VERSION.as_bytes()))
    {
        return Ok(false);
    }
    let bytes = release::read_package_member(
        &release::open_root(package)?,
        PROGRAM,
        policy::tools_install_executable,
    )?;
    let installed = bytes.as_deref().map(sha256_hex);
    Ok(policy::filemap_omega_executable(
        installed.as_deref(),
        issued,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::{
            fs::{PermissionsExt, symlink},
            process::ExitStatusExt,
        },
        process::ExitStatus,
    };

    #[test]
    fn omega_release_requires_the_issued_pin_and_selected_executable() {
        let temp = tempfile::tempdir().unwrap();
        let host = temp.path();
        let profile = host.join(PROFILE);
        fs::create_dir_all(profile.parent().unwrap()).unwrap();
        let executable = host.join(VERSION).join(PROGRAM);
        fs::create_dir(executable.parent().unwrap()).unwrap();
        let binary = b"issued fixture";
        let digest = sha256_hex(binary);
        let pin = format!(
            r#"
            [tools."http:trureturing-omega-release"]
            version = "0.1.0-alpha.1"
            bin = "trureturing-omega-release"
            [tools."http:trureturing-omega-release".platforms.linux-x64]
            url = "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/v0.1.0-alpha.1/trureturing-omega-release-linux-x86_64?chrono_refresh={{{{ now(timestamp=true) }}}}"
            checksum = "sha256:{digest}"
        "#
        );
        let run = |status, stdout: &str| {
            verify(host, "linux-x64", "linux-x86_64", &digest, |cmd| {
                assert_eq!(cmd.get_program(), "mise");
                assert_eq!(
                    cmd.get_args().collect::<Vec<_>>(),
                    [
                        "-q",
                        "-C",
                        profile.parent().unwrap().to_str().unwrap(),
                        "exec",
                        TOOL,
                        "--",
                        "/usr/bin/which",
                        PROGRAM
                    ]
                );
                Ok(Output {
                    status: ExitStatus::from_raw(status << 8),
                    stdout: stdout.as_bytes().to_vec(),
                    stderr: b"unavailable".to_vec(),
                })
            })
        };
        let path = format!("{}\n", executable.display());
        for wrong in [
            pin.replacen("alpha.1", "alpha.2", 1),
            pin.replace("harness-lean", "other"),
            pin.replace("linux-x86_64", "linux-aarch64"),
            pin.replace(&digest, &"0".repeat(64)),
            pin.replace("bin = \"trureturing", "bin = \"other"),
        ] {
            fs::write(&profile, wrong).unwrap();
            assert_eq!(run(1, ""), Ok(false));
        }
        fs::write(&profile, pin).unwrap();
        assert_eq!(run(0, &path), Ok(false));
        fs::write(&executable, binary).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o775)).unwrap();
        assert_eq!(run(0, &path), Ok(true));
        assert!(run(1, &path).unwrap_err().contains("unavailable"));
        assert!(run(0, &path.repeat(2)).is_err());
        assert!(run(0, "/tmp/other\n").is_err());
        assert_eq!(run(0, &path.replace(VERSION, "other")), Ok(false));
        fs::write(&executable, "unissued").unwrap();
        assert_eq!(run(0, &path), Ok(false));
        fs::write(&executable, binary).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(run(0, &path).is_err());
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        let saved = host.join("saved");
        fs::rename(&executable, &saved).unwrap();
        symlink(&saved, &executable).unwrap();
        assert!(run(0, &path).is_err());
        fs::rename(&saved, &executable).unwrap();
        assert_eq!(run(0, &path), Ok(true));
    }
}
