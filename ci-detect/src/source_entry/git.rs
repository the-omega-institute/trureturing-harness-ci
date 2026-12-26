use super::{
    Result,
    process::{self, GIT_LIMIT, GIT_SECONDS, Output},
    snapshot::{self, Snapshot},
};
use crate::{
    git_batch, git_inventory, git_projection, git_records,
    git_release::{self, Changes},
    policy,
};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Read},
    path::Path,
    sync::{Arc, atomic::AtomicUsize},
};
pub(super) const PIN: &str = "Meta/tools-release.json";
const OTHERS: &[&str] = &["ls-files", "--others", "--exclude-standard", "-z"];
const TREE_UTF8: &str = "git tree emitted invalid UTF-8";
const BATCH_UTF8: &str = "invalid UTF-8 in Git batch header";

fn inventory_error(code: i32) -> &'static str {
    match code {
        -2 => "git inventory contains invalid UTF-8",
        -5 => "git diff emitted invalid name-status metadata",
        _ => "invalid native Git inventory",
    }
}

fn run<T: Send>(
    root: &Path,
    args: &[&str],
    input: &[u8],
    read: impl FnOnce(BufReader<process::Reader<'_>>) -> Result<T> + Send,
) -> std::result::Result<Output<T>, process::Failure> {
    let capture = match args {
        ["ls-tree" | "cat-file", ..] | ["ls-files", "--stage", ..] => {
            process::Capture::Streaming(GIT_LIMIT)
        }
        _ => process::Capture::Bounded(GIT_LIMIT),
    };
    process::run_detailed(root, "git", args, input, GIT_SECONDS, capture, read)
}
fn gateway_error(args: &[&str], detail: String) -> String {
    // GitStreaming lets DecoderFallbackException escape without wrapping it.
    if matches!(detail.as_str(), TREE_UTF8 | BATCH_UTF8) {
        return detail;
    }
    let kind = if detail.starts_with("git timed out") {
        "timeout"
    } else {
        "process"
    };
    format!(
        "Git infrastructure failure: git {} [{kind}, detail: {detail}]",
        args.join(" ")
    )
}

fn gateway<T: Send>(
    root: &Path,
    args: &[&str],
    input: &[u8],
    probe: bool,
    read: impl FnOnce(BufReader<process::Reader<'_>>) -> Result<T> + Send,
) -> Result<Output<T>> {
    gateway_result(args, probe, run(root, args, input, read))
}

fn gateway_result<T>(
    args: &[&str],
    probe: bool,
    result: std::result::Result<Output<T>, process::Failure>,
) -> Result<Output<T>> {
    let output = result.map_err(|failure| {
        let Some(code) = failure.native_error else {
            return gateway_error(args, failure.detail);
        };
        let kind = match code {
            2 | 3 => "executable-not-found",
            _ => "process",
        };
        format!(
            "Git infrastructure failure: git {} [{kind}, native-error {code}, detail: {}]",
            args.join(" "),
            failure.detail
        )
    })?;
    if output.code == 0 || probe && policy::comparison_probe(output.code) == 1 {
        return Ok(output);
    }
    let err = String::from_utf8_lossy(&output.error);
    let suffix = if err.trim().is_empty() {
        String::new()
    } else {
        format!(", stderr: {}", err.trim())
    };
    Err(format!(
        "Git infrastructure failure: git {} [nonzero-exit, exit {}{suffix}]",
        args.join(" "),
        output.code
    ))
}
fn bytes(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    Ok(gateway(root, args, &[], false, |r| process::bounded(r, GIT_LIMIT))?.data)
}
// A linked worktree's Git directory may be outside the checkout.
fn bare_diff(root: &Path, cwd: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let result = process::run_in(
        (root, cwd),
        "git",
        args,
        &[],
        std::time::Duration::from_secs(GIT_SECONDS),
        process::Capture::Bounded(GIT_LIMIT),
        |r| process::bounded(r, GIT_LIMIT),
    );
    Ok(gateway_result(args, false, result)?.data)
}
// A full author scan must not mistake a subdirectory's relative index for
// the complete surface. Git paths can contain whitespace and non-UTF-8 bytes.
pub(super) fn require_worktree_root(root: &Path) -> Result<()> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let path = bytes(root, &["rev-parse", "--show-toplevel"])?;
    let top = path
        .strip_suffix(b"\n")
        .ok_or("invalid Git worktree root")?;
    let top = Path::new(OsStr::from_bytes(top));
    if !top.is_absolute()
        || top.canonicalize().map_err(|e| e.to_string())?
            != root.canonicalize().map_err(|e| e.to_string())?
    {
        return Err("expected the root of the Git worktree".into());
    }
    Ok(())
}

fn text(root: &Path, args: &[&str]) -> Result<String> {
    Ok(process::strict(&bytes(root, args)?)?.trim().to_owned())
}
fn matches(root: &Path, head: &str) -> Result<bool> {
    for args in [
        &[
            "diff",
            "--cached",
            "--quiet",
            "--no-ext-diff",
            "--no-textconv",
            head,
            "--",
        ][..],
        &[
            "diff",
            "--quiet",
            "--no-ext-diff",
            "--no-textconv",
            head,
            "--",
        ][..],
    ] {
        if gateway(root, args, &[], true, |r| process::bounded(r, GIT_LIMIT))?.code == 1 {
            return Ok(false);
        }
    }
    Ok(true)
}
fn name_status(root: &Path, revision: &str) -> Result<Vec<u8>> {
    let head = text(root, &["rev-parse", "HEAD"])?;
    if matches(root, &head)? {
        let dir = text(root, &["rev-parse", "--absolute-git-dir"])?;
        let status = bare_diff(
            root,
            Path::new(&dir),
            &[
                &format!("--git-dir={dir}"),
                "--bare",
                "diff-tree",
                "--no-commit-id",
                "-r",
                "--name-status",
                "-z",
                "-M",
                "-C",
                "--find-copies-harder",
                revision,
                &head,
                "--",
            ],
        )?;
        if matches(root, &head)? {
            return Ok(status);
        }
    }
    bytes(
        root,
        &[
            "diff",
            "--name-status",
            "-z",
            "-M",
            "-C",
            "--find-copies-harder",
            revision,
            "--",
        ],
    )
}
fn change_paths(data: &[u8]) -> Result<Vec<&str>> {
    git_inventory::untracked(data).map_err(|code| {
        // ReadUntrackedChanges reports the byte offset within the offending field.
        data.split(|&b| b == 0)
            .find_map(|part| process::strict(part).err())
            .unwrap_or_else(|| inventory_error(code).into())
    })
}

pub struct Prepared {
    pub revision: String,
    pub changes: Changes,
    pub retired: Option<Vec<String>>,
    pub git_changes_before_release_expansion: Option<Changes>,
    pub retired_archive: Option<String>,
}

fn inspector_changes(changes: &Changes) -> Result<Option<Changes>> {
    if changes.get(PIN) != Some(&2) {
        return Ok(None);
    }
    // A copy source is provenance. Keep the kinds and original Git order of
    // the remaining paths before the release comparison substitutes members.
    let git: Changes = git_release::changed_paths(changes)
        .map(|path| (path.clone(), changes[path]))
        .collect();
    validate_changes(git.keys())?;
    Ok(Some(git))
}

pub(super) fn prepare_source(
    root: &Path,
    managed: &Path,
    base: &str,
    current: &Snapshot,
) -> Result<Prepared> {
    prepare(root, managed, base, current, false).map(|(prepared, _)| prepared)
}

pub(super) fn prepare_delta(
    root: &Path,
    managed: &Path,
    base: &str,
    current: &Snapshot,
) -> Result<(Prepared, Option<super::delta::Baseline>)> {
    prepare(root, managed, base, current, true)
}

fn prepare(
    root: &Path,
    managed: &Path,
    base: &str,
    current: &Snapshot,
    delta: bool,
) -> Result<(Prepared, Option<super::delta::Baseline>)> {
    if !policy::release_hex(base.as_bytes(), false) {
        return Err("delta requires an explicit 40-hex base commit SHA".into());
    }
    let revision = text(
        root,
        &["rev-parse", "--verify", &format!("{base}^{{commit}}")],
    )?;
    if !policy::protected_commit(base.as_bytes(), revision.as_bytes()) {
        return Err("base must name the commit itself".into());
    }
    let mut changes =
        git_release::status(&name_status(root, &revision)?).map_err(inventory_error)?;
    let mut kept = indexmap::IndexSet::new();
    for path in change_paths(&bytes(root, OTHERS)?)? {
        let (kind, retained) = policy::git_untracked(changes.get(path).copied());
        if retained {
            kept.insert(path.to_owned());
        }
        changes.insert(path.to_owned(), kind);
    }
    if !kept.is_empty() {
        reconcile(root, managed, &revision, kept, &mut changes)?;
    }
    let git_changes_before_release_expansion = inspector_changes(&changes)?;
    let mut baseline = None;
    let retired = if changes.contains_key(PIN) {
        let paths = if delta {
            super::delta::read(root, managed, &revision, current, &changes)?.map(
                |(paths, projection)| {
                    baseline = Some(projection);
                    paths
                },
            )
        } else {
            super::retired::read(root, managed, &revision, current)?
        };
        if let Some(paths) = &paths {
            git_release::retire(&mut changes, paths.iter().cloned());
        } else {
            let release = super::retired::compare_archive(root, managed, &revision)?;
            git_release::replace(&mut changes, release);
        }
        paths
    } else {
        None
    };
    order_and_validate(&mut changes)?;
    let retired_archive = if git_changes_before_release_expansion.is_some() {
        // Prepare also populates RetiredArchive for Inspector. Its independent
        // read can fail even though the selector already accepted the first pin.
        super::retired::archive_digest(root, managed, &revision)?
    } else {
        None
    };
    Ok((
        Prepared {
            revision,
            changes,
            retired,
            git_changes_before_release_expansion,
            retired_archive,
        },
        baseline,
    ))
}

// PreparedRepository validates every final Git delta before reading FILEMAP
// or the caller's manifest, including renames with no release pin.
fn order_and_validate(changes: &mut Changes) -> Result<()> {
    changes.sort_by(|a, _, b, _| a.encode_utf16().cmp(b.encode_utf16()));
    validate_changes(changes.keys())
}

pub(super) fn validate_changes<'a>(paths: impl Iterator<Item = &'a String>) -> Result<()> {
    let mut seen = HashSet::new();
    for path in paths {
        if !git_release::valid(path) {
            return Err(format!(
                "Invalid raw changed path: {path} (Parameter 'entries')"
            ));
        }
        if !seen.insert(snapshot::fold_path(path)) {
            return Err(format!(
                "Duplicate or case-colliding changed path: {path} (Parameter 'entries')"
            ));
        }
    }
    Ok(())
}
fn blob_matches(oid: &str, body: &[u8]) -> bool {
    use sha2::Digest;
    fn git_oid<D: Digest>(body: &[u8]) -> String {
        let id = D::new()
            .chain_update(format!("blob {}\0", body.len()))
            .chain_update(body)
            .finalize();
        id.iter().map(|b| format!("{b:02x}")).collect()
    }
    if oid.len() == 40 {
        git_oid::<sha1::Sha1>(body) == oid
    } else {
        git_oid::<sha2::Sha256>(body) == oid
    }
}

