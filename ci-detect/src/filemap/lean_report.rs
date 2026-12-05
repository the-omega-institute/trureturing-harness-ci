use super::{
    Result, compiled_judge,
    entry::{Entry, Kind, Plane},
    facts, release,
};
use crate::policy;
use std::{
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::{Command, Output},
};

pub(super) const MANIFEST: &str = "lean-report-inputs.json";
pub(super) const VERIFIER: &str = "LeanReportSelection";
pub(super) const SOURCE: &str = "tools/scripts/report/lean-report-selection.py";
pub(super) const WORKSPACE_PROFILE: &str = "Meta/scoped-report-workspace/mise.toml";
const VALIDATOR_DIGEST: &str = "filemap_validate_inputs_sha256_";
const RUNTIME: &str = "trureturing-compiled-judge-runtime";
const PROVIDER: &str = "TRURETURING_FILEMAP_LEAN_REPORT_PACKAGE";
const PIN: &str = ".config/mise/conf.d/lean-inspector.toml";
const TOOL: &str = "http:trureturing-lean-report";
const LAUNCHER: &str = "tools/lean-inspector/trureturing-lean-report";
const PUBLICATION: &str = "tools/lean-inspector/publication.py";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Observation {
    Unselected,
    Valid,
    Rejected(String),
}

pub(super) fn verifier_role(observed: bool, entry: &Entry, verifier: &str) -> bool {
    policy::filemap_lean_report_verifier(
        observed,
        entry.kind == Kind::Data && entry.plane == Plane::Judge,
        entry.row.runtime_disposition == "committed-source",
        entry.consumers.iter().any(|name| name == "lean-inspector"),
        entry.pattern(),
        verifier,
    )
}

fn selected_pin(bytes: &[u8]) -> Result<bool> {
    let text = std::str::from_utf8(bytes).map_err(|error| format!("{PIN}: {error}"))?;
    let pins: toml::Table = text.parse().map_err(|error| format!("{PIN}: {error}"))?;
    let Some(tool) = pins.get("tools").and_then(|tools| tools.get(TOOL)) else {
        return Ok(false);
    };
    // Mise installs the host's selected transport. The three published source
    // files below authenticate the actual program that FILEMAP will run.
    if tool.get("version").and_then(toml::Value::as_str) != Some("0.1.0-alpha.1")
        || tool.get("bin_path").and_then(toml::Value::as_str) != Some("tools/lean-inspector")
        || tool
            .get("strip_components")
            .and_then(toml::Value::as_integer)
            != Some(1)
    {
        return Err(format!(
            "{PIN}: expected the selected Lean Inspector alpha.1 package for {TOOL}"
        ));
    }
    Ok(true)
}

fn verified_reader(package: &Path) -> Result<Vec<u8>> {
    if !package.is_absolute() {
        return Err("expected an absolute package directory".into());
    }
    let root = release::open_root(package)?;
    // The published launcher imports publication.py, which loads SOURCE relative to itself.
    release::verified_package_member(
        &root,
        LAUNCHER,
        Some(0o755),
        "4ce6254ad9f670fa8a9cc606ec513a669526f7ee05eadf5bdea88e03966453ff",
    )?;
    release::verified_package_member(
        &root,
        PUBLICATION,
        Some(0o644),
        "502b547d3b7d359b80d907c5feeb6897b2367b15f2105050bd83c1ea0f9cbc67",
    )?;
    release::verified_package_member(
        &root,
        SOURCE,
        Some(0o644),
        "a5bc4643b993c14ca4b29adbec86d3d6e960558fc4ce55f2079bd75f6e700c12",
    )
}

fn validation_command(host: &Path, reader: &[u8]) -> Command {
    // Execute the authenticated bytes directly. The reader needs no __file__.
    let mut command = Command::new("/usr/bin/python3");
    command
        .env_clear()
        .args(["-I", "-S", "-B", "-c"])
        .arg(OsStr::from_bytes(reader))
        .args(["validate", "--repository"])
        .arg(host);
    command
}

