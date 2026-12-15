use super::{Result, ordinal};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    fs, io,
    path::Path,
    process::{Command, Output},
};

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum FileKind {
    Regular,
    Symlink,
    Absent,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
pub(super) enum Mode {
    #[serde(rename = "100644")]
    Plain,
    #[serde(rename = "100755")]
    Executable,
    #[serde(rename = "120000")]
    Symlink,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "100644",
            Self::Executable => "100755",
            Self::Symlink => "120000",
        }
    }
}

fn nullable<'de, D, T>(deserializer: D) -> std::result::Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WorktreeRow {
    pub path: String,
    #[serde(deserialize_with = "nullable")]
    pub index_mode: Option<Mode>,
    pub kind: FileKind,
    #[serde(deserialize_with = "nullable")]
    pub effective_mode: Option<Mode>,
    #[serde(deserialize_with = "nullable")]
    pub link_target: Option<String>,
    #[serde(skip)]
    pub published_contents: Option<Vec<u8>>,
}

impl WorktreeRow {
    pub fn read_text(&self) -> Result<String> {
        match &self.published_contents {
            Some(bytes) => Ok(decode_text(bytes)),
            None => read_text(&self.path),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GeneratedRow {
    pub path: String,
    pub producer: String,
    pub artifact_id: String,
}

pub(super) fn repo_path(path: &str) -> bool {
    !path.contains(['\\', '\0']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn read_output<T>(
    command: &str,
    args: &[&str],
    decode: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<T> {
    let name = format!("{command} {}", args.join(" "));
    let output = Command::new(command)
        .args(args)
        .output()
        .map_err(|error| format!("{name}: {error}"))?;
    decode_output(&name, &output, decode)
}

pub(super) fn decode_output<T>(
    name: &str,
    output: &Output,
    decode: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<T> {
    if !output.status.success() {
        return Err(format!(
            "{name} failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    decode(&output.stdout).map_err(|error| format!("{name}: {error}"))
}

fn read<T: DeserializeOwned>(command: &str, args: &[&str]) -> Result<T> {
    read_output(command, args, |body| {
        serde_json::from_slice(body).map_err(|error| error.to_string())
    })
}

pub(super) fn ordered_paths<'a>(
    label: &str,
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    let mut previous = None;
    for path in paths {
        if !repo_path(path) {
            return Err(format!(
                "{label} inventory contains an invalid repository path: {path}"
            ));
        }
        if previous.is_some_and(|previous| !ordinal(previous, path).is_lt()) {
            return Err(format!(
                "{label} inventory paths must be unique and ordinally sorted: {path}"
            ));
        }
        previous = Some(path);
    }
    previous
        .map(|_| ())
        .ok_or_else(|| format!("{label} inventory is empty"))
}

pub(super) fn require_git_root() -> Result<()> {
    let marker = Path::new(".git");
    if marker.is_dir() || marker.is_file() {
        Ok(())
    } else {
        Err("filemap-conform must run at the candidate Git worktree root".into())
    }
}

pub(super) fn staged_tools_deletions(root: &Path) -> Result<BTreeSet<String>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "diff",
            "--cached",
            "--no-renames",
            "--name-only",
            "--diff-filter=D",
            "-z",
            "--",
            "tools",
        ])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "read staged tools deletions: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let names = std::str::from_utf8(&output.stdout).map_err(|error| error.to_string())?;
    Ok(names.split_terminator('\0').map(str::to_owned).collect())
}

pub(super) fn indexed_tools_paths(root: &Path, rows: &[WorktreeRow]) -> Result<BTreeSet<String>> {
    let mut claimed = staged_tools_deletions(root)?;
    claimed.extend(
        rows.iter()
            .filter(|r| {
                r.index_mode.is_some() && (r.path == "tools" || r.path.starts_with("tools/"))
            })
            .map(|r| r.path.clone()),
    );
    Ok(claimed)
}

pub(super) fn claimed_path(name: &str, claimed: &BTreeSet<String>) -> bool {
    let child_prefix = format!("{name}/");
    claimed.iter().any(|path| path.starts_with(&child_prefix))
        || Path::new(name)
            .ancestors()
            .any(|part| part.to_str().is_some_and(|path| claimed.contains(path)))
}

pub(super) fn host_owns(root: &Path, name: &str, claimed: &BTreeSet<String>) -> Result<bool> {
    host_owns_source(root, name, claimed, None)
}

fn host_owns_source(
    root: &Path,
    name: &str,
    claimed: &BTreeSet<String>,
    published: Option<(Mode, &[u8])>,
) -> Result<bool> {
    if claimed_path(name, claimed) {
        return Ok(true);
    }
    let mut relative = std::path::PathBuf::new();
    for part in name.split('/') {
        relative.push(part);
        match fs::symlink_metadata(root.join(&relative)) {
            Ok(info) if relative == Path::new(name) && info.is_file() => {
                return Ok(!super::compiler_startup::matches(root, name, published)?);
            }
            Ok(info) if relative == Path::new(name) || !info.is_dir() => return Ok(true),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", relative.display())),
        }
    }
    Ok(false)
}

pub(super) fn with_filemap_scribe<T>(read: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    with_scribe_installation(
        &[
            "-C",
            "Meta/filemap-producer",
            "where",
            "http:trureturing-scribe-filemap",
        ],
        read,
    )
}

pub(super) fn with_scribe_installation<T>(
    args: &[&str],
    read: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
    read_output("mise", args, |bytes| {
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let path = Path::new(text.trim_end_matches(['\r', '\n']));
        if !path.is_absolute() {
            return Err("expected an absolute Scribe installation".into());
        }
        read(path)
    })
}

pub(super) fn supply_published(
    root: &Path,
    rows: &mut Vec<WorktreeRow>,
    published: Vec<(String, Vec<u8>)>,
) -> Result<()> {
    supply_published_with_modes(
        root,
        rows,
        published
            .into_iter()
            .map(|(path, bytes)| (path, Mode::Plain, bytes)),
    )
}

pub(super) fn supply_published_with_modes(
    root: &Path,
    rows: &mut Vec<WorktreeRow>,
    published: impl IntoIterator<Item = (String, Mode, Vec<u8>)>,
) -> Result<()> {
    supply_files(root, rows, published, |name, mode, bytes, claimed| {
        host_owns_source(root, name, claimed, Some((mode, bytes)))
    })
}

pub(super) fn supply_files(
    root: &Path,
    rows: &mut Vec<WorktreeRow>,
    published: impl IntoIterator<Item = (String, Mode, Vec<u8>)>,
    owns: impl Fn(&str, Mode, &[u8], &BTreeSet<String>) -> Result<bool>,
) -> Result<()> {
    let mut claimed = staged_tools_deletions(root)?;
    claimed.extend(
        rows.iter()
            .filter(|row| row.path == "tools" || row.path.starts_with("tools/"))
            .map(|row| row.path.clone()),
    );
    let original_len = rows.len();
    for (name, mode, contents) in published {
        if crate::policy::filemap_package_source_selected(
            false,
            owns(&name, mode, &contents, &claimed)?,
        ) {
            rows.push(WorktreeRow {
                path: name,
                index_mode: None,
                kind: FileKind::Regular,
                effective_mode: Some(mode),
                link_target: None,
                published_contents: Some(contents),
            });
        }
    }
    if rows.len() != original_len {
        rows.sort_unstable_by(|left, right| ordinal(&left.path, &right.path));
    }
    Ok(())
}

pub(super) fn read_worktree() -> Result<Vec<WorktreeRow>> {
    let worktree: Vec<WorktreeRow> = read("chrono-ci", &["worktree-inventory"])?;
    validate_worktree(&worktree)?;
    Ok(worktree)
}

fn validate_worktree(worktree: &[WorktreeRow]) -> Result<()> {
    ordered_paths("worktree", worktree.iter().map(|row| row.path.as_str()))?;
    for row in worktree {
        let valid = match row.kind {
            FileKind::Regular => {
                matches!(row.effective_mode, Some(Mode::Plain | Mode::Executable))
                    && row.link_target.is_none()
            }
            FileKind::Symlink => {
                row.effective_mode == Some(Mode::Symlink) && row.link_target.is_some()
            }
            FileKind::Absent => row.effective_mode.is_none() && row.link_target.is_none(),
        };
        if !valid {
            return Err(format!(
                "inconsistent worktree inventory facts for {}",
                row.path
            ));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "PascalCase")]
struct ScribeBindings {
    scribe_emitter: String,
    scribe_compiler: String,
}

fn validate_scribe_bindings(json: &serde_json::value::RawValue) -> Result<()> {
    // Serde also accepts positional arrays for structs. Bind roles by name only.
    if !json.get().starts_with('{') {
        return Err("Scribe actor bindings must be a JSON object".into());
    }
    let bindings: ScribeBindings = serde_json::from_str(json.get())
        .map_err(|error| format!("invalid Scribe actor bindings: {error}"))?;
    for (role, observed, expected) in [
        (
            "ScribeEmitter",
            bindings.scribe_emitter,
            "StrataLint.Scribe.ScribeEmitter",
        ),
        (
            "ScribeCompiler",
            bindings.scribe_compiler,
            "StrataLint.Scribe.ScribeScriptHost",
        ),
    ] {
        if !crate::policy::same_bytes(observed.as_bytes(), expected.as_bytes()) {
            return Err(format!(
                "Scribe actor {role} expected {expected}, received {observed:?}"
            ));
        }
    }
    Ok(())
}

pub(super) fn selected_scribe_bindings() -> Result<bool> {
    match std::env::var_os("TRURETURING_FILEMAP_SCRIBE_BINDINGS").as_deref() {
        None => Ok(false),
        Some(value) if value == "1" => {
            let raw: Box<serde_json::value::RawValue> =
                read("trureturing-scribe", &["filemap", "--actor-bindings"])?;
            validate_scribe_bindings(&raw)?;
            Ok(true)
        }
        _ => Err("TRURETURING_FILEMAP_SCRIBE_BINDINGS must be 1 when set".into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScribeReleaseBinding {
    #[serde(rename = "ScribeReleaseCommands")]
    release_commands: String,
}

pub(super) fn selected_scribe_release_binding() -> Result<bool> {
    if !std::env::var_os("TRURETURING_FILEMAP_SCRIBE_RELEASE_BINDING")
        .is_some_and(|value| value == "1")
    {
        return Ok(false);
    }
    let raw: Box<serde_json::value::RawValue> = read(
        "trureturing-scribe",
        &["filemap", "--release-actor-binding"],
    )?;
    // The role must be named. Serde also accepts positional arrays for structs.
    if !raw.get().starts_with('{') {
        return Err("Scribe release actor binding must be a JSON object".into());
    }
    let binding: ScribeReleaseBinding = serde_json::from_str(raw.get())
        .map_err(|error| format!("invalid Scribe release actor binding: {error}"))?;
    let expected = "StrataLint.Scribe.ScribeReleaseCommands";
    if !crate::policy::same_bytes(binding.release_commands.as_bytes(), expected.as_bytes()) {
        return Err(format!(
            "Scribe release actor ScribeReleaseCommands expected {expected}, received {:?}",
            binding.release_commands
        ));
    }
    Ok(true)
}

const SCRIBE_FETCH: &str = "trureturing-scribe-fetch";
const SCRIBE_FETCH_TOOL: &str = "http:trureturing-scribe-fetch";
const SCRIBE_FETCH_COMPONENT: &str = "Meta/scribe-fetch";
const SCRIBE_FETCH_MANIFEST: &str = "Meta/scribe-fetch/mise.toml";
const LEGACY_FETCH_VERSION: &str = "0.1.0-alpha.2";
const LEGACY_FETCH_CHECKSUM: &str =
    "sha256:b050cd784ca711a090f5926f9ef27394b25cd4a197e287c522374c1f97020a9d";

// Sources from e2f65420d80d6125d7b1eb27378f876b707c33d7 establish the launcher,
// native fetch and C# dispatch to the pack reader/verifier in this fixed archive.
const LEGACY_FETCH_SOURCES: &[(&str, &str)] = &[
    (
        "bin/trureturing-scribe-fetch",
        "51bb4da13cbc8ee1d7812db4f2cdf97a21f4d7e68f6b0b8f3e4d6295dc936527",
    ),
    (
        "verification/resource-fetch.rs",
        "567b8fb685fdfc7018ac21ee771f91fbc26aa559c9ac94547804a23bcd95d3ce",
    ),
    (
        "tools/StrataLint.Scribe/StrataLint.Scribe.csproj",
        "8c691171d22d5591127d1eb26189cf482f95f838f089fc7592dc19c33fb83997",
    ),
    (
        "tools/StrataLint.Scribe/Program.cs",
        "fc8acd4def109fe8b0373be64f0525f4b2c26e6f52b8f6aaba0ef69a608592b6",
    ),
    (
        "tools/StrataLint.Scribe/Emission/ScribeCli.cs",
        "ed3e0f0e7f87e2116f427bf87b87edf321d5fc5dc2313b2d69cd809ea799ea42",
    ),
    (
        "tools/StrataLint.Scribe/Resources/ScribeResourceCommands.cs",
        "ab362364bf0c5652413f290c7f33abd4643e50fa83e69111d84b86970926f87f",
    ),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ScribeFetchBinding {
    producer: String,
    pack_verifier: String,
}

fn decode_scribe_fetch_binding(body: &[u8]) -> Result<()> {
    let json: Box<serde_json::value::RawValue> = serde_json::from_slice(body)
        .map_err(|error| format!("invalid Scribe fetch actor JSON: {error}"))?;
    if !json.get().starts_with('{') {
        return Err("Scribe fetch actor bindings must be a JSON object".into());
    }
    let binding: ScribeFetchBinding = serde_json::from_str(json.get())
        .map_err(|error| format!("invalid Scribe fetch actor bindings: {error}"))?;
    for (role, observed, expected) in [
        ("producer", binding.producer, SCRIBE_FETCH),
        (
            "packVerifier",
            binding.pack_verifier,
            "StrataLint.Scribe.ScribeResourceCommands",
        ),
    ] {
        if observed != expected {
            return Err(format!(
                "Scribe fetch actor {role} expected {expected}, received {observed:?}"
            ));
        }
    }
    Ok(())
}

fn legacy_scribe_fetch_pin(manifest: &str) -> Result<bool> {
    let manifest: toml::Table =
        toml::from_str(manifest).map_err(|error| format!("{SCRIBE_FETCH_MANIFEST}: {error}"))?;
    let tool = manifest
        .get("tools")
        .and_then(|tools| tools.get(SCRIBE_FETCH_TOOL))
        .ok_or_else(|| format!("{SCRIBE_FETCH_MANIFEST}: missing {SCRIBE_FETCH_TOOL}"))?;
    let field = |name: &str| tool.get(name).and_then(toml::Value::as_str);
    Ok(field("version") == Some(LEGACY_FETCH_VERSION)
        && field("checksum") == Some(LEGACY_FETCH_CHECKSUM)
        && field("bin_path") == Some("bin"))
}

fn verify_legacy_scribe_fetch(body: &[u8]) -> Result<()> {
    let installed = std::str::from_utf8(body)
        .map_err(|error| format!("invalid Scribe fetch install path: {error}"))?;
    let root = Path::new(installed.trim_end_matches(['\r', '\n']));
    if !root.is_absolute() {
        return Err("Scribe fetch install path must be absolute".into());
    }
    for &(name, expected) in LEGACY_FETCH_SOURCES {
        let path = root.join(name);
        let bytes = fs::read(&path).map_err(|error| read_error(&path, error))?;
        if crate::sha256_hex(&bytes) != expected {
            return Err(format!(
                "installed Scribe fetch source differs from e2f65420: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

pub(super) fn selected_scribe_fetch_binding() -> Result<bool> {
    match std::env::var_os("TRURETURING_FILEMAP_SCRIBE_FETCH_BINDING").as_deref() {
        None => return Ok(false),
        Some(value) if value == "1" => {}
        _ => return Err("TRURETURING_FILEMAP_SCRIBE_FETCH_BINDING must be 1 when set".into()),
    }
    match fs::symlink_metadata(SCRIBE_FETCH_MANIFEST) {
        Ok(_) => {
            let manifest = fs::read_to_string(SCRIBE_FETCH_MANIFEST)
                .map_err(|error| read_error(Path::new(SCRIBE_FETCH_MANIFEST), error))?;
            if legacy_scribe_fetch_pin(&manifest)? {
                read_output(
                    "mise",
                    &["-C", SCRIBE_FETCH_COMPONENT, "exec", SCRIBE_FETCH_TOOL, "--", "mise", "where", "http:trureturing-scribe-fetch@0.1.0-alpha.2"],
                    verify_legacy_scribe_fetch,
                )
                .map_err(|error| format!("Scribe fetch actor query unsupported by the e2f65420 archive and legacy source verification failed: {error}"))?;
            } else {
                read_output(
                    "mise",
                    &[
                        "-C",
                        SCRIBE_FETCH_COMPONENT,
                        "exec",
                        SCRIBE_FETCH_TOOL,
                        "--",
                        SCRIBE_FETCH,
                        "--filemap-actors",
                    ],
                    decode_scribe_fetch_binding,
                )?;
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            read_output(
                SCRIBE_FETCH,
                &["--filemap-actors"],
                decode_scribe_fetch_binding,
            )?;
        }
        Err(error) => return Err(read_error(Path::new(SCRIBE_FETCH_MANIFEST), error)),
    }
    Ok(true)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct ScribeSdkBinding {
    scribe_sdk_admission: String,
    scribe_sdk_batch: String,
}

// An older pinned Scribe can identify a query it predates through its historical
// usage. Its absence of evidence then restores the previous checker's findings.
fn previous_scribe_query(
    output: &Output,
    options: &str,
    version: &str,
    checksum: &str,
) -> Result<bool> {
    const MANIFEST: &str = "Meta/filemap-producer/mise.toml";
    let stderr = String::from_utf8_lossy(&output.stderr);
    let Some(usage) = stderr.lines().last() else {
        return Ok(false);
    };
    if output.status.code() != Some(2)
        || !output.stdout.is_empty()
        || !usage.starts_with("usage: dotnet run --project tools/StrataLint.Scribe -- ")
        || !usage.contains(options)
    {
        return Ok(false);
    }
    let text = match fs::read_to_string(MANIFEST) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(read_error(Path::new(MANIFEST), error)),
    };
    let manifest: toml::Table =
        toml::from_str(&text).map_err(|error| format!("{MANIFEST}: {error}"))?;
    let Some(tool) = manifest
        .get("tools")
        .and_then(|tools| tools.get("http:trureturing-scribe-filemap"))
    else {
        return Ok(false);
    };
    let field = |name: &str| tool.get(name).and_then(toml::Value::as_str);
    Ok(field("version") == Some(version) && field("checksum") == Some(checksum))
}

pub(super) fn selected_scribe_sdk_binding() -> Result<bool> {
    if !std::env::var_os("TRURETURING_FILEMAP_SCRIBE_SDK_BINDING").is_some_and(|value| value == "1")
    {
        return Ok(false);
    }
    let command = "trureturing-scribe filemap --sdk-actor-binding";
    let output = Command::new("trureturing-scribe")
        .args(["filemap", "--sdk-actor-binding"])
        .output()
        .map_err(|error| format!("{command}: {error}"))?;
    if previous_scribe_query(
        &output,
        " | filemap [--check|--generated-artifacts|--actor-bindings|--release-actor-binding] | ",
        "source-57bf9e8d8eb9",
        "sha256:c8d007b3a889dc9e1d6298a294990cafde8c593e0eba023d8ee1fb5a9271a40b",
    )? {
        return Ok(false);
    }
    let raw: Box<serde_json::value::RawValue> = decode_output(command, &output, |body| {
        serde_json::from_slice(body).map_err(|error| error.to_string())
    })?;
    if !raw.get().starts_with('{') {
        return Err("Scribe SDK actor binding must be a JSON object".into());
    }
    let binding: ScribeSdkBinding = serde_json::from_str(raw.get())
        .map_err(|error| format!("invalid Scribe SDK actor binding: {error}"))?;
    if binding.scribe_sdk_admission != "StrataLint.Scribe.ScribeSdkAdmission"
        || binding.scribe_sdk_batch != "StrataLint.Scribe.ScribeSdkBatch"
    {
        return Err(
            "Scribe SDK binding must identify the admission and batch implementations".into(),
        );
    }
    Ok(true)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct ScribeReportBinding {
    statement_projection_reconciliation: String,
    report_producer_scope: String,
    published_scribe_inputs: String,
}

fn decode_scribe_report_binding(bytes: &[u8]) -> Result<()> {
    let raw: Box<serde_json::value::RawValue> = serde_json::from_slice(bytes)
        .map_err(|error| format!("invalid Scribe report producer binding: {error}"))?;
    if !raw.get().starts_with('{') {
        return Err("Scribe report producer binding must be a JSON object".into());
    }
    let binding: ScribeReportBinding = serde_json::from_str(raw.get())
        .map_err(|error| format!("invalid Scribe report producer binding: {error}"))?;
    if binding.statement_projection_reconciliation
        != "StrataLint.Scribe.StatementProjectionReconciliation"
        || binding.report_producer_scope != "StrataLint.Engine.ReportProducerScope"
        || binding.published_scribe_inputs != "StrataLint.Scribe.PublishedScribeInputs"
    {
        return Err("Scribe report producer binding must identify the projection and both registration readers".into());
    }
    Ok(())
}

pub(super) fn selected_scribe_report_binding() -> Result<bool> {
    match std::env::var_os("TRURETURING_FILEMAP_SCRIBE_REPORT_BINDING").as_deref() {
        None => return Ok(false),
        Some(value) if value == "1" => {}
        _ => return Err("TRURETURING_FILEMAP_SCRIBE_REPORT_BINDING must be 1 when set".into()),
    }
    let command = "trureturing-scribe filemap --report-producer-binding";
    let output = Command::new("trureturing-scribe")
        .args(["filemap", "--report-producer-binding"])
        .output()
        .map_err(|error| format!("{command}: {error}"))?;
    if previous_scribe_query(
        &output,
        " | filemap [--check|--generated-artifacts|--actor-bindings|--release-actor-binding|--sdk-actor-binding] | ",
        "source-cb9374fe967f",
        "sha256:057d2a33c4c51ef88722cc31d32f1f1d4a5baf7d52a401351926a5486ab55d14",
    )? {
        return Ok(false);
    }
    decode_output(command, &output, decode_scribe_report_binding)?;
    Ok(true)
}

pub(super) fn read_generated() -> Result<Vec<GeneratedRow>> {
    let mut generated: Vec<GeneratedRow> =
        read("trureturing-scribe", &["filemap", "--generated-artifacts"])?;
    generated.sort_by(|left, right| ordinal(&left.path, &right.path));
    ordered_paths(
        "generated artifact",
        generated.iter().map(|row| row.path.as_str()),
    )?;
    for row in &generated {
        super::canonical_name(&row.producer, &row.path)?;
        super::canonical_name(&row.artifact_id, &row.path)?;
    }
    Ok(generated)
}

pub(super) fn read_bytes(path: &str) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| read_error(Path::new(path), error))
}

pub(super) fn entry_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(read_error(path, error)),
    }
}

pub(super) fn read_error(path: &Path, error: io::Error) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    match error.kind() {
        io::ErrorKind::NotADirectory => {
            format!(
                "Could not find a part of the path '{}'.",
                absolute.display()
            )
        }
        io::ErrorKind::NotFound if !absolute.parent().is_some_and(Path::is_dir) => {
            format!(
                "Could not find a part of the path '{}'.",
                absolute.display()
            )
        }
        io::ErrorKind::NotFound => format!("Could not find file '{}'.", absolute.display()),
        io::ErrorKind::PermissionDenied | io::ErrorKind::IsADirectory => {
            format!("Access to the path '{}' is denied.", absolute.display())
        }
        _ => format!("{}: {error}", absolute.display()),
    }
}

// File.ReadAllText detects Unicode BOMs and replaces malformed code units.
pub(super) fn read_text(path: impl AsRef<Path>) -> Result<String> {
    let path = path.as_ref();
    let bytes = fs::read(path).map_err(|error| read_error(path, error))?;
    Ok(decode_text(&bytes))
}

fn decode_text(bytes: &[u8]) -> String {
    match bytes {
        [0xff, 0xfe, 0, 0, rest @ ..] => utf32(rest, u32::from_le_bytes),
        [0, 0, 0xfe, 0xff, rest @ ..] => utf32(rest, u32::from_be_bytes),
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] | [rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
    }
}

fn utf16(bytes: &[u8], decode: fn([u8; 2]) -> u16) -> String {
    char::decode_utf16(
        bytes
            .chunks_exact(2)
            .map(|chunk| decode(chunk.try_into().unwrap())),
    )
    .map(|character| character.unwrap_or(char::REPLACEMENT_CHARACTER))
    .chain((bytes.len() % 2 != 0).then_some(char::REPLACEMENT_CHARACTER))
    .collect()
}

fn utf32(bytes: &[u8], decode: fn([u8; 4]) -> u32) -> String {
    bytes
        .chunks_exact(4)
        .map(|chunk| {
            char::from_u32(decode(chunk.try_into().unwrap())).unwrap_or(char::REPLACEMENT_CHARACTER)
        })
        .chain((bytes.len() % 4 != 0).then_some(char::REPLACEMENT_CHARACTER))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_bindings_require_the_exact_named_compiled_types() {
        let good = r#"{"StatementProjectionReconciliation":"StrataLint.Scribe.StatementProjectionReconciliation","ReportProducerScope":"StrataLint.Engine.ReportProducerScope","PublishedScribeInputs":"StrataLint.Scribe.PublishedScribeInputs"}"#;
        assert!(decode_scribe_report_binding(good.as_bytes()).is_ok());
        for bad in [
            good.replace("StrataLint.Engine.ReportProducerScope", "StrataLint.Scribe.ReportProducerScope"),
            good.replace("PublishedScribeInputs", "ExternalProject"),
            good.replace('}', r#","PublishedScribeInputs":"StrataLint.Scribe.PublishedScribeInputs"}"#),
            good.replace('}', r#","unknown":true}"#),
            r#"["StrataLint.Scribe.StatementProjectionReconciliation","StrataLint.Engine.ReportProducerScope","StrataLint.Scribe.PublishedScribeInputs"]"#.into(),
        ] {
            assert!(decode_scribe_report_binding(bad.as_bytes()).is_err(), "{bad}");
        }
    }
    #[test]
    fn scribe_fetch_requires_exactly_the_two_named_actors() {
        let producer = r#""producer":"trureturing-scribe-fetch""#;
        let verifier = r#""packVerifier":"StrataLint.Scribe.ScribeResourceCommands""#;
        let valid = format!("{{{producer},{verifier}}}");
        let check = |body: &str| decode_scribe_fetch_binding(body.as_bytes());
        assert!(check(&format!(" {{ {verifier}, {producer} }}\n")).is_ok());
        for invalid in [
            "".into(),
            format!("{valid}{valid}"),
            format!("build output\n{valid}"),
            format!("{{{producer}}}"),
            format!("{{{verifier}}}"),
            format!("{{{producer},{verifier},{producer}}}"),
            format!("{{{producer},{verifier},{verifier}}}"),
            format!("{{{producer},{verifier},\"extra\":null}}"),
            valid.replace("packVerifier", "PackVerifier"),
            valid.replace("trureturing-scribe-fetch", "Scribe"),
            valid.replace(
                "StrataLint.Scribe.ScribeResourceCommands",
                "ScribeResourceCommands",
            ),
            format!("{{{producer},\"packVerifier\":null}}"),
            r#"["trureturing-scribe-fetch","StrataLint.Scribe.ScribeResourceCommands"]"#.into(),
        ] {
            assert!(check(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn scribe_fetch_distinguishes_command_failure_from_invalid_json() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::ExitStatus;

        let command = "trureturing-scribe-fetch --filemap-actors";
        for (code, stdout, stderr, diagnostic) in [
            (
                2,
                "",
                "InvalidDigest",
                "failed (exit status: 2): InvalidDigest",
            ),
            (
                1,
                r#"{"producer":"trureturing-scribe-fetch","packVerifier":"StrataLint.Scribe.ScribeResourceCommands"}"#,
                "failed to load DLL",
                "failed (exit status: 1): failed to load DLL",
            ),
            (0, "malformed", "", "invalid Scribe fetch actor JSON"),
        ] {
            let output = Output {
                status: ExitStatus::from_raw(code << 8),
                stdout: stdout.as_bytes().to_vec(),
                stderr: stderr.as_bytes().to_vec(),
            };
            let error = decode_output(command, &output, decode_scribe_fetch_binding).unwrap_err();
            assert!(
                error.starts_with(command) && error.contains(diagnostic),
                "{error}"
            );
        }
    }

    #[test]
    fn scribe_fetch_legacy_path_requires_the_fixed_manifest_and_source() {
        let pin = format!(
            "[tools.\"{SCRIBE_FETCH_TOOL}\"]\nversion = \"{LEGACY_FETCH_VERSION}\"\nchecksum = \"{LEGACY_FETCH_CHECKSUM}\"\nbin_path = \"bin\"\n"
        );
        assert!(legacy_scribe_fetch_pin(&pin).unwrap());
        for changed in [
            pin.replace(LEGACY_FETCH_VERSION, "0.1.0-alpha.3"),
            pin.replace(LEGACY_FETCH_CHECKSUM, "another-checksum"),
            pin.replace("\"bin\"", "\"other-bin\""),
        ] {
            assert!(!legacy_scribe_fetch_pin(&changed).unwrap());
        }
        assert!(legacy_scribe_fetch_pin("[tools]").is_err());
        assert!(verify_legacy_scribe_fetch(b"relative/path\n").is_err());
        let install = tempfile::tempdir().unwrap();
        fs::create_dir(install.path().join("bin")).unwrap();
        fs::write(
            install.path().join("bin/trureturing-scribe-fetch"),
            "altered",
        )
        .unwrap();
        assert!(
            verify_legacy_scribe_fetch(install.path().as_os_str().as_encoded_bytes())
                .unwrap_err()
                .contains("installed Scribe fetch source differs from e2f65420")
        );
    }

    #[test]
    fn scribe_requires_two_named_compiled_types() {
        let emitter = r#""ScribeEmitter":"StrataLint.Scribe.ScribeEmitter""#;
        let compiler = r#""ScribeCompiler":"StrataLint.Scribe.ScribeScriptHost""#;
        let check = |json: String| {
            let raw = serde_json::value::RawValue::from_string(json).unwrap();
            validate_scribe_bindings(&raw)
        };
        assert!(check(format!("{{{compiler},{emitter}}}")).is_ok());
        for invalid in [
            format!("{{{emitter}}}"),
            format!("{{{compiler}}}"),
            format!("{{{emitter},{compiler},{emitter}}}"),
            format!("{{{emitter},{compiler},\"Other\":\"X\"}}"),
            format!("{{{emitter},{compiler}}}").replace("ScribeScriptHost", "ScribeCompiler"),
            format!("{{{emitter},{compiler}}}")
                .replace("StrataLint.Scribe.ScribeEmitter", "ScribeEmitter"),
            format!("{{{emitter},{compiler}}}").replace("ScribeCompiler\":", "ScribeScriptHost\":"),
            r#"["StrataLint.Scribe.ScribeEmitter","StrataLint.Scribe.ScribeScriptHost"]"#.into(),
        ] {
            assert!(check(invalid.clone()).is_err(), "{invalid}");
        }
    }

    #[test]
    fn worktree_requires_explicit_fields_and_consistent_observations() {
        let payload = r#"[{"path":"file","index_mode":"100644","kind":"absent","effective_mode":null,"link_target":null}]"#;
        let parsed: Vec<WorktreeRow> = serde_json::from_str(payload).unwrap();
        assert!(validate_worktree(&parsed).is_ok());
        assert!(
            serde_json::from_str::<Vec<WorktreeRow>>(
                &payload.replace(r#","link_target":null"#, "")
            )
            .is_err()
        );
        let inconsistent: Vec<WorktreeRow> =
            serde_json::from_str(&payload.replace(r#""absent""#, r#""regular""#)).unwrap();
        assert!(validate_worktree(&inconsistent).is_err());
        assert!(validate_worktree(&[]).is_err());
    }

    #[test]
    fn worktree_paths_use_utf16_ordinal_order() {
        assert!(ordered_paths("worktree", ["😀", "\u{e000}"]).is_ok());
        assert!(ordered_paths("worktree", ["\u{e000}", "😀"]).is_err());
        assert!(ordered_paths("worktree", ["Same", "Same"]).is_err());
        assert!(ordered_paths("worktree", ["a/../b"]).is_err());
    }
}