// Only build the retained dictionary after the entire ls-tree call succeeded.
fn retained_entries(
    rows: Vec<Row>,
    kept: &indexmap::IndexSet<String>,
) -> Result<HashMap<String, (String, String)>> {
    let mut originals = HashMap::new();
    for row in rows {
        if let Some(path) = kept.get(&row.path)
            && originals.insert(row.path, (row.mode, row.oid)).is_some()
        {
            return Err(format!(
                "An item with the same key has already been added. Key: {path}"
            ));
        }
    }
    Ok(originals)
}

// An index deletion may leave a nonignored file at the same path. Read it
// again in the scoped snapshot, including raw bytes omitted by projection.
fn reconcile(
    root: &Path,
    managed: &Path,
    revision: &str,
    kept: indexmap::IndexSet<String>,
    changes: &mut Changes,
) -> Result<()> {
    let originals = retained_entries(read_tree(root, revision)?, &kept)?;
    let current = super::snapshot::retained(root, managed, kept.iter())?;
    for (path, file) in current.files {
        if !kept.contains(&path) {
            continue;
        }
        let (mode, oid) = originals
            .get(&path)
            .ok_or_else(|| format!("The given key '{path}' was not present in the dictionary."))?;
        let same_body = blob_matches(oid, file.bytes());
        match policy::release_change(true, true, file.mode == mode, same_body) {
            Some(kind) => {
                changes.insert(path, kind);
            }
            None => {
                changes.shift_remove(&path);
            }
        }
    }
    Ok(())
}

pub(super) struct Row {
    pub path: String,
    pub mode: String,
    pub kind: String,
    pub oid: String,
    pub size: i64,
}
impl Row {
    pub fn valid(&self, tree: bool) -> bool {
        policy::git_entry_mode(
            self.mode == "100644",
            self.mode == "100755",
            self.mode == "120000",
            !tree || self.kind == "blob",
            !tree || self.size >= 0,
        )
    }
}
fn records(mut input: impl BufRead, tree: bool) -> Result<Vec<Row>> {
    let source = if tree { "tree" } else { "index" };
    let mut rows = vec![];
    let mut seen = HashSet::new();
    let mut data = Vec::new();
    loop {
        data.clear();
        if input.read_until(0, &mut data).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let mut row = git_records::Record::default();
        if data.len() > i32::MAX as usize {
            return Err("invalid native Git record result".into());
        }
        let decoded = git_records::decode(tree, &data, 0, &mut row);
        let part = |[offset, len]: [i32; 2]| -> Result<String> {
            std::str::from_utf8(&data[offset as usize..][..len as usize])
                .map(str::to_owned)
                .map_err(|_| format!("git {source} emitted invalid UTF-8"))
        };
        match decoded {
            0 => return Err(format!("git {source} emitted an unterminated entry")),
            -1 => return Err(format!("git {source} emitted invalid metadata")),
            -2 if tree => return Err(TREE_UTF8.into()),
            -2 => return Err("git index emitted invalid UTF-8".into()),
            _ => (),
        }
        let path = part(row.path)?;
        if decoded == -3 || (!tree && !seen.insert(path.clone())) {
            return Err(if tree {
                format!("git tree emitted invalid entry: {path}")
            } else {
                format!("unmerged or duplicate repository entry: {path}")
            });
        }
        rows.push(Row {
            path,
            mode: part(row.mode)?,
            kind: part(row.kind)?,
            oid: part(row.oid)?,
            size: row.size,
        });
    }
    Ok(rows)
}

/// Enumerate a private, unpinned architecture fixture. Each call streams the
/// complete index and reads untracked names, then probes current disk modes.
/// The caller supplies a trusted Git command isolated from the parent index.
pub fn fixture_files(
    root: &Path,
    git: impl Fn() -> std::process::Command,
) -> std::result::Result<Vec<String>, super::FixtureError> {
    fixture_files_typed(root, git).map_err(|error| match error {
        super::FixtureInventoryError::Standard(error) => error,
        super::FixtureInventoryError::DecoderFallback(detail) => {
            super::FixtureError::Invalid(detail)
        }
    })
}

/// As `fixture_files`, preserving strict decoding errors on failed Git stderr.
pub fn fixture_files_typed(
    root: &Path,
    git: impl Fn() -> std::process::Command,
) -> std::result::Result<Vec<String>, super::FixtureInventoryError> {
    fixture_files_until(root, git, None)
}

/// Supervise both inventory commands with the same caller-owned signal flag.
pub fn fixture_files_typed_cancellable(
    root: &Path,
    git: impl Fn() -> std::process::Command,
    cancelled: &AtomicUsize,
) -> std::result::Result<Vec<String>, super::FixtureInventoryError> {
    fixture_files_until(root, git, Some(cancelled))
}

fn fixture_files_until(
    root: &Path,
    git: impl Fn() -> std::process::Command,
    cancelled: Option<&AtomicUsize>,
) -> std::result::Result<Vec<String>, super::FixtureInventoryError> {
    let run = |args: &[&str]| {
        let mut command = git();
        command.args(args);
        command
    };
    let budget = (std::time::Duration::from_secs(GIT_SECONDS), cancelled);
    let tracked = process::run_command(
        root,
        "git",
        || Ok(run(&["ls-files", "--stage", "-z"])),
        &[],
        budget,
        process::Capture::Streaming(GIT_LIMIT),
        |r| records(r, false),
    )?
    .fixture_success("git ls-files --stage failed")?;
    let data = process::run_command(
        root,
        "git",
        || Ok(run(OTHERS)),
        &[],
        budget,
        process::Capture::Bounded(GIT_LIMIT),
        |r| process::bounded(r, GIT_LIMIT),
    )?
    .fixture_success("git command failed")?;
    let untracked = git_inventory::untracked(&data)
        .map_err(|code| inventory_error(code).to_owned())?
        .into_iter()
        .map(str::to_owned)
        .collect();
    let files = snapshot::project(root, None, |_| false, tracked, untracked, None)?.files;
    if let Some((path, _)) = files.iter().find(|(_, f)| f.mode == "120000") {
        return Err(format!(
            "non-regular repository entry {path}: symlink target must exactly match its FILEMAP declaration"
        ).into());
    }
    Ok(files
        .into_keys()
        .filter(|path| root.join(path).is_file())
        .collect())
}

// Index-only clients must not enumerate the working tree.
pub(super) fn tracked_entries(root: &Path, scope: &[String]) -> Result<Vec<Row>> {
    let mut args = vec!["ls-files", "--stage", "-z"];
    args.extend(scope.iter().map(String::as_str));
    run(root, &args, &[], |r| records(r, false))
        .map_err(|e| e.detail)?
        .success("git ls-files --stage failed")
}

pub(super) fn index(root: &Path, paths: Option<Vec<String>>) -> Result<(Vec<Row>, Vec<String>)> {
    let scopes = match paths {
        None => vec![vec![]],
        Some(paths) => {
            git_inventory::literal_scopes(paths).map_err(|_| "invalid native Git scope")?
        }
    };
    let mut tracked = Vec::<Row>::new();
    let mut previous = std::collections::HashMap::<String, usize>::new();
    for scope in &scopes {
        let rows = tracked_entries(root, scope)?;
        if scopes.len() == 1 {
            tracked = rows;
            break;
        }
        for row in rows {
            let i = *previous.entry(row.path.clone()).or_insert(tracked.len());
            if let Some(old) = tracked.get_mut(i) {
                if policy::git_inventory_conflict(true, false, old.mode != row.mode) {
                    return Err(format!(
                        "git index mode changed during enumeration: {}",
                        row.path
                    ));
                }
                *old = row;
            } else {
                tracked.push(row);
            }
        }
    }
    let mut paths = vec![];
    for scope in &scopes {
        let mut args = OTHERS.to_vec();
        args.extend(scope.iter().map(String::as_str));
        let data = run(root, &args, &[], |r| process::bounded(r, GIT_LIMIT))
            .map_err(|e| e.detail)?
            .success("git command failed")?;
        paths.extend(
            git_inventory::untracked(&data)
                .map_err(inventory_error)?
                .into_iter()
                .map(str::to_owned),
        );
    }
    Ok((tracked, paths))
}
fn read_tree(root: &Path, revision: &str) -> Result<Vec<Row>> {
    Ok(gateway(
        root,
        &["ls-tree", "-r", "-l", "-z", revision],
        &[],
        false,
        |r| records(r, true),
    )?
    .data)
}
pub(super) fn tree(root: &Path, revision: &str) -> Result<Vec<Row>> {
    let mut rows = read_tree(root, revision)?;
    rows.sort_by(|a, b| a.path.encode_utf16().cmp(b.path.encode_utf16()));
    validate_rows(&rows)?;
    Ok(rows)
}

fn validate_rows(rows: &[Row]) -> Result<()> {
    for row in rows {
        if !row.valid(true) {
            return Err(format!(
                "protected base has non-regular entry {} ({} {})",
                row.path, row.mode, row.kind
            ));
        }
    }
    Ok(())
}

// Selected reads preserve Git order and validate the complete bounded batch
// after checking the process exit. Only the final projection streams frames.
#[derive(Clone, Copy)]
pub(super) enum ReleaseRead {
    Gateway,
    WithDeclaration,
    Archive,
}

pub(super) fn release_entries(
    reader: ReleaseRead,
    root: &Path,
    managed: &Path,
    revision: &str,
) -> Result<Snapshot> {
    let rows = match reader {
        ReleaseRead::Gateway | ReleaseRead::WithDeclaration => read_tree(root, revision)?,
        ReleaseRead::Archive => run(root, &["ls-tree", "-r", "-l", "-z", revision], &[], |r| {
            records(r, true)
        })
        .map_err(|e| e.detail)?
        .success("git command failed")?,
    };
    let (mut selected, mut rest): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| {
        r.path == "tools"
            || git_release::tool(&r.path)
            || r.path == PIN
            || !matches!(reader, ReleaseRead::Archive)
                && r.path.strip_prefix(PIN).is_some_and(|s| s.starts_with('/'))
            || matches!(reader, ReleaseRead::WithDeclaration)
                && (r.path == super::delta::MAP
                    || r.path
                        .strip_prefix(super::delta::MAP)
                        .is_some_and(|s| s.starts_with('/')))
    });
    if selected.iter().any(|r| r.mode == "120000") {
        let mut seen = HashSet::new();
        let (documents, other): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|r| git_projection::document(&r.path) && seen.insert(r.path.clone()));
        selected.extend(documents);
        rest = other;
    }
    let mut snapshot = Snapshot::default();
    let mut loaded = HashMap::new();
    reader.append(root, selected, &mut loaded, &mut snapshot)?;
    let targets: HashSet<_> = snapshot
        .files
        .iter()
        .filter(|(_, entry)| entry.mode == "120000")
        .filter_map(|(path, entry)| {
            snapshot::referent(path, std::str::from_utf8(entry.bytes()).ok()?)
        })
        .collect();
    if !targets.is_empty() {
        let extra = rest
            .into_iter()
            .filter(|r| {
                let child = r
                    .path
                    .match_indices('/')
                    .any(|(i, _)| targets.contains(&r.path[..i]));
                policy::git_scope_referent(
                    snapshot.files.contains_key(&r.path),
                    targets.contains(&r.path),
                    child,
                )
            })
            .collect();
        reader.append(root, extra, &mut loaded, &mut snapshot)?;
    }
    snapshot.links(managed, None)?;
    Ok(snapshot)
}

