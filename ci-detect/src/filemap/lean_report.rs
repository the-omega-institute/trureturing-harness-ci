use super::{
    Result, compiled_judge,
    entry::{Entry, Kind, Plane},
    facts, release,
    workspace_package::staged_program_matches,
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
pub(super) const PIN: &str = ".config/mise/conf.d/lean-inspector.toml";
const TOOL: &str = "http:trureturing-lean-report";
const LAUNCHER: &str = "tools/lean-inspector/trureturing-lean-report";
const LAUNCHER_DIGEST: &str = "4ce6254ad9f670fa8a9cc606ec513a669526f7ee05eadf5bdea88e03966453ff";
const SUPERVISOR: &str = "tools/scripts/report/report-supervisor.sh";
const SUPERVISOR_DIGEST: &str = "d47fce2f3144531859d3a620228eb58ae4608f2aee97d49583b7102b0f9c0f01";
const SCOPED_SCRIPT: &str = "tools/scripts/report/lean-report-scoped.sh";
const INSPECTOR_SOURCE: &str = "tools/lean-inspector/scoped.py";
const SCOPED_DIGEST: &str = "0c4010a2d85324b4c9a1f47b5f954ea464c473e7ded1f4b6e6ec478bc59eaec9";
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
    if tool.get("version").and_then(toml::Value::as_str) != Some("0.1.0-alpha.1") {
        return Err(format!(
            "{PIN}: expected the selected Lean Inspector alpha.1 package for {TOOL}"
        ));
    }
    check_inspector_layout(tool)?;
    Ok(true)
}

fn check_inspector_layout(tool: &toml::Value) -> Result<()> {
    if tool.get("bin_path").and_then(toml::Value::as_str) != Some("tools/lean-inspector")
        || tool
            .get("strip_components")
            .and_then(toml::Value::as_integer)
            != Some(1)
    {
        return Err(format!(
            "{PIN}: expected the selected Lean Inspector alpha.1 package for {TOOL}"
        ));
    }
    Ok(())
}