fn validation_result(output: &Output) -> Result<Observation> {
    let stderr = std::str::from_utf8(&output.stderr).ok();
    if output.stdout.is_empty() {
        if output.status.success() && output.stderr.is_empty() {
            return Ok(Observation::Valid);
        }
        if output.status.code() == Some(2)
            && let Some(reason) = stderr
                .and_then(|text| text.strip_prefix("lean-report-selection: lean-report-inputs.json: "))
                .and_then(|text| text.strip_suffix('\n'))
            && let Some((location, detail)) = reason.split_once(": ")
            && !location.is_empty()
            && !detail.is_empty()
            && !reason.contains(['\r', '\n'])
            // The reader also wraps declaration I/O and traversal errors with the manifest name.
            && !(location == "declaration" && detail.starts_with("[Errno "))
            && !detail.contains(": registered source traversal failed: ")
        {
            return Ok(Observation::Rejected(reason.into()));
        }
    }
    Err(format!(
        "selection reader validate returned unexpected output ({}): stdout {:?}, stderr {:?}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

fn observe_sources(
    host: &Path,
    aggregate: bool,
    reference: Option<&OsStr>,
    registered: bool,
) -> Result<Observation> {
    if reference.is_none() && !registered {
        return Ok(Observation::Unselected);
    }
    let aggregate = aggregate || facts::entry_exists(&host.join(release::PIN))?;
    let live = !aggregate && facts::entry_exists(&host.join(SOURCE))?;
    if !policy::filemap_package_source_selected(aggregate, live) {
        return Ok(Observation::Unselected);
    }
    if registered && let Some(observation) = workspace_validation(host)? {
        return Ok(observation);
    }
    let Some(reference) = reference else {
        return Ok(Observation::Unselected);
    };
    observe_inspector(host, reference).map_err(|error| format!("{PROVIDER}: {error}"))
}

fn observe_inspector(host: &Path, reference: &OsStr) -> Result<Observation> {
    let root = release::open_root(host)?;
    let Some(pin) = release::read_package_file(&root, PIN, None)? else {
        return Ok(Observation::Unselected);
    };
    if !selected_pin(&pin)? {
        return Ok(Observation::Unselected);
    }
    let reader = verified_reader(Path::new(reference))?;
    let output = validation_command(host, &reader)
        .output()
        .map_err(|error| format!("selection reader validate: {error}"))?;
    validation_result(&output)
}

/// The host records the native file digest next to its pinned transport.
fn validator_digest<'a>(pins: &'a toml::Table, platform: &str) -> Result<Option<&'a str>> {
    let Some(vars) = pins.get("vars").and_then(toml::Value::as_table) else {
        return Ok(None);
    };
    if !vars.keys().any(|key| key.starts_with(VALIDATOR_DIGEST)) {
        return Ok(None);
    }
    let key = format!("{VALIDATOR_DIGEST}{}", platform.replace('-', "_"));
    let digest = vars.get(&key).and_then(toml::Value::as_str).unwrap_or("");
    if !policy::tools_release_digest(digest.as_bytes()) {
        return Err(format!("{WORKSPACE_PROFILE}: expected a SHA-256 for {key}"));
    }
    Ok(Some(digest))
}

pub(super) fn workspace_profile(host: &Path) -> Result<toml::Table> {
    let root = release::open_root(host)?;
    let bytes = release::read_package_file(&root, WORKSPACE_PROFILE, None)?
        .ok_or_else(|| format!("missing {WORKSPACE_PROFILE}"))?;
    std::str::from_utf8(&bytes)
        .map_err(|error| format!("{WORKSPACE_PROFILE}: {error}"))?
        .parse()
        .map_err(|error| format!("{WORKSPACE_PROFILE}: {error}"))
}

pub(super) fn workspace_validator(
    host: &Path,
    pins: &toml::Table,
) -> Result<Option<std::path::PathBuf>> {
    let (platform, asset, _) = compiled_judge::runtime_platform()?;
    let Some(digest) = validator_digest(pins, platform)? else {
        return Ok(None);
    };
    let tool = pins
        .get("tools")
        .and_then(|tools| tools.get("http:trureturing-compiled-judge-runtime"))
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("missing runtime in {WORKSPACE_PROFILE}"))?;
    compiled_judge::verify_runtime_pin(tool, platform, asset)?;
    let executable = scoped_executable(
        host,
        WORKSPACE_PROFILE,
        "http:trureturing-compiled-judge-runtime",
        RUNTIME,
    )?;
    let package = release::open_root(executable.parent().unwrap())?;
    release::verified_package_member(&package, RUNTIME, Some(0o755), digest)?;
    Ok(Some(executable))
}