impl ReleaseRead {
    fn append(
        self,
        root: &Path,
        rows: Vec<Row>,
        loaded: &mut HashMap<String, Arc<[u8]>>,
        snapshot: &mut Snapshot,
    ) -> Result<()> {
        validate_rows(&rows)?;
        let plan = snapshot::projection(&rows, |_| true)?;
        let mut blobs = vec![None; rows.len()];
        let mut missing = Vec::new();
        let mut limit = 0;
        for &i in &plan.objects {
            let row = &rows[i];
            if let Some(body) = loaded.get(&row.oid) {
                blobs[i] = Some(body.clone());
                continue;
            }
            limit = policy::git_batch_limit(limit, row.size, row.oid.encode_utf16().count() as i32);
            if limit < 0 {
                return Err("revision snapshot exceeds the supported batch size".into());
            }
            missing.push((i, row.oid.as_bytes(), true));
        }
        if !missing.is_empty() {
            let (request, objects) = policy::snapshot::batch(&missing);
            let args = ["cat-file", "--batch"];
            let result = process::run_detailed(
                root,
                "git",
                &args,
                &request,
                GIT_SECONDS,
                process::Capture::Bounded(limit as usize),
                |reader| process::bounded(reader, limit as usize),
            );
            let bytes = match self {
                ReleaseRead::Gateway | ReleaseRead::WithDeclaration => {
                    gateway_result(&args, false, result)?.data
                }
                ReleaseRead::Archive => result
                    .map_err(|e| e.detail)?
                    .success("git command failed")?,
            };
            selected_frames(&bytes, &rows, &objects, &mut blobs)?;
        }
        for &i in &plan.objects {
            let body = blobs[i].as_ref().ok_or("missing projected object")?;
            loaded.insert(rows[i].oid.clone(), body.clone());
        }
        snapshot.append(rows, plan, &blobs)
    }
}

fn selected_frames(
    mut bytes: &[u8],
    rows: &[Row],
    objects: &[usize],
    blobs: &mut [Option<Arc<[u8]>>],
) -> Result<()> {
    for &i in objects {
        let row = &rows[i];
        let (length, start) = git_batch::frame(
            bytes,
            &row.oid.encode_utf16().collect::<Vec<_>>(),
            row.size,
            false,
            true,
        )
        .map_err(|code| match code {
            -2 => BATCH_UTF8.to_owned(),
            _ => format!(
                "git cat-file --batch emitted invalid data for object {}",
                row.oid
            ),
        })?;
        let end = start + length as usize;
        blobs[i] = Some(Arc::from(&bytes[start..end]));
        bytes = &bytes[end + 1..];
    }
    if !policy::git_batch_boundary(true, true, bytes.first().map_or(-1, |&b| b.into())) {
        return Err("git cat-file --batch emitted trailing data".into());
    }
    Ok(())
}

