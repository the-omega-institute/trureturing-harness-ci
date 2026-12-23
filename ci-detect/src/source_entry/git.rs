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
    sync::Arc,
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
        let status = bytes(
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
        use std::{fs, os::unix::fs::PermissionsExt, process::Command};

        // Give only the fixture process an isolated PATH. No real Git runs.
        const FIXTURE: &str = "fixture-git-start";
        if std::env::args().next_back().as_deref() != Some(FIXTURE) {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let paths = std::env::join_paths([root.clone(), root.join("second")]).unwrap();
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
            assert!(dir.path().join("git").exists());
            return;
        }

        let root = std::env::current_dir().unwrap();
        let git = root.join("git");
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
}