pub(super) fn scoped_executable(
    host: &Path,
    profile_path: &str,
    tool: &str,
    program: &str,
) -> Result<std::path::PathBuf> {
    let profile = host.join(profile_path);
    let output = Command::new("mise")
        .env("MISE_OVERRIDE_CONFIG_FILENAMES", "mise.toml")
        .env("MISE_CEILING_PATHS", host.join("Meta"))
        .env("MISE_ACTIVATE_AGGRESSIVE", "1")
        .arg("-q")
        .arg("-C")
        .arg(profile.parent().unwrap())
        .args(["exec", tool, "--", "/usr/bin/which", program])
        .output()
        .map_err(|error| format!("{profile_path}: {error}"))?;
    facts::decode_output(profile_path, &output, |bytes| {
        let line = bytes
            .strip_suffix(b"\n")
            .filter(|line| !line.contains(&b'\n'))
            .ok_or_else(|| format!("expected one path for {program}"))?;
        let path = Path::new(OsStr::from_bytes(line));
        if !path.is_absolute() || path.file_name() != Some(OsStr::new(program)) {
            return Err(format!("expected an absolute path to {program}"));
        }
        Ok(path.to_owned())
    })
}

fn workspace_validation(host: &Path) -> Result<Option<Observation>> {
    let pins = workspace_profile(host)?;
    let Some(executable) = workspace_validator(host, &pins)? else {
        return Ok(None);
    };
    let output = Command::new(executable)
        .arg("--host-root")
        .arg(host)
        .arg("validate-inputs")
        .output()
        .map_err(|error| format!("{RUNTIME} validate-inputs: {error}"))?;
    validation_result(&output).map(Some)
}