type Bodies = Vec<Option<Arc<[u8]>>>;
fn frames(mut input: impl BufRead, rows: &[Row], objects: &[usize]) -> Result<Bodies> {
    let mut bodies = vec![None; rows.len()];
    let mut header = Vec::new();
    for &index in objects {
        let row = &rows[index];
        let invalid = || {
            format!(
                "git cat-file --batch emitted invalid data for object {}",
                row.oid
            )
        };
        header.clear();
        input
            .by_ref()
            .take(257)
            .read_until(b'\n', &mut header)
            .map_err(|e| e.to_string())?;
        let (size, _) = git_batch::frame(
            &header,
            &row.oid.encode_utf16().collect::<Vec<_>>(),
            row.size,
            true,
            true,
        )
        .map_err(|code| match code {
            -2 => BATCH_UTF8.into(),
            -3 => format!(
                "revision file exceeds the supported body size: {}",
                row.path
            ),
            _ => invalid(),
        })?;
        let mut bytes = vec![0; size as usize];
        input.read_exact(&mut bytes).map_err(|_| invalid())?;
        let mut next = [0];
        let complete = input.read(&mut next).map_err(|e| e.to_string())? == 1;
        if !policy::git_batch_boundary(false, complete, next[0].into()) {
            return Err(invalid());
        }
        bodies[index] = Some(Arc::from(bytes));
    }
    let mut byte = [0];
    let next = if input.read(&mut byte).map_err(|e| e.to_string())? == 0 {
        -1
    } else {
        byte[0].into()
    };
    if !policy::git_batch_boundary(true, true, next) {
        return Err("git cat-file --batch emitted trailing data".into());
    }
    Ok(bodies)
}
pub(super) fn batch(
    root: &Path,
    rows: &[Row],
    plan: &crate::git_projection::ProjectionPlan,
) -> Result<Bodies> {
    if plan.objects.is_empty() {
        return Ok(vec![None; rows.len()]);
    }
    if plan.objects != plan.retain {
        return Err("invalid native source projection".into());
    }
    Ok(gateway(
        root,
        &["cat-file", "--batch"],
        plan.request.as_bytes(),
        false,
        |r| frames(r, rows, &plan.objects),
    )?
    .data)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_preserves_git_changes_before_member_substitution() {
        let mut changes = Changes::from([
            ("tools/z.lean".into(), 1),
            ("copy.lean".into(), 3),
            ("a.lean".into(), 0),
        ]);
        assert!(inspector_changes(&changes).unwrap().is_none());
        changes.insert(PIN.into(), 2);
        let git = inspector_changes(&changes).unwrap().unwrap();
        git_release::retire(&mut changes, ["tools/old.lean".into()]);
        assert_eq!(
            git.iter()
                .map(|(k, v)| (k.as_str(), *v))
                .collect::<Vec<_>>(),
            [("tools/z.lean", 1), ("a.lean", 0), (PIN, 2)]
        );
        assert!(!changes.contains_key("tools/z.lean"));
        changes.insert("A.lean".into(), 1);
        assert!(inspector_changes(&changes).is_err());
    }

    #[test]
    fn selected_reads_share_bodies_and_keep_first_representatives_in_git_order() {
        let rows = records(&b"100644 blob z 1\ttools/z\x00100755 blob a 1\ttools/a\x00100644 blob z 1\tMeta/tools-release.json\0"[..], true).unwrap();
        let plan = snapshot::projection(&rows, |_| true).unwrap();
        assert_eq!(plan.request, "z\na\n");
        let mut blobs = vec![None; rows.len()];
        selected_frames(
            b"z blob 1\nZ\na blob 1\nA\n",
            &rows,
            &plan.objects,
            &mut blobs,
        )
        .unwrap();
        assert!(blobs[2].is_none());
        let mut previous = Snapshot::default();
        previous.append(rows, plan, &blobs).unwrap();
        assert_eq!(previous.files[PIN].bytes(), b"Z");
        assert!(Arc::ptr_eq(
            previous.files[PIN].body.as_ref().unwrap(),
            previous.files["tools/z"].body.as_ref().unwrap()
        ));
        assert_eq!(previous.files["tools/a"].mode, "100755");
    }

    #[test]
    fn selected_frames_validate_each_boundary_and_recover() {
        let rows = records(&b"100644 blob x 1\ttools/a\0"[..], true).unwrap();
        let mut blobs = vec![None];
        let mut parse = |bytes: &[u8]| selected_frames(bytes, &rows, &[0], &mut blobs);
        assert_eq!(parse(b"x blob \xff\n").unwrap_err(), BATCH_UTF8);
        assert_eq!(
            parse(b"x blob 1\nZ\n?").unwrap_err(),
            "git cat-file --batch emitted trailing data"
        );
        for bytes in [
            b"x blob 1\nZ".as_slice(),
            b"x blob 1\nZ!",
            b"x blob 3\nZ\n",
            b"y blob 1\nZ\n",
        ] {
            assert_eq!(
                parse(bytes).unwrap_err(),
                "git cat-file --batch emitted invalid data for object x"
            );
        }
        parse(b"x blob 1\nZ\n").unwrap();
        assert_eq!(blobs[0].as_deref(), Some(&b"Z"[..]));
    }

    #[test]
    fn git_start_failures_keep_the_gateway_code_and_plain_index_detail() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
            process::Command,
        };

        // Give only the fixture process an isolated PATH. No real Git runs.
        const FIXTURE: &str = "fixture-git-start";
        if std::env::args().next_back().as_deref() != Some(FIXTURE) {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let paths = std::env::join_paths([root.join("first"), root.join("second")]).unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), FIXTURE])
                .current_dir(&root)
                .env("PATH", paths)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            assert!(dir.path().join("first/git").exists());
            return;
        }

        let base = std::env::current_dir().unwrap();
        let root = base.join("checkout");
        fs::create_dir(&root).unwrap();
        fs::create_dir("first").unwrap();
        let git = base.join("first/git");
        let missing = format!(
            "An error occurred trying to start process 'git' with working directory '{}'. No such file or directory",
            root.display()
        );
        let verify = ["rev-parse", "HEAD"];
        let expected = format!(
            "Git infrastructure failure: git rev-parse HEAD [executable-not-found, native-error 2, detail: {missing}]"
        );
        assert_eq!(index(&root, None).err().unwrap(), missing);
        assert_eq!(bytes(&root, &verify).unwrap_err(), expected);
        assert_eq!(
            read_tree(&root, "base").err().unwrap(),
            format!(
                "Git infrastructure failure: git ls-tree -r -l -z base [executable-not-found, native-error 2, detail: {missing}]"
            )
        );

        fs::write(&git, "#!/bin/sh\nprintf recovered").unwrap();
        assert_eq!(bytes(&root, &verify).unwrap_err(), expected);
        fs::create_dir("second").unwrap();
        fs::write("second/git", "#!/bin/sh\nprintf fallback").unwrap();
        fs::set_permissions("second/git", fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(bytes(&root, &verify).unwrap(), b"fallback");

        fs::write(&git, []).unwrap();
        fs::set_permissions(&git, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            bytes(&root, &verify).unwrap_err(),
            format!(
                "Git infrastructure failure: git rev-parse HEAD [process, native-error 8, detail: An error occurred trying to start process '{}' with working directory '{}'. Exec format error]",
                git.display(),
                root.display()
            )
        );
        fs::write(&git, "#!/bin/sh\nprintf recovered").unwrap();
        assert_eq!(
            bytes(&git, &verify).unwrap_err(),
            format!(
                "Git infrastructure failure: git rev-parse HEAD [process, native-error 20, detail: An error occurred trying to start process '{0}' with working directory '{0}'. Not a directory]",
                git.display()
            )
        );
        assert_eq!(bytes(&root, &verify).unwrap(), b"recovered");

        // A checkout file is data when it is not on the selected path.
        let local = root.join("git");
        fs::write(&local, b"fixture").unwrap();
        fs::set_permissions(&local, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(bytes(&root, &verify).unwrap(), b"recovered");
        fs::remove_file(&git).unwrap();
        symlink(&local, &git).unwrap();
        let denied = format!(
            "An error occurred trying to start process '{}' with working directory '{}'. Permission denied",
            git.display(),
            root.display()
        );
        assert_eq!(index(&root, None).err().unwrap(), denied);
        assert_eq!(
            bytes(&root, &verify).unwrap_err(),
            format!(
                "Git infrastructure failure: git rev-parse HEAD [process, native-error 13, detail: {denied}]"
            )
        );
        assert_eq!(fs::read(&local).unwrap(), b"fixture");
        let metadata = base.join("metadata");
        fs::create_dir(&metadata).unwrap();
        let error = bare_diff(&root, &metadata, &["--bare", "diff-tree"]).unwrap_err();
        assert!(error.contains("[process, native-error 13,"));
        assert!(error.contains(&format!("working directory '{}'", metadata.display())));
        fs::remove_file(&git).unwrap();
        symlink("../second/git", &git).unwrap();
        assert_eq!(bytes(&root, &verify).unwrap(), b"fallback");
    }

    #[test]
    fn retained_duplicates_follow_complete_tree_parsing_and_tree_order() {
        let kept = indexmap::IndexSet::from(["a".to_owned(), "z".to_owned()]);
        let read = |bytes: &[u8]| retained_entries(records(bytes, true)?, &kept);
        let mut data = b"100644 blob x 1\tA\0".repeat(2);
        data.extend_from_slice(b"100644 blob x 1\tz\0");
        assert_eq!(read(&data).unwrap().len(), 1);
        data.extend_from_slice(b"100644 blob x 1\ta\0");
        data.extend_from_slice(b"100644 blob x 1\tz\0");
        data.extend_from_slice(b"100644 blob x 1\ta\0");
        assert_eq!(
            read(&data).unwrap_err(),
            "An item with the same key has already been added. Key: z"
        );
        data.extend_from_slice(b"broken");
        assert_eq!(
            read(&data).unwrap_err(),
            "git tree emitted an unterminated entry"
        );
    }

    #[test]
    fn inventory_errors_and_change_path_offsets_are_distinct() {
        assert_eq!(
            git_release::status(b"D\0")
                .map_err(inventory_error)
                .unwrap_err(),
            "git diff emitted invalid name-status metadata"
        );
        let paths = b"ok\0\0bad\xff\0";
        assert_eq!(
            git_release::status(paths)
                .map_err(inventory_error)
                .unwrap_err(),
            "git inventory contains invalid UTF-8"
        );
        assert_eq!(
            git_inventory::untracked(paths)
                .map_err(inventory_error)
                .unwrap_err(),
            "git inventory contains invalid UTF-8"
        );
        assert_eq!(
            change_paths(paths).unwrap_err(),
            "Unable to translate bytes [FF] at index 3 from specified code page to Unicode."
        );
        assert_eq!(change_paths(b"a\0\0b").unwrap(), ["a", "b"]);
    }

    #[test]
    fn streaming_only_propagates_decoder_failures_unwrapped() {
        let args = ["ls-tree", "-r", "-l", "-z", "base"];
        let tree_error = |bytes: &[u8]| gateway_error(&args, records(bytes, true).err().unwrap());
        assert_eq!(
            tree_error(b"100644 blob x 1\tbad\xff\0"),
            "git tree emitted invalid UTF-8"
        );
        assert_eq!(
            tree_error(b"broken\0"),
            "Git infrastructure failure: git ls-tree -r -l -z base [process, detail: git tree emitted invalid metadata]"
        );
        let rows = records(&b"100644 blob x 1\ta\0"[..], true).unwrap();
        let error = frames(&b"x blob \xff\n"[..], &rows, &[0]).unwrap_err();
        assert_eq!(
            gateway_error(&["cat-file", "--batch"], error),
            "invalid UTF-8 in Git batch header"
        );
    }

    #[test]
    fn compares_git_blob_identities_including_binary_content() {
        for oid in [
            "20b5be91886d0b6f26dc98a225c0dac05fe2c86e",
            "156f8d6ce2159c6f8d083e1e0386671ea6672a4af651e5998b11d02697a40647",
        ] {
            assert!(blob_matches(oid, b"a\0b"));
            assert!(!blob_matches(oid, b"a\0b\n"));
        }
    }

    #[test]
    fn index_deletions_reconcile_actual_mode_and_unprojected_bytes() {
        use std::{fs, os::unix::fs::PermissionsExt, process::Command};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(root)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{:?}: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(&["init", "-q", "--object-format=sha1"]);
        let path = "docs/develop/theory/old[1].txt";
        fs::create_dir_all(root.join("docs/develop/theory")).unwrap();
        for p in [path, "changed", "mode", "absent"] {
            fs::write(root.join(p), b"bytes\r\n").unwrap();
            fs::set_permissions(root.join(p), fs::Permissions::from_mode(0o644)).unwrap();
        }
        git(&["add", "--", "."]);
        git(&[
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "user.name=Fixture",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "base",
        ]);
        let base = git(&["rev-parse", "HEAD"]);
        git(&["rm", "--cached", "-r", "--", "."]);
        fs::write(root.join("changed"), b"bytes\n").unwrap();
        fs::set_permissions(root.join("mode"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_file(root.join("absent")).unwrap();
        let current = Snapshot::default();
        let prepare = || prepare_source(root, root, &base, &current).unwrap().changes;
        let changes = prepare();
        assert_eq!(changes.len(), 3);
        assert_eq!(changes["changed"], 1);
        assert_eq!(changes["mode"], 1);
        assert_eq!(changes["absent"], 2);
        assert!(!changes.contains_key(path));
        let manifest = root.join(".git/paths");
        let read = || {
            let prepared = prepare_source(root, root, &base, &current).unwrap();
            super::super::read_changed_paths(&manifest, Some(&prepared), |_| unreachable!())
        };
        fs::write(&manifest, b"mode\0absent\0changed\0").unwrap();
        assert_eq!(read().unwrap(), ["mode", "absent", "changed"]);
        fs::write(root.join(path), b"\0").unwrap();
        assert_eq!(prepare()[path], 1);
        assert_eq!(
            read().unwrap_err(),
            "changed-path manifest differs from the protected-base delta"
        );
        fs::write(&manifest, format!("mode\0{path}\0absent\0changed\0")).unwrap();
        assert_eq!(read().unwrap(), ["mode", path, "absent", "changed"]);
    }

    #[test]
    fn case_only_renames_fail_in_ordinal_order_without_a_pin() {
        for data in [b"R100\0A.txt\0a.txt\0", b"R100\0a.txt\0A.txt\0"] {
            let mut changes = git_release::status(data).unwrap();
            assert_eq!(
                order_and_validate(&mut changes).unwrap_err(),
                "Duplicate or case-colliding changed path: a.txt (Parameter 'entries')"
            );
        }
        let mut changes = git_release::status(b"R100\0A.txt\0b.txt\0").unwrap();
        order_and_validate(&mut changes).unwrap();
    }

    #[test]
    fn verifies_record_and_frame_boundaries() {
        let rows = records(&b"100644 blob abc      3\tfile\0"[..], true).unwrap();
        assert!(records(&b"100644 abc 0\tpath"[..], false).is_err());
        assert!(records(&b"100644 abc 0\tx\x00100644 abc 0\tx\0"[..], false).is_err());
        for bad in [
            "def blob 3\nabc\n",
            "abc blob 3\nab",
            "abc blob 3\nabc#",
            "abc blob 3\nabc\nx",
        ] {
            assert!(frames(bad.as_bytes(), &rows, &[0]).is_err());
        }
        assert_eq!(
            &**frames(&b"abc blob 3\nabc\n"[..], &rows, &[0]).unwrap()[0]
                .as_ref()
                .unwrap(),
            b"abc"
        );
    }

    fn plane_snapshot(rows: &[(&str, &str)], files: &[(&str, &str)]) -> Snapshot {
        let mut map = String::from("schema_version = 2\n");
        for (pattern, plane) in rows {
            map.push_str(&format!(
                "[[files]]\npattern = '{pattern}'\nadmission_plane = '{plane}'\n"
            ));
        }
        let mut data = Snapshot::default();
        let root = ("Meta/FILEMAP.toml", map.as_str());
        for (path, text) in std::iter::once(root).chain(files.iter().copied()) {
            data.files.insert(
                path.into(),
                snapshot::Entry {
                    body: Some(text.as_bytes().into()),
                    identity: None,
                    mode: "100644",
                },
            );
        }
        data
    }

    #[test]
    fn admission_plane_classifies_only_the_copy_destination() {
        use super::super::manifest::plane;

        let mut changes =
            git_release::status(b"C100\0judge/source.txt\0content/copy.txt\0").unwrap();
        order_and_validate(&mut changes).unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes["judge/source.txt"], 3);
        assert_eq!(changes["content/copy.txt"], 0);

        let rows = [("content/**", "content"), ("judge/**", "judge")];
        let files = [
            ("judge/source.txt", "copy source\n"),
            ("content/copy.txt", "copy source\n"),
        ];
        let mut observed = vec![];
        let mut check = |rows: &[(&str, &str)]| {
            let base = plane_snapshot(rows, &files[..1]);
            let current = plane_snapshot(rows, &files);
            plane(&current, &base, &changes, &mut observed)
        };
        assert_eq!(
            check(&rows[1..]).unwrap_err(),
            "changed path must match exactly one FILEMAP entry; path=content/copy.txt matches=0 manifest=candidate"
        );
        check(&rows).unwrap();
        assert!(observed.is_empty());
    }

    #[test]
    fn admission_plane_uses_both_maps_for_a_rename_with_a_filemap_change() {
        use super::super::manifest::plane;

        let mut changes = git_release::status(
            b"M\0Meta/FILEMAP.toml\0R100\0judge/source.txt\0content/destination.txt\0",
        )
        .unwrap();
        order_and_validate(&mut changes).unwrap();
        assert_eq!(changes.len(), 3);
        assert_eq!(changes["Meta/FILEMAP.toml"], 1);
        assert_eq!(changes["judge/source.txt"], 2);
        assert_eq!(changes["content/destination.txt"], 0);

        let map = ("Meta/FILEMAP.toml", "judge");
        let source = ("judge/source.txt", "renamed component\n");
        let destination = ("content/destination.txt", "renamed component\n");
        let base = plane_snapshot(&[map, (source.0, "judge")], &[source]);
        let current = plane_snapshot(&[map, (destination.0, "content")], &[destination]);
        let mut observed = vec![];
        // FILEMAP itself contributes judge even if the deleted source is skipped.
        let missing = plane_snapshot(&[map], &[source]);
        assert_eq!(
            plane(&current, &missing, &changes, &mut observed).unwrap_err(),
            "changed path must match exactly one FILEMAP entry; path=judge/source.txt matches=0 manifest=protected-base"
        );
        let missing = plane_snapshot(&[map], &[destination]);
        assert_eq!(
            plane(&missing, &base, &changes, &mut observed).unwrap_err(),
            "changed path must match exactly one FILEMAP entry; path=content/destination.txt matches=0 manifest=candidate"
        );
        let missing = plane_snapshot(&[(destination.0, "content")], &[destination]);
        assert_eq!(
            plane(&missing, &base, &changes, &mut observed).unwrap_err(),
            "changed path must match exactly one FILEMAP entry; path=Meta/FILEMAP.toml matches=0 manifest=candidate"
        );
        assert!(observed.is_empty());
        plane(&current, &base, &changes, &mut observed).unwrap();
        assert_eq!(observed.len(), 1);
        let row = &observed[0];
        assert_eq!((row.rule, row.severity, row.effect), (29, 1, 0));
        assert_eq!(row.title, "Admission plane partition");
        assert_eq!(
            row.path.0,
            Some("Meta/FILEMAP.toml".encode_utf16().collect())
        );
        let message = "ADMISSION-PLANE-MIXED: judge and content paths are submitted together; all ordinary validation still applies";
        assert_eq!(row.message.0, Some(message.encode_utf16().collect()));
    }

    fn record_fields(row: &Row) -> (&str, &str, &str, &str, i64) {
        (&row.mode, &row.kind, &row.oid, &row.path, row.size)
    }

    #[test]
    fn single_byte_records_preserve_utf8_and_framing_after_decoder_failure() {
        let oid = "1111111111111111111111111111111111111111";
        let path = "nested/𐀀字\tname\n.txt";
        for (tree, source, header, expected) in [
            (
                false,
                "index",
                format!("120000 {oid} 0"),
                ("120000", "", oid, path, -1),
            ),
            (
                true,
                "tree",
                format!("100755 blob {oid} 42"),
                ("100755", "blob", oid, path, 42),
            ),
        ] {
            let read = |data: &[u8]| records(BufReader::with_capacity(1, data), tree);
            let kind = if tree { "blob " } else { "" };
            let mut invalid = format!("100644 {kind}{oid} 0\t").into_bytes();
            invalid.extend([0xff, 0]);
            assert_eq!(
                read(&invalid).err().unwrap(),
                format!("git {source} emitted invalid UTF-8")
            );
            let rows = read(format!("{header}\t{path}\0").as_bytes()).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(record_fields(&rows[0]), expected);
        }
    }

    #[test]
    fn fragmented_records_reject_the_bad_row_after_a_valid_prefix_and_recover() {
        let index_metadata = "git index emitted invalid metadata";
        let conflict = "unmerged or duplicate repository entry: file";
        let tree_metadata = "git tree emitted invalid metadata";
        let size = "git tree emitted invalid entry: file";
        for (is_tree, bad, expected) in [
            (false, "invalid\0", index_metadata),
            (false, "100644 oid 1\tfile\0", conflict),
            (
                false,
                concat!("100644 oid 0\tfile\0", "100755 oid 0\tfile\0"),
                conflict,
            ),
            (
                false,
                "100644 oid 0\tfile",
                "git index emitted an unterminated entry",
            ),
            (false, "\0", index_metadata),
            (true, "invalid\0", tree_metadata),
            (
                true,
                "100644 blob oid 0\t../escape\0",
                "git tree emitted invalid entry: ../escape",
            ),
            (true, "100644 blob oid -1\tfile\0", size),
            (true, "100644 blob oid +1\tfile\0", size),
            (true, "100644 blob oid 9223372036854775808\tfile\0", size),
            (
                true,
                "100644 blob oid 0\tfile",
                "git tree emitted an unterminated entry",
            ),
            (true, "\0", tree_metadata),
        ] {
            let header = if is_tree {
                "100644 blob oid 0"
            } else {
                "100644 oid 0"
            };
            let read = |tail: &str| {
                let bytes = format!("{header}\tfirst\0{tail}");
                records(BufReader::with_capacity(3, bytes.as_bytes()), is_tree)
            };
            assert_eq!(read(bad).err().unwrap(), expected, "{bad:?}");
            let rows = read(&format!("{header}\tfile\0")).unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(
                (rows[0].path.as_str(), rows[1].path.as_str()),
                ("first", "file")
            );
        }
    }

    #[test]
    fn timed_out_index_read_is_not_an_empty_inventory() {
        use std::io;

        struct Timeout;
        impl Read for Timeout {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::TimedOut.into())
            }
        }

        assert_eq!(
            records(BufReader::new(Timeout), false).err().unwrap(),
            io::Error::from(io::ErrorKind::TimedOut).to_string()
        );
        assert!(records(&[][..], false).unwrap().is_empty());
    }

    #[test]
    fn tree_reassembles_a_long_middle_record_between_two_unsized_entries() {
        let path = "x".repeat(96 * 1024);
        let data = format!(
            "160000 commit first -\tmodule\0\
             100644 blob second    42\t{path}\0\
             100755 blob third\ttail\0"
        );
        let rows = records(BufReader::new(data.as_bytes()), true).unwrap();
        assert_eq!(
            rows.iter().map(record_fields).collect::<Vec<_>>(),
            [
                ("160000", "commit", "first", "module", -1),
                ("100644", "blob", "second", path.as_str(), 42),
                ("100755", "blob", "third", "tail", -1),
            ]
        );
    }

    #[test]
    #[ignore = "requires the standalone Git inventory mock"]
    fn git_inventory_command_contract() {
        use std::{env, fs, path::PathBuf, process::Command};
        // Isolate PATH in a fresh copy of this test binary. No other tests
        // should observe the mock, and a missing mock must never fall back to Git.
        let bin = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap()).join("mock-inventory");
        assert!(bin.is_absolute() && bin.join("git").is_file());
        const CHILD: &str = "inventory-mock-child";
        if env::args().next_back().as_deref() != Some(CHILD) {
            let dir = tempfile::tempdir().unwrap();
            let result = Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    std::thread::current().name().unwrap(),
                    CHILD,
                ])
                .current_dir(dir.path())
                .env("PATH", &bin)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(
                fs::read_to_string(dir.path().join("mode")).unwrap(),
                "release"
            );
            return;
        }
        assert_eq!(env::var_os("PATH").unwrap(), bin.as_os_str());
        let root = env::current_dir().unwrap();
        let mode = |name: &str| fs::write(root.join("mode"), name).unwrap();
        let oid = "1".repeat(40);
        let prefix = vec!["p".repeat(200); 21].join("/");
        let last = format!("{prefix}/16999.txt");
        assert_eq!(GIT_LIMIT, 64 * 1024 * 1024);
        assert!(17_000 * prefix.len() > GIT_LIMIT);
        mode("index-fail");
        assert_eq!(
            tracked_entries(&root, &[]).err().unwrap(),
            "index unavailable"
        );
        mode("index");
        {
            let rows = tracked_entries(&root, &["--".into(), ":(glob)**/*.txt".into()]).unwrap();
            assert_eq!(rows.len(), 17_001);
            assert_eq!(rows[16_999].path, last);
            let row = &rows[17_000];
            assert_eq!(row.path, "last.txt");
            assert_eq!(row.mode, "100755");
            assert_eq!(row.oid, oid);
        }

        let batch = root.join("batch");
        let failure = "Git infrastructure failure: git ls-tree -r -l -z fixture [nonzero-exit, exit 128, stderr: tree unavailable]";
        let full = || snapshot::baseline(&root, &root, "fixture", None);
        let release = || release_entries(ReleaseRead::Gateway, &root, &root, "fixture");
        mode("tree-fail");
        assert_eq!(full().err().unwrap(), failure);
        assert_eq!(release().err().unwrap(), failure);

        // A projection keeps the inventory even for paths it never loads.
        mode("tree");
        for (scope, bodies) in [(0, 0), (1, 17_001), (2, 1)] {
            let snapshot = match scope {
                0 => snapshot::projected_baseline(&root, &root, "fixture", None, |_| false),
                1 => full(),
                _ => snapshot::projected_baseline(&root, &root, "fixture", None, |p| {
                    p == "selected.txt"
                }),
            }
            .unwrap();
            assert_eq!(snapshot.files.len(), 17_001);
            assert_eq!(snapshot.inventory.len(), 17_001);
            assert_eq!(snapshot.files[&last].body.is_some(), scope == 1);
            assert_eq!(snapshot.files["selected.txt"].body.is_some(), scope != 0);
            assert_eq!(
                snapshot.files.values().filter(|e| e.body.is_some()).count(),
                bodies
            );
            assert!(snapshot.files.values().all(|e| e.bytes().is_empty()));
            // The mock creates this marker exclusively for a single shared OID.
            if bodies == 0 {
                assert!(!batch.try_exists().unwrap());
            } else {
                fs::remove_file(&batch).unwrap();
            }
        }

        // The issued reader narrows the inventory to the selected release subtree.
        mode("release");
        let snapshot = release().unwrap();
        assert_eq!(snapshot.files.len(), 1);
        assert_eq!(
            snapshot.files["tools/selected.txt"].body.as_deref(),
            Some(b"".as_slice())
        );
        assert!(batch.is_file());
    }

    #[test]
    #[ignore = "requires the standalone Git gateway mock"]
    fn git_gateway_command_contract() {
        use serde_json::{Value, json};
        use std::{env, fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

        const CHILD: &str = "gateway-mock-child";
        const BASE: &str = "1111111111111111111111111111111111111111";
        const HEAD: &str = "2222222222222222222222222222222222222222";
        let runner = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap());
        let bin = runner.join("mock-gateway");
        assert!(bin.is_absolute() && bin.join("git").is_file());
        if env::args().next_back().as_deref() != Some(CHILD) {
            let dir = tempfile::tempdir_in(runner).unwrap();
            let result = Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    std::thread::current().name().unwrap(),
                    CHILD,
                ])
                .current_dir(dir.path())
                .env("PATH", &bin)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(fs::read(dir.path().join("steps.json")).unwrap(), b"[]");
            return;
        }
        assert_eq!(env::var_os("PATH").unwrap(), bin.as_os_str());
        let root = env::current_dir().unwrap();

        fn replay<T>(
            repo: &Path,
            steps: &[Value],
            action: impl FnOnce() -> Result<T>,
        ) -> Result<T> {
            let file = repo.join("steps.json");
            fs::write(&file, serde_json::to_vec(steps).unwrap()).unwrap();
            let result = action();
            let left: Vec<Value> = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
            assert!(
                left.is_empty(),
                "remaining: {left:?}, error: {:?}",
                result.as_ref().err()
            );
            result
        }
        fn prepare(repo: &Path, base: &str, steps: &[Value]) -> Result<Changes> {
            let prepared = replay(repo, steps, || {
                prepare_source(repo, repo, base, &Snapshot::default())
            })?;
            assert_eq!(prepared.revision, base.to_ascii_lowercase());
            assert!(prepared.retired.is_none());
            assert!(prepared.git_changes_before_release_expansion.is_none());
            assert!(prepared.retired_archive.is_none());
            Ok(prepared.changes)
        }
        fn expect(changes: &Changes, expected: &[(&str, u8)]) {
            assert_eq!(
                changes
                    .iter()
                    .map(|(p, k)| (p.as_str(), *k))
                    .collect::<Vec<_>>(),
                expected
            );
        }
        fn output(args: &[&str], text: &str) -> Value {
            json!({"args": args, "stdout": text.as_bytes()})
        }
        let verify = |base: &str, resolved: &str| {
            output(
                &["rev-parse", "--verify", &format!("{base}^{{commit}}")],
                resolved,
            )
        };
        let verified = || verify(BASE, BASE);
        let head = || output(&["rev-parse", "HEAD"], &format!("{HEAD}\n"));
        let cached = |code| {
            json!({
                "args": ["diff", "--cached", "--quiet", "--no-ext-diff", "--no-textconv", HEAD, "--"],
                "code": code
            })
        };
        let worktree = |code| {
            json!({
                "args": ["diff", "--quiet", "--no-ext-diff", "--no-textconv", HEAD, "--"],
                "code": code
            })
        };
        let directory = || output(&["rev-parse", "--absolute-git-dir"], root.to_str().unwrap());
        let object = |status: &str| {
            json!({
                "args": [format!("--git-dir={}", root.display()), "--bare", "diff-tree",
                         "--no-commit-id", "-r", "--name-status", "-z", "-M", "-C",
                         "--find-copies-harder", BASE, HEAD, "--"],
                "stdout": status.as_bytes()
            })
        };
        let diff = |base: &str, status: &str| {
            json!({
                "args": ["diff", "--name-status", "-z", "-M", "-C", "--find-copies-harder", base, "--"],
                "stdout": status.as_bytes()
            })
        };
        let others =
            |paths: &str| output(&["ls-files", "--others", "--exclude-standard", "-z"], paths);
        let clean = |status: &str| {
            vec![
                verified(),
                head(),
                cached(0),
                worktree(0),
                directory(),
                object(status),
            ]
        };

        for base in [
            "",
            "HEAD",
            &BASE[..39],
            &format!("{BASE}0"),
            &format!("{BASE}0123456789abcdef01234567"),
            &format!("{BASE}\n"),
            "012345678901234567890123456789012345678g",
            "012345678901234567890123456789012345678\u{ff11}",
        ] {
            assert_eq!(
                prepare(&root, base, &[]).unwrap_err(),
                "delta requires an explicit 40-hex base commit SHA"
            );
        }
        assert_eq!(
            prepare(&root, HEAD, &[verify(HEAD, BASE)]).unwrap_err(),
            "base must name the commit itself"
        );

        // A worktree diff can refresh the index before Scribe is requested.
        // Model that write separately from the mock's command transcript.
        assert!(!bin.join("dotnet").try_exists().unwrap());
        let missing = format!(
            "cannot start current admission: {}",
            std::io::Error::from_raw_os_error(libc::ENOENT)
        );
        fs::write(root.join("changed"), []).unwrap();
        let index = root.join("mock-index");
        for (command, flag) in [
            ("check-current", "--scope-base"),
            ("check-delta", "--protected-base"),
        ] {
            for base in ["HEAD", BASE] {
                let mut steps = vec![output(&["ls-files", "--stage", "-z"], ""), others("")];
                let (message, expected_index) = if base == BASE {
                    let mut probe = worktree(0);
                    probe["after"] = json!("refresh-index");
                    steps.extend([
                        verified(),
                        head(),
                        cached(0),
                        probe,
                        directory(),
                        object(""),
                    ]);
                    steps.extend([cached(0), worktree(0), others("")]);
                    if command == "check-delta" {
                        steps.push(output(&["ls-tree", "-r", "-l", "-z", BASE], ""));
                    }
                    (missing.as_str(), "refreshed")
                } else {
                    (
                        "delta requires an explicit 40-hex base commit SHA",
                        "original",
                    )
                };
                fs::write(&index, "original").unwrap();
                let args = [command, flag, base, "--changed-paths-from", "changed"]
                    .map(std::ffi::OsString::from);
                let options = crate::source_entry::scoped::parse(&args).unwrap();
                let result = replay(&root, &steps, || {
                    // SAFETY: the child PATH contains only the Git mock. No CLR can load.
                    Ok(unsafe { options.check_installed(&root, &bin, None) })
                })
                .unwrap();
                assert_eq!(result.exit, 2);
                assert!(result.stdout.is_empty());
                assert_eq!(result.stderr, format!("INFRASTRUCTURE_FAILURE {message}\n"));
                assert_eq!(fs::read_to_string(&index).unwrap(), expected_index);
            }
        }

        // Stop at the failing command, including either probe after diff-tree.
        let failure = |mut steps: Vec<Value>, code: u8| {
            let last = steps.last_mut().unwrap();
            last["code"] = json!(code);
            last["stderr"] = json!("  unavailable\r\n".as_bytes());
            let args: Vec<String> = serde_json::from_value(last["args"].clone()).unwrap();
            assert_eq!(
                prepare(&root, BASE, &steps).unwrap_err(),
                format!(
                    "Git infrastructure failure: git {} [nonzero-exit, exit {code}, stderr: unavailable]",
                    args.join(" ")
                )
            );
        };
        failure(vec![verified()], 1);
        failure(vec![verified(), head()], 128);
        failure(vec![verified(), head(), cached(0)], 128);
        failure(vec![verified(), head(), cached(0), worktree(0)], 2);
        failure(
            vec![verified(), head(), cached(0), worktree(0), directory()],
            128,
        );
        failure(clean(""), 1);
        for probes in [vec![cached(0)], vec![cached(0), worktree(0)]] {
            let mut steps = clean("");
            steps.extend(probes);
            failure(steps, 2);
        }
        failure(vec![verified(), head(), cached(1), diff(BASE, "")], 1);
        failure(
            vec![verified(), head(), cached(1), diff(BASE, ""), others("")],
            128,
        );

        let requested = "aBcDeF0123456789abcdef0123456789abcdef01";
        let resolved = "abcdef0123456789abcdef0123456789abcdef01";
        let dirty = [
            verify(requested, &format!(" \t{resolved}\r\n")),
            head(),
            cached(1),
            diff(resolved, ""),
            others(""),
        ];
        assert!(prepare(&root, requested, &dirty).unwrap().is_empty());

        // Compare the supplied commit directly, including a divergent base.
        for (status, expected) in [
            ("", vec![]),
            (
                "M\0tracked.txt\0A\0added.txt\0",
                vec![("added.txt", 0), ("tracked.txt", 1)],
            ),
            (
                "D\0sibling.txt\0A\0candidate.txt\0",
                vec![("candidate.txt", 0), ("sibling.txt", 2)],
            ),
        ] {
            let mut steps = clean(status);
            steps.extend([cached(0), worktree(0), others("")]);
            expect(&prepare(&root, BASE, &steps).unwrap(), &expected);
        }

        // A change on either recheck discards the entire object comparison.
        for probes in [vec![cached(1)], vec![cached(0), worktree(1)]] {
            let mut steps = clean("A\0stale.txt\0");
            steps.extend(probes);
            steps.extend([diff(BASE, "M\0source.txt\0"), others("")]);
            expect(&prepare(&root, BASE, &steps).unwrap(), &[("source.txt", 1)]);
        }

        let from_head = [
            head(),
            cached(0),
            worktree(1),
            diff("HEAD", "M\0tracked.txt\0"),
        ];
        assert_eq!(
            replay(&root, &from_head, || name_status(&root, "HEAD")).unwrap(),
            b"M\0tracked.txt\0"
        );
        let working = [
            verify(HEAD, HEAD),
            head(),
            cached(0),
            worktree(1),
            diff(HEAD, "M\0tracked.txt\0"),
            others("untracked.txt\0"),
        ];
        expect(
            &prepare(&root, HEAD, &working).unwrap(),
            &[("tracked.txt", 1), ("untracked.txt", 0)],
        );
        for (status, expected) in [
            (
                "M\0source.txt\0C069\0source.txt\0copy.txt\0",
                [("copy.txt", 0), ("source.txt", 1)],
            ),
            (
                "M\0source.txt\0R100\0source.txt\0renamed.txt\0",
                [("renamed.txt", 0), ("source.txt", 2)],
            ),
            ("R100\0old.txt\0new.txt\0", [("new.txt", 0), ("old.txt", 2)]),
        ] {
            let steps = [
                verified(),
                head(),
                cached(1),
                diff(BASE, status),
                others(""),
            ];
            expect(&prepare(&root, BASE, &steps).unwrap(), &expected);
        }
        let source = "Meta/Digestion/backfill/d-zcoct/source.toml";
        let copy = "Meta/Digestion/backfill/quantum-rh/source.toml";
        let copied = [
            verified(),
            head(),
            cached(1),
            diff(BASE, &format!("C055\0{source}\0{copy}\0")),
            others(""),
        ];
        let changes = prepare(&root, BASE, &copied).unwrap();
        expect(&changes, &[(source, 3), (copy, 0)]);
        assert_eq!(
            git_release::changed_paths(&changes)
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [copy]
        );

        let linked = root.join("linked candidate");
        fs::create_dir(&linked).unwrap();
        let edited = "A\0copy.txt\0R100\0old.txt\0renamed.txt\0";
        let original = "C095\0source.txt\0copy.txt\0R100\0old.txt\0renamed.txt\0";
        let untracked = || others("untracked.txt\0");
        let additions = [
            ("copy.txt", 0),
            ("old.txt", 2),
            ("renamed.txt", 0),
            ("untracked.txt", 0),
        ];
        let with_source = [
            ("copy.txt", 0),
            ("old.txt", 2),
            ("renamed.txt", 0),
            ("source.txt", 3),
            ("untracked.txt", 0),
        ];
        // A staged change and a reverted working copy both have a dirty index.
        for (status, expected) in [(edited, &additions[..]), (original, &with_source[..])] {
            let steps = [
                verified(),
                head(),
                cached(1),
                diff(BASE, status),
                untracked(),
            ];
            expect(&prepare(&root, BASE, &steps).unwrap(), expected);
        }
        for repo in [&root, &linked] {
            let unstaged = [
                verified(),
                head(),
                cached(0),
                worktree(1),
                diff(BASE, edited),
                untracked(),
            ];
            expect(&prepare(repo, BASE, &unstaged).unwrap(), &additions);

            // Only diff-tree runs in the separate absolute Git directory.
            let mut committed = vec![verified(), head(), cached(0), worktree(0), directory()];
            if repo == &root {
                committed.push(object(original));
            }
            committed.extend([cached(0), worktree(0), untracked()]);
            let changes = if repo == &linked {
                replay(&root, &[object(original)], || {
                    prepare(repo, BASE, &committed)
                })
            } else {
                prepare(repo, BASE, &committed)
            };
            expect(&changes.unwrap(), &with_source);
        }

        // Only rediscovered index deletions are read back from the worktree.
        let removed = "D\0changed.md\0M\0edited.md\0D\0ignored.md\0D\0mode.sh\0D\0retained.md\0";
        let present = "changed.md\0mode.sh\0retained.md\0";
        for path in ["changed.md", "ignored.md", "mode.sh", "retained.md"] {
            fs::write(root.join(path), format!("{path}\n")).unwrap();
        }
        fs::write(root.join("changed.md"), "changed after index removal\n").unwrap();
        fs::set_permissions(root.join("mode.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        let tree = concat!(
            "100644 blob a1fcddb503ca58fa9c0169a6e43adc7afe8a3cee 11\tchanged.md\0",
            "100644 blob e2be7aa9633a36c5c2c4389a6a05e097a30d421e 11\tignored.md\0",
            "100644 blob a022384dfb0b5f34271a54f279072614f1e9e1c9 8\tmode.sh\0",
            "100644 blob e876bad380dcad1e6ce5f357c6f2f4a3eb004761 12\tretained.md\0",
        );
        let scope = [
            "--",
            ":(literal)changed.md",
            ":(literal)mode.sh",
            ":(literal)retained.md",
            "Meta/FILEMAP.toml",
            "Meta/FILEMAP.*.toml",
        ];
        let scoped = |prefix: &[&str], data: &str| output(&[prefix, &scope].concat(), data);
        let steps = [
            verify(HEAD, HEAD),
            head(),
            cached(1),
            diff(HEAD, removed),
            others(present),
            output(&["ls-tree", "-r", "-l", "-z", HEAD], tree),
            scoped(&["ls-files", "--stage", "-z"], ""),
            scoped(
                &["ls-files", "--others", "--exclude-standard", "-z"],
                present,
            ),
        ];
        expect(
            &prepare(&root, HEAD, &steps).unwrap(),
            &[
                ("changed.md", 1),
                ("edited.md", 1),
                ("ignored.md", 2),
                ("mode.sh", 1),
            ],
        );
        fs::write(root.join("changed.md"), "changed.md\n").unwrap();
        fs::set_permissions(root.join("mode.sh"), fs::Permissions::from_mode(0o644)).unwrap();
        expect(
            &prepare(&root, HEAD, &steps).unwrap(),
            &[("edited.md", 1), ("ignored.md", 2)],
        );
    }

    #[test]
    #[ignore = "requires the standalone Git gateway mock"]
    fn git_projection_command_contract() {
        use serde_json::{Value, json};
        use std::{env, fs, path::PathBuf, process::Command};

        const CHILD: &str = "projection-mock-child";
        let runner = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap());
        let bin = runner.join("mock-gateway");
        assert!(bin.is_absolute() && bin.join("git").is_file());
        if env::args().next_back().as_deref() != Some(CHILD) {
            let dir = tempfile::tempdir_in(runner).unwrap();
            let result = Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    std::thread::current().name().unwrap(),
                    CHILD,
                ])
                .current_dir(dir.path())
                .env("PATH", &bin)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(fs::read(dir.path().join("steps.json")).unwrap(), b"[]");
            return;
        }
        assert_eq!(env::var_os("PATH").unwrap(), bin.as_os_str());
        let root = env::current_dir().unwrap();
        let replay = |steps: &[Value], read: &dyn Fn() -> Result<Snapshot>| {
            let file = root.join("steps.json");
            fs::write(&file, serde_json::to_vec(steps).unwrap()).unwrap();
            let result = read();
            assert_eq!(
                fs::read(file).unwrap(),
                b"[]",
                "{:?}",
                result.as_ref().err()
            );
            result
        };
        let list =
            |tree: &str| json!({"args":["ls-tree","-r","-l","-z","base"],"stdout":tree.as_bytes()});
        let batch = |ids: &str, bytes: &[u8]| json!({"args":["cat-file","--batch"],"input":ids.as_bytes(),"stdout":bytes});
        let full = || snapshot::baseline(&root, &root, "base", None);
        let selected = || release_entries(ReleaseRead::Gateway, &root, &root, "base");
        let first = "1".repeat(40);
        let second = "2".repeat(40);
        let payload = "tools/payload.txt";
        let one = list(&format!("100644 blob {first} 3\t{payload}\0"));
        let frame = |text: &str| batch(&format!("{first}\n"), text.as_bytes());
        let valid = frame(&format!("{first} blob 3\nxyz\n"));
        let invalid = format!("git cat-file --batch emitted invalid data for object {first}");
        let process_error = |detail: &str| {
            format!("Git infrastructure failure: git cat-file --batch [process, detail: {detail}]")
        };
        let good = [one.clone(), valid.clone()];
        for (case, bytes) in [
            ("wrong-oid", format!("{second} blob 3\nxyz\n")),
            ("wrong-type", format!("{first} tree 3\nxyz\n")),
            ("wrong-size", format!("{first} blob 4\nxyz\n")),
            ("short-body", format!("{first} blob 3\nx")),
            ("missing-newline", format!("{first} blob 3\nxyz!")),
            ("trailing-data", format!("{first} blob 3\nxyz\nextra")),
            ("oversized-header", format!("{}\nxyz\n", "x".repeat(257))),
            ("signed-size", format!("{first} blob +3\nxyz\n")),
            (
                "overflow",
                format!("{first} blob 9223372036854775808\nxyz\n"),
            ),
            ("extra-field", format!("{first} blob 3 extra\nxyz\n")),
            ("truncated-header", format!("{first} blob ")),
            ("no-newline", format!("{first} blob 3\nxyz")),
        ] {
            let bad = [one.clone(), frame(&bytes)];
            let detail: &str = if case == "trailing-data" {
                "git cat-file --batch emitted trailing data"
            } else {
                &invalid
            };
            assert_eq!(
                replay(&bad, &full).err().unwrap(),
                process_error(detail),
                "{case}"
            );
            assert_eq!(replay(&good, &full).unwrap().files[payload].bytes(), b"xyz");
            // Selected reads bound the entire reply (40 + 3 + 64) before parsing it.
            let error = if case == "oversized-header" {
                process_error("process output exceeded 107 bytes")
            } else {
                detail.to_owned()
            };
            assert_eq!(replay(&bad, &selected).err().unwrap(), error, "{case}");
            assert_eq!(
                replay(&good, &selected).unwrap().files[payload].bytes(),
                b"xyz"
            );
        }

        let invalid_modes = list(concat!(
            "160000 commit bad -\tz\0",
            "100644 blob id 0\ta\0",
            "040000 tree bad -\tb\0",
        ));
        let never = || {
            snapshot::projected_baseline(&root, &root, "base", None, |_| {
                panic!("unexpected selection")
            })
        };
        assert_eq!(
            replay(&[invalid_modes], &never).err().unwrap(),
            "protected base has non-regular entry b (040000 tree)"
        );
        assert!(replay(&[list("")], &never).unwrap().files.is_empty());
        let fail = |mut step: Value, name: &str| {
            step["code"] = json!(128);
            step["stderr"] = json!(format!(" {name} failed\n").as_bytes());
            step
        };
        assert_eq!(
            replay(&[fail(one.clone(), "ls-tree")], &never)
                .err()
                .unwrap(),
            "Git infrastructure failure: git ls-tree -r -l -z base [nonzero-exit, exit 128, stderr: ls-tree failed]"
        );
        let failed = "Git infrastructure failure: git cat-file --batch [nonzero-exit, exit 128, stderr: cat-file failed]";
        let streamed = [one.clone(), fail(valid, "cat-file")];
        let bounded = [one, fail(frame("truncated"), "cat-file")];
        assert_eq!(replay(&streamed, &full).err().unwrap(), failed);
        assert_eq!(replay(&bounded, &selected).err().unwrap(), failed);

        // Both objects are read before decode rejects the repeated path.
        let repeated = list(&format!(
            "100644 blob {first} 1\ta\x00100755 blob {second} 1\ta\0"
        ));
        let ids = format!("{first}\n{second}\n");
        let reply = format!("{first} blob 1\nx\n{second} blob 1\ny\n");
        let duplicate = replay(&[repeated, batch(&ids, reply.as_bytes())], &full).unwrap();
        assert_eq!(duplicate.files["a"].bytes(), b"x");
        assert_eq!(
            duplicate.decode().unwrap_err(),
            "Repository path is duplicated or case-colliding: a."
        );

        const POLICY: &str = "Meta/FILEMAP.docs.toml";
        const FROZEN: &str = "Golden/Frozen/state/D5/Probe.lean.json";
        const AUX: &str = "Meta/Digestion/backfill/sample/source.toml";
        const TARGET: &str = "tools/selected.txt";
        const EMPTY: &str = "tools/\u{10000}";
        const SCRIPT: &str = "tools/\u{e000}";
        let wide = "b".repeat(64);
        let third = "3".repeat(40);
        let tree = |size: usize| {
            list(&format!(
                "100755 blob {wide} {size}\t{SCRIPT}\0\
                 100644 blob {second} 0\t{EMPTY}\0\
                 100644 blob {first} 7\t{TARGET}\0\
                 100644 blob {first} 7\t{POLICY}\0\
                 100644 blob {} 1048576\t{AUX}\0\
                 100644 blob {third} 2\t{FROZEN}\0\
                 100644 blob {first} 7\tD5/Probe.lean\0\
                 100644 blob {wide} 4\tA\0",
                "4".repeat(40)
            ))
        };
        let binary = [format!("{wide} blob 4\n").as_bytes(), b"\0\n\x80\xff\n"].concat();
        let text = format!("{first} blob 7\nshared\n\n");
        let empty = format!("{second} blob 0\n\n");
        let frozen = format!("{third} blob 2\n{{}}\n");
        let project = || snapshot::projected_baseline(&root, &root, "base", None, |p| p == SCRIPT);
        // The first UTF-16 path A supplies the size even when only its later alias is retained.
        let pair = |bytes: &[u8]| [tree(5), batch(&format!("{wide}\n{first}\n"), bytes)];
        let mut both = binary.clone();
        both.extend_from_slice(text.as_bytes());
        assert_eq!(
            replay(&pair(&both[..both.len() - 1]), &project)
                .err()
                .unwrap(),
            process_error(&invalid)
        );
        let projected = replay(&pair(&both), &project).unwrap();
        let paths = [
            "A",
            "D5/Probe.lean",
            FROZEN,
            AUX,
            POLICY,
            TARGET,
            EMPTY,
            SCRIPT,
        ];
        assert!(projected.files.keys().map(String::as_str).eq(paths));
        assert!(projected.inventory.keys().map(String::as_str).eq(paths));
        for path in paths {
            let mode = if path == SCRIPT { "100755" } else { "100644" };
            assert_eq!(projected.index_mode(path), Some(mode));
            assert_eq!(projected.files[path].mode, mode);
            assert_eq!(
                projected.files[path].body.is_some(),
                matches!(path, SCRIPT | POLICY)
            );
        }
        assert_eq!(projected.files[SCRIPT].bytes(), b"\0\n\x80\xff");
        assert_eq!(projected.files[POLICY].bytes(), b"shared\n");
        assert_eq!(
            projected.files["A"].identity,
            Some(format!("git-sha256:{wide}"))
        );
        assert_eq!(
            projected.files[SCRIPT].identity,
            projected.files["A"].identity
        );
        assert_eq!(
            projected.files[POLICY].identity,
            Some(format!("git-sha1:{first}"))
        );

        let only_frozen =
            || snapshot::projected_baseline(&root, &root, "base", None, |p| p == FROZEN);
        let state = replay(
            &[
                tree(4),
                batch(
                    &format!("{first}\n{third}\n"),
                    format!("{text}{frozen}").as_bytes(),
                ),
            ],
            &only_frozen,
        )
        .unwrap();
        assert_eq!(state.files[FROZEN].bytes(), b"{}");
        assert_eq!(state.files[POLICY].bytes(), b"shared\n");
        assert!(state.inventory.keys().map(String::as_str).eq(paths));
        assert_eq!(state.files.values().filter(|e| e.body.is_some()).count(), 2);

        fs::create_dir(root.join("tools")).unwrap();
        fs::write(root.join(TARGET), b"working copy").unwrap();
        both.extend_from_slice(format!("{frozen}{empty}").as_bytes());
        let all = replay(
            &[
                tree(4),
                batch(&format!("{wide}\n{first}\n{third}\n{second}\n"), &both),
            ],
            &full,
        )
        .unwrap();
        assert!(all.inventory.keys().map(String::as_str).eq(paths));
        assert!(all.files[AUX].body.is_none());
        assert_eq!(all.files[EMPTY].body.as_deref(), Some(b"".as_slice()));
        assert_eq!(all.files["A"].bytes(), b"\0\n\x80\xff");
        assert_eq!(all.files[SCRIPT].bytes(), all.files["A"].bytes());
        assert_eq!(all.files[FROZEN].bytes(), b"{}");
        for path in ["D5/Probe.lean", POLICY, TARGET] {
            assert_eq!(all.files[path].bytes(), b"shared\n");
        }
        // The bounded reader instead requests only the release subtree, in Git order.
        let mut body = binary;
        body.extend_from_slice(format!("{empty}{text}").as_bytes());
        let scope = replay(
            &[
                tree(4),
                batch(&format!("{wide}\n{second}\n{first}\n"), &body),
            ],
            &selected,
        )
        .unwrap();
        assert!(
            scope
                .files
                .keys()
                .map(String::as_str)
                .eq([SCRIPT, EMPTY, TARGET])
        );
        assert_eq!(scope.files[SCRIPT].bytes(), b"\0\n\x80\xff");
        assert_eq!(scope.files[EMPTY].body.as_deref(), Some(b"".as_slice()));
        assert_eq!(scope.files[TARGET].bytes(), b"shared\n");
    }

    #[test]
    #[ignore = "requires the standalone Git gateway and snapshot link mocks"]
    fn release_links_command_contract() {
        use serde_json::{Value, json};
        use std::{env, fs, os::unix::fs::symlink, path::PathBuf, process::Command};

        const CHILD: &str = "release-links-child";
        if env::args().next_back().as_deref() != Some(CHILD) {
            let runner = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap());
            let dir = tempfile::tempdir_in(&runner).unwrap();
            let bin = dir.path().canonicalize().unwrap();
            fs::copy(runner.join("mock-gateway/git"), bin.join("git")).unwrap();
            for name in ["trureturing-ci-check", "readlink"] {
                fs::copy(
                    runner.join("mock-links/trureturing-ci-check"),
                    bin.join(name),
                )
                .unwrap();
            }
            let output = Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    std::thread::current().name().unwrap(),
                    CHILD,
                ])
                .current_dir(&bin)
                .env("PATH", &bin)
                .output()
                .unwrap();
            assert!(
                output.status.success() && bin.join("request.json").is_file(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let managed = env::current_dir().unwrap();
        assert_eq!(env::var_os("PATH").as_deref(), Some(managed.as_os_str()));
        let root = managed.join("checkout");
        fs::create_dir_all(root.join("Meta")).unwrap();

        fn list(rows: &[(&str, &str, &str, &str)]) -> Value {
            let mut tree = String::new();
            for &(path, mode, oid, body) in rows {
                if mode == "160000" {
                    tree.push_str(&format!("{mode} commit {oid} -\t{path}\0"));
                } else {
                    tree.push_str(&format!("{mode} blob {oid} {}\t{path}\0", body.len()));
                }
            }
            json!({"args":["ls-tree","-r","-l","-z","base"],"stdout":tree.as_bytes()})
        }
        fn batch(objects: &[(&str, &str)]) -> Value {
            let mut input = String::new();
            let mut output = String::new();
            for &(oid, body) in objects {
                input.push_str(&format!("{oid}\n"));
                output.push_str(&format!("{oid} blob {}\n{body}\n", body.len()));
            }
            json!({"args":["cat-file","--batch"],"input":input.as_bytes(),"stdout":output.as_bytes()})
        }
        let replay = |steps: &[Value],
                      reply: &str,
                      expected: &Value,
                      read: &dyn Fn() -> Result<Snapshot>| {
            let script = root.join("steps.json");
            let capture = managed.join("request.json");
            fs::write(&script, serde_json::to_vec(steps).unwrap()).unwrap();
            fs::write(managed.join("reply"), reply).unwrap();
            fs::write(&capture, []).unwrap();
            let result = read();
            assert_eq!(
                fs::read(script).unwrap(),
                b"[]",
                "{:?}",
                result.as_ref().err()
            );
            let bytes = fs::read(capture).unwrap();
            if expected.is_null() {
                assert!(bytes.is_empty());
            } else {
                assert_eq!(&serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
            }
            result
        };
        let release = || release_entries(ReleaseRead::Gateway, &root, &managed, "base");
        let [a, b, c, d, e, f, g] = ["1", "2", "3", "4", "5", "6", "7"].map(|s| s.repeat(40));
        let plain = ("tools/selected.txt", "100644", a.as_str(), "selected\n");
        let bad = ("unrelated/invalid", "120000", b.as_str(), "../absent");
        let read_plain = || {
            replay(
                &[list(&[plain, bad]), batch(&[(&a, "selected\n")])],
                "",
                &Value::Null,
                &release,
            )
            .unwrap()
        };
        assert_eq!(read_plain().text(plain.0).unwrap(), "selected\n");
        // The same revision includes the undeclared link in a full historical read.
        let request = json!({"regular":[plain.0],"links":[[bad.0,bad.3]],"documents":[]});
        let steps = [list(&[plain, bad]), batch(&[(&a, plain.3), (&b, bad.3)])];
        let full = || snapshot::baseline(&root, &managed, "base", None);
        assert_eq!(
            replay(&steps, "invalid", &request, &full).err().unwrap(),
            "invalid snapshot"
        );
        assert!(read_plain().files.keys().map(String::as_str).eq([plain.0]));

        const MAP: &str = "Meta/FILEMAP.toml";
        const FRAGMENT: &str = "Meta/FILEMAP.reference.toml";
        const LINK: &str = "tools/reference";
        const DEEP: &str = "docs/reference/deep/page.md";
        let policy = "schema_version = 3\ninclude = [\"FILEMAP.reference.toml\"]\n";
        fs::write(root.join(MAP), "invalid TOML [\n").unwrap();
        fs::write(root.join(FRAGMENT), "invalid checkout fragment\n").unwrap();
        let declaration = |path: &str, target: &str, kind: &str| {
            format!(
                "schema_version = 3\n[[files]]\npattern = \"{path}\"\nsymlink = {{ target = \"{target}\", kind = \"{kind}\" }}\n"
            )
        };
        for (kind, target, member) in [
            ("file", "../docs/reference.md", "docs/reference.md"),
            ("directory", "../docs/reference", "docs/reference/page.md"),
        ] {
            let fragment = declaration(LINK, target, kind);
            let body = "committed reference\n";
            let deep = "complete directory\n";
            let directory = kind == "directory";
            let tree = |link_mode: &str, member_mode: &str| {
                let mut rows: Vec<(&str, &str, &str, &str)> = vec![
                    (FRAGMENT, "100644", &c, &fragment),
                    (MAP, "100644", &d, policy),
                    ("docs/reference-other", "160000", &g, ""),
                ];
                if directory {
                    rows.push((DEEP, "100644", &a, deep));
                }
                rows.extend([
                    (member, member_mode, e.as_str(), body),
                    (LINK, link_mode, f.as_str(), target),
                    ("tools/shared.txt", "100644", a.as_str(), deep),
                    bad,
                ]);
                list(&rows)
            };
            let first = batch(&[(&f, target), (&a, deep), (&c, &fragment), (&d, policy)]);
            for (steps, path) in [
                (vec![tree("160000", "100644")], LINK),
                (vec![tree("120000", "160000"), first.clone()], member),
            ] {
                assert_eq!(
                    replay(&steps, "", &Value::Null, &release).err().unwrap(),
                    format!("protected base has non-regular entry {path} (160000 commit)")
                );
            }
            // The second batch reuses the deep member's OID from tools/shared.txt.
            let steps = [tree("120000", "100644"), first, batch(&[(&e, body)])];
            let mut regular = vec!["tools/shared.txt", FRAGMENT, MAP];
            if directory {
                regular.push(DEEP);
            }
            regular.push(member);
            let request = json!({
                "regular":regular, "links":[[LINK,target]],
                "documents":[[FRAGMENT,fragment],[MAP,policy]]
            });
            assert_eq!(
                replay(&steps, "invalid", &request, &release).err().unwrap(),
                "invalid snapshot"
            );
            let read = replay(&steps, "ok", &request, &release).unwrap();
            assert_eq!(read.files.len(), regular.len() + 1);
            assert!(read.inventory.keys().eq(read.files.keys()));
            assert_eq!(read.text(LINK).unwrap(), target);
            assert_eq!(read.index_mode(LINK), Some("120000"));
            assert_eq!(read.text(member).unwrap(), body);
            assert_eq!(read.text(FRAGMENT).unwrap(), fragment);
            if directory {
                assert_eq!(read.text(DEEP).unwrap(), deep);
            }
        }

        // Only the link and FILEMAP retain bytes when no ordinary body was requested.
        let policy = declaration("link", "target.txt", "file");
        let request = json!({
            "regular":[MAP,"alias.txt","target.txt"], "links":[["link","target.txt"]],
            "documents":[[MAP,policy]]
        });
        let check = |read: Snapshot, identity: Option<String>| {
            assert_eq!(read.files["link"].mode, "120000");
            assert_eq!(read.index_mode("link"), Some("120000"));
            assert_eq!(read.text("link").unwrap(), "target.txt");
            assert_eq!(read.text(MAP).unwrap(), policy);
            assert_eq!(read.files["alias.txt"].mode, "100644");
            assert_eq!(read.index_mode("alias.txt"), Some("100644"));
            for path in ["alias.txt", "target.txt"] {
                assert!(read.files[path].body.is_none());
            }
            for path in ["alias.txt", "link"] {
                assert_eq!(read.files[path].identity, identity);
            }
        };
        fs::write(root.join(MAP), &policy).unwrap();
        fs::write(root.join("target.txt"), "payload").unwrap();
        fs::write(root.join("alias.txt"), "target.txt").unwrap();
        symlink("target.txt", root.join("link")).unwrap();
        let index = format!(
            "100644 {a} 0\t{MAP}\0\
             100644 {b} 0\talias.txt\0\
             120000 {b} 0\tlink\0\
             100644 {c} 0\ttarget.txt\0"
        );
        let current = [
            json!({"args":["ls-files","--stage","-z","--"],"stdout":index.as_bytes()}),
            json!({"args":["ls-files","--others","--exclude-standard","-z","--"]}),
        ];
        check(
            replay(&current, "ok", &request, &|| {
                snapshot::selected(&root, &managed, vec![], |_| false)
            })
            .unwrap(),
            None,
        );
        for (width, algorithm) in [(40, "sha1"), (64, "sha256")] {
            let [doc, shared, payload] = ["a", "b", "c"].map(|s| s.repeat(width));
            let steps = [
                list(&[
                    (MAP, "100644", &doc, &policy),
                    ("alias.txt", "100644", &shared, "target.txt"),
                    ("link", "120000", &shared, "target.txt"),
                    ("target.txt", "100644", &payload, "payload"),
                ]),
                batch(&[(&doc, &policy), (&shared, "target.txt")]),
            ];
            let history = || snapshot::projected_baseline(&root, &managed, "base", None, |_| false);
            let read = replay(&steps, "ok", &request, &history).unwrap();
            check(read, Some(format!("git-{algorithm}:{shared}")));
        }
    }
}