fn verified_reader(package: &Path) -> Result<Vec<u8>> {
    if !package.is_absolute() {
        return Err("expected an absolute package directory".into());
    }
    let root = release::open_root(package)?;
    // The published launcher imports publication.py, which loads SOURCE relative to itself.
    release::verified_package_member(&root, LAUNCHER, Some(0o755), LAUNCHER_DIGEST)?;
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

/// The scoped workspace invokes its supervisor and the Inspector launcher selected by Make.
pub(super) fn reg_inspector_selected(
    registry: &super::Registry,
    rows: &[facts::WorktreeRow],
) -> Result<bool> {
    Ok(ordinary_report_packages(registry, rows)?.is_some())
}

pub(super) fn ordinary_report_packages(
    registry: &super::Registry,
    rows: &[facts::WorktreeRow],
) -> Result<Option<(std::os::fd::OwnedFd, std::os::fd::OwnedFd)>> {
    let Some(package) = std::env::var_os(PROVIDER) else {
        return Ok(None);
    };
    let host = std::env::current_dir().map_err(|e| e.to_string())?;
    let tracked = |path: &str| {
        registry.tracked_judge_program(
            path,
            rows.iter()
                .find(|row| row.path == path && row.effective_mode.is_some()),
        )
    };
    if !tracked(PIN)
        || !tracked(WORKSPACE_PROFILE)
        || facts::entry_exists(&host.join(release::PIN))?
        || std::env::var_os("STRATALINT_REPORT_FACT_SELECTION")
            .is_some_and(|s| !s.as_os_str().as_bytes().trim_ascii().is_empty())
    {
        return Ok(None);
    }
    if !workspace_report_sources(&host, registry, &facts::indexed_tools_paths(&host, rows)?)? {
        return Ok(None);
    }
    let host_dir = release::open_root(&host)?;
    let Some(pin) = release::read_package_file(&host_dir, PIN, None)? else {
        return Ok(None);
    };
    if !pinned_reg_inspector(&pin)? {
        return Ok(None);
    }
    let pins = workspace_profile(&host)?;
    let (platform, _, _) = compiled_judge::runtime_platform()?;
    let digest = validator_digest(&pins, platform)?;
    if !dispatches_to_installed_inspector(
        platform,
        digest,
        std::env::var_os("STRATALINT_SCOPED_REPORT_DRIVER").is_some(),
    ) {
        return Ok(None);
    }
    let Some(workspace) = workspace_validator(&host, &pins)? else {
        return Ok(None);
    };
    let workspace_root = release::open_root(workspace.parent().unwrap())?;
    release::verified_package_member(&workspace_root, SUPERVISOR, Some(0o755), SUPERVISOR_DIGEST)?;
    if facts::entry_exists(&host.join(INSPECTOR_SOURCE))? {
        release::verified_package_member(
            &workspace_root,
            INSPECTOR_SOURCE,
            Some(0o755),
            SCOPED_DIGEST,
        )?;
    }
    let inspector = verify_reg_inspector(Path::new(&package))?;
    Ok(Some((workspace_root, inspector)))
}

fn workspace_report_sources(
    host: &Path,
    registry: &super::Registry,
    claimed: &std::collections::BTreeSet<String>,
) -> Result<bool> {
    // A checkout can supply the legacy Make entry. The installed workspace
    // invokes its own supervisor and Inspector without running that script.
    if facts::host_owns(host, SCOPED_SCRIPT, claimed)? {
        return Ok(false);
    }
    for (path, digest) in [
        (SUPERVISOR, SUPERVISOR_DIGEST),
        (INSPECTOR_SOURCE, SCOPED_DIGEST),
    ] {
        if !matches!(registry.matches(path).as_slice(), [entry]
            if entry.kind == Kind::Program && entry.plane == Plane::Judge
            && entry.row.runtime_disposition == "committed-source" && entry.link.is_none())
            || !staged_program_matches(host, path, digest, claimed)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

// The PR 181 and PR 211 report workspaces always dispatch through the installed launcher.
// Workspaces from PR 236, PR 467 and PR 488 use the staged producer with a configured driver.
fn dispatches_to_installed_inspector(
    platform: &str,
    digest: Option<&str>,
    driver_configured: bool,
) -> bool {
    let (pr181, pr211, pr236, pr467, pr488) = match platform {
        "linux-arm64" => (
            "cdb13fdff3674e7e90e71f1174d24d85cf0914bbacd42a332f30f6c5f5cc40b0",
            "bcd24a9207c6e13caf64b453c6c2b8cad32b5e2a7ba4345ca75d51876799020d",
            "93291ec196da106113dcd3b69a8fa037b2ad7092ebab43bf59688ff9adc745bb",
            "c8cb2d602c93a4a152625a623b97ff12a8a3c16f0c024fc6fc85a02ef01542b8",
            "3f8a79dd1447f79310b8e676c57d5a29a14875a2a684ef4536dacb7d6c15cbc6",
        ),
        "linux-x64" => (
            "f499d7a94633ae4b78d1b999e012cafa9296c2e6295cc9965d9abf6a63246a91",
            "a46a10da99b51e4446fdd2aac2186b669938e62a636e8272bd7ef7c120dca2d4",
            "f67dc9606d570fb7c9a5f43da24b77e25c8d7ec9023eb59fe1fbf1d8620fe6ec",
            "f69cce79f000caacb7459e92448924ee652f90c9bf1893ecbabc913fc4c55cb8",
            "303be435b55db5518c3ca32744ed16f38df61041deed13db0846cf7831d61b6a",
        ),
        "macos-arm64" => (
            "66cebb7a47ee352ebd68cb42bcc0600603239e3fcaf516aacdb86a6ce08df954",
            "0f67a1a1ec07f54d9fdd8fd5f09552dce17adcc4538118982241462073cf2f86",
            "e2cafa191ba1cf6658eb9af4b66d40d4a860e545ee938859191c47b94dd8ff87",
            "1874746453cc6a98ad94031c5baefb98ced7dc4e8340c8953802cb22650d3ffe",
            "f67407090a3fb229a8f1bea6bb19c840317b87f9c57a2a8bb52be05dd5d2ab47",
        ),
        _ => return false,
    };
    policy::installed_report_inspector(
        digest == Some(pr181) || digest == Some(pr211),
        digest == Some(pr236) || digest == Some(pr467) || digest == Some(pr488),
        driver_configured,
    )
}

fn pinned_reg_inspector(bytes: &[u8]) -> Result<bool> {
    let profile: toml::Table =
        toml::from_str(std::str::from_utf8(bytes).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{PIN}: {e}"))?;
    let Some(tool) = profile.get("tools").and_then(|tools| tools.get(TOOL)) else {
        return Ok(false);
    };
    if tool.get("version").and_then(toml::Value::as_str) != Some("0.1.0-alpha.1") {
        return Ok(false);
    }
    check_inspector_layout(tool)?;
    let (platform, asset, _) = compiled_judge::runtime_platform()?;
    let checksum = match platform {
        "linux-arm64" => "sha256:3cd04fce82e39ebd6cf18726b31381bb13596a5a6bc3edf7f365ac4a38367080",
        "linux-x64" => "sha256:aae063ee4cac71cee578bc137ed66d39fd662f4ff04b03e407e3ae84dcd68a91",
        "macos-arm64" => "sha256:1b6e0f9de8ab14ce33c46af709ed3bb3ebb71b5afb7d1bc33b9d349995dab57d",
        _ => return Err(format!("{PIN}: unsupported platform {platform}")),
    };
    let transport = tool.get("platforms").and_then(|v| v.get(platform));
    let url = transport
        .and_then(|t| t.get("url"))
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let canonical = format!(
        "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/inspector-v0.1.0-alpha.1/trureturing-lean-report-{asset}.tar.gz"
    );
    let unrefreshed = url
        .strip_suffix("?chrono_refresh={{ now() | date(format='%s') }}")
        .unwrap_or(url);
    if unrefreshed != canonical
        || transport
            .and_then(|t| t.get("checksum"))
            .and_then(toml::Value::as_str)
            != Some(checksum)
    {
        return Err(format!(
            "{PIN}: expected the published Inspector transport for {platform}"
        ));
    }
    Ok(true)
}

const MATERIALS: &str = "tools/lean-inspector/materials.py";
const MATERIALS_DIGEST: &str = "TRURETURING_FILEMAP_INSPECTOR_MATERIALS_SHA256";

const BUILD_WORK: &str = "tools/lean-inspector/build_work.py";
const BUILD_WORK_DIGEST: &str = "TRURETURING_FILEMAP_INSPECTOR_BUILD_WORK_SHA256";

/// Make installs the root Inspector and exports its resolved directory before invoking FILEMAP.
pub(super) fn supply_inspector_sources(
    host: &Path,
    registry: &super::Registry,
    rows: &mut Vec<facts::WorktreeRow>,
    scope: &super::scope::Scope,
) -> Result<()> {
    if !registry.tracked_judge_program(PIN, rows.iter().find(|row| row.path == PIN)) {
        return Ok(());
    }
    let mut selected = Vec::new();
    for (path, variable) in [
        (MATERIALS, MATERIALS_DIGEST),
        (BUILD_WORK, BUILD_WORK_DIGEST),
    ] {
        if scope.includes(path)
            && registry.registered_judge_program(path)
            && let Some(digest) = std::env::var_os(variable)
        {
            selected.push((path, variable, digest));
        }
    }
    if selected.is_empty() {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(host, rows)?;
    let mut needed = Vec::new();
    for selection in selected {
        let (path, _, _) = selection;
        if !facts::claimed_path(path, &claimed)
            && (path != BUILD_WORK || reg_inspector_selected(registry, rows)?)
        {
            needed.push(selection);
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let host_directory = release::open_root(host)?;
    let pin = release::read_plain_source(&host_directory, PIN)?;
    if !pinned_reg_inspector(&pin)? {
        return Err(format!(
            "{PIN}: expected the selected Inspector source package"
        ));
    }
    let package = std::env::var_os(PROVIDER).ok_or_else(|| {
        format!("{PROVIDER}: missing Inspector directory from the Make installation")
    })?;
    let root = verify_reg_inspector(Path::new(&package))?;
    let mut files = Vec::new();
    for (path, variable, digest) in needed {
        let expected = digest
            .to_str()
            .filter(|v| policy::tools_release_digest(v.as_bytes()))
            .ok_or_else(|| format!("{variable}: expected a SHA-256 digest"))?;
        let mut bytes = inspector_source(&root, path, expected)?;
        if path == BUILD_WORK && facts::entry_exists(&host.join(path))? {
            bytes = super::lean_build::workspace_reader(host, registry, rows, path)?;
        }
        files.push((path.to_owned(), bytes));
    }
    super::workspace_package::supply_plain_snapshot(host, rows, files)
}

fn inspector_source(root: &std::os::fd::OwnedFd, path: &str, digest: &str) -> Result<Vec<u8>> {
    release::verified_package_member(root, path, Some(0o644), digest)
}

fn verify_reg_inspector(package: &Path) -> Result<std::os::fd::OwnedFd> {
    if !package.is_absolute() {
        return Err("expected an absolute Inspector installation".into());
    }
    let root = release::open_root(package)?;
    release::verified_package_member(&root, LAUNCHER, Some(0o755), LAUNCHER_DIGEST)?;
    Ok(root)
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
    published: bool,
) -> Result<Observation> {
    if reference.is_none() && !registered {
        return Ok(Observation::Unselected);
    }
    let aggregate = aggregate || facts::entry_exists(&host.join(release::PIN))?;
    let live = !aggregate && !published && facts::entry_exists(&host.join(SOURCE))?;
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
    scoped_executable_with(host, profile_path, tool, program, Command::output)
}

pub(super) fn scoped_executable_with(
    host: &Path,
    profile_path: &str,
    tool: &str,
    program: &str,
    output: impl FnOnce(&mut Command) -> std::io::Result<Output>,
) -> Result<std::path::PathBuf> {
    let profile = host.join(profile_path);
    let root_profile = Path::new(profile_path).parent() == Some(Path::new(".config/mise/conf.d"));
    let (directory, filename, ceiling) = if root_profile {
        (host, profile_path, host.parent().unwrap_or(host).to_owned())
    } else {
        (profile.parent().unwrap(), "mise.toml", host.join("Meta"))
    };
    let mut command = Command::new("mise");
    command
        .env("MISE_OVERRIDE_CONFIG_FILENAMES", filename)
        .env("MISE_CEILING_PATHS", ceiling)
        .env("MISE_ACTIVATE_AGGRESSIVE", "1")
        .arg("-q")
        .arg("-C")
        .arg(directory)
        .args(["exec", tool, "--", "/usr/bin/which", program]);
    let output = output(&mut command).map_err(|error| format!("{profile_path}: {error}"))?;
    facts::decode_output(profile_path, &output, |bytes| {
        let line = bytes
            .strip_suffix(b"\n")
            .filter(|line| !line.contains(&b'\n'))
            .ok_or_else(|| format!("expected one path for {program}"))?;
        // Path::file_name normalizes trailing slashes and dot components.
        if !policy::filemap_executable_path(line, program.as_bytes()) {
            return Err(format!("expected an absolute path to {program}"));
        }
        Ok(Path::new(OsStr::from_bytes(line)).to_owned())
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

pub(super) fn observe(aggregate: bool, registered: bool, published: bool) -> Result<Observation> {
    let reference = std::env::var_os(PROVIDER);
    let host = std::env::current_dir().map_err(|error| error.to_string())?;
    observe_sources(
        &host,
        aggregate,
        reference.as_deref(),
        registered,
        published,
    )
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
    fn workspace_report_accepts_retired_wrapper_and_requires_its_actual_sources() {
        let host = tempfile::tempdir().unwrap();
        let mut registry = super::super::Registry {
            entries: Vec::new(),
            residence_violations: 0,
            evidence: Vec::new(),
            documents: Vec::new(),
        };
        let program = |path: &str| {
            let row = format!(
                r#"pattern = "{path}"
                kind = "program"
                admission_plane = "judge"
                produced_by = "none"
                consumed_by = ["automation"]
                verified_by = ["make-gate"]
                artifact_id = "none"
                runtime_disposition = "committed-source""#
            );
            super::super::entry::parse(&row.parse().unwrap(), "fixture")
                .ok()
                .unwrap()
        };
        let claimed = Default::default();
        for source in [SUPERVISOR, INSPECTOR_SOURCE] {
            registry.entries = vec![program(source)];
            assert!(!workspace_report_sources(host.path(), &registry, &claimed).unwrap());
        }
        registry.entries.push(program(SUPERVISOR));
        assert!(workspace_report_sources(host.path(), &registry, &claimed).unwrap());
        registry.entries.push(program(SCOPED_SCRIPT));
        assert!(workspace_report_sources(host.path(), &registry, &claimed).unwrap());

        for path in [SCOPED_SCRIPT, SUPERVISOR, INSPECTOR_SOURCE] {
            let indexed = [path.to_owned()].into_iter().collect();
            assert!(!workspace_report_sources(host.path(), &registry, &indexed).unwrap());
            let file = host.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, b"host source").unwrap();
            fs::set_permissions(&file, Permissions::from_mode(0o755)).unwrap();
            assert!(!workspace_report_sources(host.path(), &registry, &claimed).unwrap());
            fs::remove_file(file).unwrap();
        }
    }

    #[test]
    fn staged_report_program_requires_the_issued_bytes_mode_and_unclaimed_path() {
        let host = tempfile::tempdir().unwrap();
        let file = host.path().join(INSPECTOR_SOURCE);
        let digest = sha256_hex(b"issued");
        let matches =
            |claimed| staged_program_matches(host.path(), INSPECTOR_SOURCE, &digest, &claimed);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"issued").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o755)).unwrap();
        assert!(matches(Default::default()).unwrap());
        assert!(!matches([INSPECTOR_SOURCE.to_owned()].into_iter().collect()).unwrap());
        fs::write(&file, b"local").unwrap();
        assert!(!matches(Default::default()).unwrap());
        fs::write(&file, b"issued").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
        assert!(matches(Default::default()).is_err());
        let copy = host.path().join("copy");
        fs::rename(&file, &copy).unwrap();
        fs::set_permissions(&copy, Permissions::from_mode(0o755)).unwrap();
        symlink(copy, file).unwrap();
        assert!(matches(Default::default()).is_err());
    }

    #[test]
    fn dispatcher_follows_the_report_producer_selected_by_each_workspace() {
        let platform = "linux-arm64";
        let fixed = Some("cdb13fdff3674e7e90e71f1174d24d85cf0914bbacd42a332f30f6c5f5cc40b0");
        let ordinary = Some("bcd24a9207c6e13caf64b453c6c2b8cad32b5e2a7ba4345ca75d51876799020d");
        let selectable = Some("93291ec196da106113dcd3b69a8fa037b2ad7092ebab43bf59688ff9adc745bb");
        for configured in [false, true] {
            assert!(dispatches_to_installed_inspector(
                platform, fixed, configured
            ));
            assert!(dispatches_to_installed_inspector(
                platform, ordinary, configured
            ));
            assert_eq!(
                dispatches_to_installed_inspector(platform, selectable, configured),
                !configured
            );
            assert!(!dispatches_to_installed_inspector(
                "macos-arm64",
                ordinary,
                configured
            ));
            assert!(!dispatches_to_installed_inspector(
                platform, None, configured
            ));
        }
    }

    #[test]
    fn scoped_488_requires_its_own_platform_and_default_driver() {
        let validators = [
            (
                "linux-arm64",
                "3f8a79dd1447f79310b8e676c57d5a29a14875a2a684ef4536dacb7d6c15cbc6",
            ),
            (
                "linux-x64",
                "303be435b55db5518c3ca32744ed16f38df61041deed13db0846cf7831d61b6a",
            ),
            (
                "macos-arm64",
                "f67407090a3fb229a8f1bea6bb19c840317b87f9c57a2a8bb52be05dd5d2ab47",
            ),
        ];
        verify_selectable_validators(validators);
    }

    #[test]
    fn scoped_467_requires_its_own_platform_and_default_driver() {
        let validators = [
            (
                "linux-arm64",
                "c8cb2d602c93a4a152625a623b97ff12a8a3c16f0c024fc6fc85a02ef01542b8",
            ),
            (
                "linux-x64",
                "f69cce79f000caacb7459e92448924ee652f90c9bf1893ecbabc913fc4c55cb8",
            ),
            (
                "macos-arm64",
                "1874746453cc6a98ad94031c5baefb98ced7dc4e8340c8953802cb22650d3ffe",
            ),
        ];
        verify_selectable_validators(validators);
    }

    fn verify_selectable_validators(validators: [(&str, &str); 3]) {
        for (platform, digest) in validators {
            assert!(!dispatches_to_installed_inspector(
                platform,
                Some(&"0".repeat(64)),
                false
            ));
            for (selected, _) in validators {
                for configured in [false, true] {
                    assert_eq!(
                        dispatches_to_installed_inspector(selected, Some(digest), configured),
                        selected == platform && !configured
                    );
                }
            }
        }
    }

    #[test]
    fn reg_inspector_requires_the_selected_platform_archive() {
        let (platform, asset, _) = compiled_judge::runtime_platform().unwrap();
        let checksum = match platform {
            "linux-arm64" => "3cd04fce82e39ebd6cf18726b31381bb13596a5a6bc3edf7f365ac4a38367080",
            "linux-x64" => "aae063ee4cac71cee578bc137ed66d39fd662f4ff04b03e407e3ae84dcd68a91",
            "macos-arm64" => "1b6e0f9de8ab14ce33c46af709ed3bb3ebb71b5afb7d1bc33b9d349995dab57d",
            _ => unreachable!(),
        };
        let url = format!(
            "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/inspector-v0.1.0-alpha.1/trureturing-lean-report-{asset}.tar.gz"
        );
        let text = format!(
            r#"[tools."{TOOL}"]
version = "0.1.0-alpha.1"
strip_components = 1
bin_path = "tools/lean-inspector"
[tools."{TOOL}".platforms.{platform}]
url = "{url}"
checksum = "sha256:{checksum}"
"#
        );
        assert!(pinned_reg_inspector(text.as_bytes()).unwrap());
        assert!(
            pinned_reg_inspector(
                text.replace(
                    &url,
                    &(url.clone() + "?chrono_refresh={{ now() | date(format='%s') }}")
                )
                .as_bytes()
            )
            .unwrap()
        );
        assert!(!pinned_reg_inspector(b"").unwrap());
        assert!(
            !pinned_reg_inspector(text.replace("0.1.0-alpha.1", "0.1.0-alpha.0").as_bytes())
                .unwrap()
        );
        for bad in [
            text.replace(checksum, &"f".repeat(64)),
            text.replace(&url, "https://example.test/"),
            text.replace("strip_components = 1", "strip_components = 0"),
        ] {
            assert!(pinned_reg_inspector(bad.as_bytes()).is_err());
        }
    }

    #[test]
    fn inspector_material_requires_the_selected_regular_source() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let temp = tempfile::tempdir().unwrap();
        let root = release::open_root(temp.path()).unwrap();
        for name in [MATERIALS, BUILD_WORK] {
            let path = temp.path().join(name);
            let source = b"issued Inspector material";
            let digest = crate::sha256_hex(source);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            assert!(inspector_source(&root, name, &digest).is_err());
            std::fs::write(&path, source).unwrap();
            assert_eq!(inspector_source(&root, name, &digest).unwrap(), source);
            std::fs::write(&path, b"other").unwrap();
            assert!(inspector_source(&root, name, &digest).is_err());
            std::fs::write(&path, source).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(inspector_source(&root, name, &digest).is_err());
            std::fs::remove_file(&path).unwrap();
            let target = temp.path().join(name.replace('/', "_"));
            std::fs::write(&target, source).unwrap();
            symlink(target, path).unwrap();
            assert!(inspector_source(&root, name, &digest).is_err());
        }
    }

    #[test]
    fn reg_inspector_requires_the_report_producer_itself() {
        let temp = tempfile::tempdir().unwrap();
        assert!(
            verify_reg_inspector(temp.path())
                .unwrap_err()
                .contains(LAUNCHER)
        );
        let path = temp.path().join(LAUNCHER);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"SCHEMA = 'stratalint-scoped-lean-report-v2'").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
        assert!(
            verify_reg_inspector(temp.path())
                .unwrap_err()
                .contains("SHA-256 differs")
        );
        fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
        assert!(
            verify_reg_inspector(temp.path())
                .unwrap_err()
                .contains("published mode")
        );
    }

    #[test]
    fn reg_inspector_resolves_only_three_lean_verifier_declarations() {
        for path in [
            "Reg/Catalogs/**/*.lean",
            "Reg/D5/**/*.lean",
            "Reg/Support/**/*.lean",
            "Reg/Other/**/*.lean",
        ] {
            for selected in [false, true] {
                let allowed = selected && !path.contains("Other");
                assert_eq!(
                    policy::filemap_scoped_lean_verifier(
                        false,
                        selected,
                        true,
                        true,
                        true,
                        path,
                        "lean-inspector"
                    ),
                    allowed
                );
                assert!(!policy::filemap_scoped_lean_verifier(
                    false,
                    selected,
                    true,
                    true,
                    true,
                    path,
                    "lean-build"
                ));
                for (data, committed, lean) in [
                    (false, true, true),
                    (true, false, true),
                    (true, true, false),
                ] {
                    assert!(!policy::filemap_scoped_lean_verifier(
                        true,
                        selected,
                        data,
                        committed,
                        lean,
                        path,
                        "lean-inspector"
                    ));
                }
            }
        }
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
        let observe = |aggregate| {
            observe_sources(root, aggregate, Some(OsStr::new("relative")), false, false)
        };
        let pin_path = root.join(PIN);
        assert_eq!(observe(false).unwrap(), Observation::Unselected);
        fs::create_dir_all(pin_path.parent().unwrap()).unwrap();
        fs::write(&pin_path, pin()).unwrap();
        assert_eq!(
            observe_sources(root, false, None, false, false).unwrap(),
            Observation::Unselected
        );
        assert_eq!(observe(true).unwrap(), Observation::Unselected);
        assert!(
            observe(false)
                .unwrap_err()
                .contains("absolute package directory")
        );
        assert!(
            observe_sources(root, false, Some(root.as_os_str()), false, false)
                .unwrap_err()
                .contains(LAUNCHER)
        );

        let live = root.join(SOURCE);
        fs::create_dir_all(live.parent().unwrap()).unwrap();
        fs::write(&live, b"staged").unwrap();
        assert_eq!(observe(false).unwrap(), Observation::Unselected);
        assert!(observe_sources(root, false, Some(OsStr::new("relative")), false, true).is_err());
        fs::remove_file(&live).unwrap();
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