pub(super) fn observe(aggregate: bool, registered: bool) -> Result<Observation> {
    let reference = std::env::var_os(PROVIDER);
    let host = std::env::current_dir().map_err(|error| error.to_string())?;
    observe_sources(&host, aggregate, reference.as_deref(), registered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256_hex;
    use std::os::unix::fs::PermissionsExt;
    use std::{
        fs::{self, Permissions},
        os::unix::{fs::symlink, process::ExitStatusExt},
        process::ExitStatus,
    };

    fn pin() -> String {
        format!(
            r#"[tools."{TOOL}"]
version = "0.1.0-alpha.1"
strip_components = 1
bin_path = "tools/lean-inspector"
"#
        )
    }

    #[test]
    fn requires_the_selected_inspector_version_and_layout() {
        let pin = pin();
        assert!(selected_pin(pin.as_bytes()).unwrap());
        assert!(selected_pin(format!("{pin}extra = true\n").as_bytes()).unwrap());
        assert!(!selected_pin(pin.replace(TOOL, "http:other").as_bytes()).unwrap());
        for bad in [
            pin.replace("0.1.0-alpha.1", "latest"),
            pin.replace("strip_components = 1", "strip_components = 0"),
            pin.replace("tools/lean-inspector", "bin"),
        ] {
            assert!(selected_pin(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn aggregate_live_and_missing_pin_take_precedence_over_a_broken_package() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let observe =
            |aggregate| observe_sources(root, aggregate, Some(OsStr::new("relative")), false);
        let pin_path = root.join(PIN);
        assert_eq!(observe(false).unwrap(), Observation::Unselected);
        fs::create_dir_all(pin_path.parent().unwrap()).unwrap();
        fs::write(&pin_path, pin()).unwrap();
        assert_eq!(
            observe_sources(root, false, None, false).unwrap(),
            Observation::Unselected
        );
        assert_eq!(observe(true).unwrap(), Observation::Unselected);
        assert!(
            observe(false)
                .unwrap_err()
                .contains("absolute package directory")
        );
        assert!(
            observe_sources(root, false, Some(root.as_os_str()), false)
                .unwrap_err()
                .contains(LAUNCHER)
        );

        let live = root.join(SOURCE);
        fs::create_dir_all(live.parent().unwrap()).unwrap();
        symlink("missing", &live).unwrap();
        assert_eq!(observe(false).unwrap(), Observation::Unselected);
        fs::remove_file(live).unwrap();
        let aggregate = root.join(release::PIN);
        fs::create_dir(aggregate.parent().unwrap()).unwrap();
        fs::write(aggregate, b"existing aggregate pin").unwrap();
        assert_eq!(observe(false).unwrap(), Observation::Unselected);
    }

    #[test]
    fn report_workspace_uses_the_pinned_native_digest_for_this_platform() {
        let pins: toml::Table = "[vars]\nunrelated = 'value'".parse().unwrap();
        assert_eq!(validator_digest(&pins, "linux-arm64").unwrap(), None);
        let digest = "ab".repeat(32);
        let pins: toml::Table = format!("[vars]\n{VALIDATOR_DIGEST}linux_arm64 = '{digest}'")
            .parse()
            .unwrap();
        assert_eq!(
            validator_digest(&pins, "linux-arm64").unwrap(),
            Some(digest.as_str())
        );
        assert!(validator_digest(&pins, "macos-arm64").is_err());
        let malformed: toml::Table = format!("[vars]\n{VALIDATOR_DIGEST}linux_arm64 = 'changed'")
            .parse()
            .unwrap();
        assert!(validator_digest(&malformed, "linux-arm64").is_err());
    }

    #[test]
    fn reads_only_regular_package_members_at_the_expected_mode_and_digest() {
        let directory = tempfile::tempdir().unwrap();
        let root = release::open_root(directory.path()).unwrap();
        let file = directory.path().join(SOURCE);
        let data = b"verified reader bytes";
        let digest = sha256_hex(data);
        let read = || release::verified_package_member(&root, SOURCE, Some(0o644), &digest);
        assert!(read().is_err());
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, data).unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o755)).unwrap();
        assert!(read().unwrap_err().contains("published mode"));
        fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
        assert_eq!(read().unwrap(), data);
        fs::write(&file, b"changed").unwrap();
        assert!(read().unwrap_err().contains("SHA-256"));
        let original = directory.path().join("other");
        fs::rename(&file, &original).unwrap();
        fs::write(&original, data).unwrap();
        symlink(original, &file).unwrap();
        assert!(read().is_err());
    }

    #[test]
    fn invokes_isolated_python_with_the_observed_bytes_and_repository() {
        let command = validation_command(Path::new("/work tree"), b"# verified reader");
        assert_eq!(command.get_program(), "/usr/bin/python3");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "-I",
                "-S",
                "-B",
                "-c",
                "# verified reader",
                "validate",
                "--repository",
                "/work tree"
            ],
        );
    }

    #[test]
    fn validation_keeps_named_data_rejection_and_process_failures_distinct() {
        let response = |status, stdout: &[u8], stderr: &[u8]| Output {
            status: ExitStatus::from_raw(status),
            stdout: stdout.to_vec(),
            stderr: stderr.to_vec(),
        };
        let reason = "config_inputs: tools/lean-inspector-interface/**/*.lean: required registration has no files after exclusions";
        let named = format!("lean-report-selection: {MANIFEST}: {reason}\n");
        let named = named.as_bytes();
        assert_eq!(
            validation_result(&response(0, b"", b"")).unwrap(),
            Observation::Valid,
        );
        assert_eq!(
            validation_result(&response(2 << 8, b"", named)).unwrap(),
            Observation::Rejected(reason.into()),
        );
        for output in [
            response(0, b"", named),
            response(0, b"unexpected", b""),
            response(2 << 8, b"unexpected", named),
            response(1 << 8, b"", named),
            response(9, b"", named),
            response(2 << 8, b"", b"lean-report-selection: [Errno 13] Permission denied\n"),
            response(2 << 8, b"", b"lean-report-selection: lean-report-inputs.json: declaration: [Errno 13] Permission denied\n"),
            response(2 << 8, b"", b"lean-report-selection: lean-report-inputs.json: config_inputs: x: registered source traversal failed: Permission denied\n"),
            response(2 << 8, b"", b"lean-report-selection: lean-report-inputs.json: malformed\n"),
        ] {
            assert!(validation_result(&output).is_err(), "{output:?}");
        }
    }
}
