use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub mod fixture;
pub mod inventory;
pub mod policy;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub trait Git {
    fn read(&self, args: &[&str]) -> Result<Vec<u8>>;
    fn apply(&self, patch: &[u8]) -> Result<()>;
}

pub const STATE: &str = "TRURETURING_SOLUTION_FILEMAP";

pub fn forbidden(key: &str) -> bool {
    // MSBuild imports environment properties without regard to case.
    [
        "VSTestTestCaseFilter",
        "VSTestSetting",
        "RunSettingsFilePath",
        "VSTestCLIRunSettings",
        "VSTestListTests",
    ]
    .iter()
    .any(|property| key.eq_ignore_ascii_case(property))
        || key.starts_with("TRURETURING_FILEMAP_")
        || matches!(
            key,
            STATE
                | "GIT_DIR"
                | "GIT_WORK_TREE"
                | "GIT_INDEX_FILE"
                | "GIT_COMMON_DIR"
                | "GIT_OBJECT_DIRECTORY"
                | "GIT_ALTERNATE_OBJECT_DIRECTORIES"
                | "GIT_CONFIG_COUNT"
                | "GIT_CONFIG_PARAMETERS"
                | "GIT_NAMESPACE"
                | "GIT_SHALLOW_FILE"
                | "GIT_QUARANTINE_PATH"
                | "GIT_PREFIX"
                | "MAKEFLAGS"
                | "MAKEFILES"
                | "GNUMAKEFLAGS"
                | "MFLAGS"
                | "TEST_FILTER"
                | "TEST_PROJECT"
                | "SELECTED_TEST_PROJECT"
                | "FILEMAP_SCOPE"
                | "FILEMAP_PRODUCER"
                | "MISE_OVERRIDE_CONFIG_FILENAMES"
        )
}

const MARKER: &str = ".git/trureturing-solution-source";
const BOUND: &[&str] = &[
    ".git/HEAD",
    MARKER,
    "Meta/FILEMAP.toml",
    "Meta/FILEMAP.docs.reports.toml",
    "Meta/engineering-projects.json",
    "Makefile",
    "Meta/filemap-producer/mise.toml",
    "Meta/scribe-fetch/mise.toml",
    "Meta/current-admission/mise.toml",
    "Meta/local-gate/mise.toml",
    "Meta/tool-source-headroom/mise.toml",
    ".config/mise/conf.d/compiled-judge.toml",
    ".config/mise/conf.d/compiled-judge-runtime.toml",
    ".config/mise/conf.d/lean-inspector.toml",
    ".config/mise/conf.d/scribe-filemap.toml",
];

fn bytes(root: &Path, name: &str) -> Result<Vec<u8>> {
    let file = root.join(name);
    if file.canonicalize()? != file || !file.is_file() {
        return Err(format!("expected a regular file at {name}").into());
    }
    Ok(fs::read(file)?)
}

pub fn identity(root: &Path, git: &dyn Git, host: &str, revision: &str) -> Result<()> {
    for oid in [host, revision] {
        if oid.len() != 40
            || !oid
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err("expected full lowercase SHA-1 revision".into());
        }
    }
    if root.canonicalize()? != root
        || git.read(&["rev-parse", "--show-toplevel"])?
            != format!("{}\n", root.display()).as_bytes()
        || bytes(root, ".git/HEAD")? != format!("{host}\n").as_bytes()
        || bytes(root, MARKER)? != format!("{revision}\n").as_bytes()
        || git.read(&["rev-parse", &format!("{revision}^{{commit}}")])?
            != format!("{revision}\n").as_bytes()
        || git.read(&["write-tree", "--prefix=tools/"])?
            != git.read(&["rev-parse", &format!("{revision}:tools")])?
    {
        return Err("private checkout, detached host or solution source mismatch".into());
    }
    let pins = &BOUND[5..];
    let mut args = vec!["diff", "--cached", "--name-only", host, "--"];
    args.extend_from_slice(pins);
    if !git.read(&args)?.is_empty() {
        return Err("staged producer change".into());
    }
    for (source, paths) in [(revision, &["tools"][..]), (host, pins)] {
        let mut list = vec!["ls-tree", "-rz", source, "--"];
        list.extend_from_slice(paths);
        let entries = git.read(&list)?;
        let mut names = Vec::new();
        let mut expected = Vec::new();
        for row in entries.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let (header, name) = std::str::from_utf8(row)?
                .split_once('\t')
                .ok_or("invalid ls-tree")?;
            let (mode, oid) = header.split_once(" blob ").ok_or("expected a blob")?;
            if !(pins.contains(&name) || name.starts_with("tools/")) || name.contains("/../") {
                return Err("unexpected source path".into());
            }
            let path = root.join(name);
            let meta = path.symlink_metadata()?;
            let actual = if meta.permissions().mode() & 0o111 == 0 {
                "100644"
            } else {
                "100755"
            };
            if !meta.is_file() || mode != actual || path.canonicalize()? != path {
                return Err(format!("wrong type or mode for {name}").into());
            }
            names.push(name);
            expected.push(oid);
        }
        if names.is_empty() || (source == host && !pins.iter().all(|p| names.contains(p))) {
            return Err("incomplete producer inputs".into());
        }
        for (files, hashes) in names.chunks(128).zip(expected.chunks(128)) {
            let mut args = vec!["hash-object", "--no-filters", "--"];
            args.extend_from_slice(files);
            if git.read(&args)? != format!("{}\n", hashes.join("\n")).as_bytes() {
                return Err(format!("source differs from {source} near {}", files[0]).into());
            }
        }
    }
    Ok(())
}

pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn binding(
    root: &Path,
    input: &[u8; 32],
    code: u8,
    stderr: &[u8],
    stdout: &[u8],
) -> Result<String> {
    let mut parts = vec![
        "filemap-conform".to_string(),
        root.to_str().ok_or("non-UTF8 solution root")?.to_string(),
    ];
    for file in BOUND {
        parts.push(digest(&bytes(root, file)?));
    }
    let fields = [
        input.iter().map(|b| format!("{b:02x}")).collect(),
        code.to_string(),
        digest(stderr),
        digest(stdout),
    ];
    parts.extend_from_slice(&fields);
    Ok(format!(
        "{}:{}",
        fields.join(":"),
        digest(parts.join("\0").as_bytes())
    ))
}

use std::io::{self, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus, Output};

fn exit_code(status: ExitStatus) -> u8 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)) as u8
}

fn unchanged(before: &[u8; 32], observed: Result<[u8; 32]>) -> bool {
    match observed {
        Ok(after) if policy::same_input(before, &after) => true,
        Ok(_) => {
            eprintln!("contributor solution inputs changed");
            false
        }
        Err(e) => {
            eprintln!("cannot confirm solution inputs: {e}");
            false
        }
    }
}

/// The test receives only the outcome produced inside this call. Keep the
/// original streams even if no binding can be issued for this checkout.
pub fn dispatch(
    root: &Path,
    mut observe: impl FnMut() -> Result<[u8; 32]>,
    check: impl FnOnce(&mut Command) -> io::Result<Output>,
    test: impl FnOnce(&mut Command) -> io::Result<ExitStatus>,
) -> Result<u8> {
    let before = observe()?;
    let log = tempfile::Builder::new()
        .prefix("filemap-")
        .tempdir_in(root.join(".git"))?
        .keep();
    eprintln!("Contributor FILEMAP diagnostics: {}", log.display());
    let result = check(Command::new("make").current_dir(root).args([
        "--no-print-directory",
        "-f",
        "Makefile",
        "filemap-conform",
    ]))?;
    let code = exit_code(result.status);
    fs::write(log.join("stdout"), &result.stdout)?;
    fs::write(log.join("stderr"), &result.stderr)?;
    fs::write(log.join("exit"), format!("{code}\n"))?;
    io::stdout().write_all(&result.stdout)?;
    io::stderr().write_all(&result.stderr)?;
    let mut command = Command::new("make");
    command
        .current_dir(root)
        .arg("-C")
        .arg(root.join("tools"))
        .args(["-f", "Makefile", "test"]);
    command.env_remove(STATE);
    // Preserve a failed check, but never run a changed test entry.
    if !unchanged(&before, observe()) {
        return Ok(policy::finish(code, result.stdout.is_empty(), false, 0));
    }
    let bound = match binding(root, &before, code, &result.stderr, &result.stdout) {
        Ok(value) => {
            command.env(STATE, value);
            true
        }
        Err(e) => {
            eprintln!("cannot bind FILEMAP to the current solution: {e}");
            false
        }
    };
    let solution = exit_code(test(&mut command)?);
    let verified = unchanged(&before, observe());
    Ok(policy::finish(
        code,
        result.stdout.is_empty(),
        bound && verified,
        solution,
    ))
}
