use super::{Result, archive, git, process, retired};
use crate::{gid::semantic_path, git_inventory, git_projection, policy};
use indexmap::IndexMap;
use std::{
    collections::HashSet, fs, io, os::unix::fs::PermissionsExt, path::Path, sync::Arc, thread,
};

pub(super) struct Entry {
    pub body: Option<Arc<[u8]>>,
    pub identity: Option<String>,
    pub mode: &'static str,
}
impl Entry {
    pub fn bytes(&self) -> &[u8] {
        self.body.as_deref().unwrap_or_default()
    }
}

fn duplicate(path: &str) -> String {
    format!("Repository path is duplicated or case-colliding: {path}.")
}

#[derive(Default)]
pub(super) struct Snapshot {
    pub files: IndexMap<String, Entry>,
    // The first exact duplicate in the sorted Git projection. Earlier stages
    // look up the first row. Decode must still reject the second occurrence.
    repeated: Option<String>,
    // Keep index mode even when a tracked path is absent from the worktree.
    pub inventory: IndexMap<String, Option<String>>,
}
impl Snapshot {
    pub fn index_mode(&self, path: &str) -> Option<&str> {
        self.inventory.get(path)?.as_deref()
    }

    pub fn text(&self, path: &str) -> Result<&str> {
        let bytes = self
            .files
            .get(path)
            .ok_or_else(|| format!("current snapshot lacks {path}"))?
            .bytes();
        std::str::from_utf8(bytes)
            .map_err(|_| format!("Repository file must be strict UTF-8: {path}."))
    }
    pub fn decode(&self) -> Result<()> {
        let mut paths = HashSet::new();
        for (path, file) in &self.files {
            if !valid(path) {
                return Err(format!("Repository path is invalid: {path}."));
            }
            if !paths.insert(fold_path(path)) {
                return Err(duplicate(path));
            }
            match policy::semantic::projected_body(
                semantic_path::historical(path) >= 2,
                std::str::from_utf8(file.bytes()).is_ok(),
                file.identity
                    .as_deref()
                    .is_none_or(semantic_path::trusted_blob),
                self.repeated.as_ref() == Some(path),
            ) {
                1 => return Err(format!("Repository file must be strict UTF-8: {path}.")),
                2 => {
                    return Err(format!(
                        "Repository file has an invalid trusted Git blob identity: {path}."
                    ));
                }
                3 => return Err(duplicate(path)),
                _ => (),
            }
        }
        Ok(())
    }
    pub(super) fn links(&self, managed: &Path, worktree: Option<&Path>) -> Result<()> {
        let mut links = vec![];
        for (path, entry) in &self.files {
            if entry.mode == "120000" {
                let target = std::str::from_utf8(entry.bytes()).map_err(|_| {
                    format!("non-regular repository entry {path}: symlink target must exactly match its FILEMAP declaration")
                })?;
                links.push([path.as_str(), target]);
            }
        }
        if links.is_empty() {
            return Ok(());
        }
        let regular: Vec<_> = self
            .files
            .iter()
            .filter(|(_, e)| e.mode != "120000")
            .map(|(p, _)| p.as_str())
            .collect();
        let documents = regular
            .iter()
            .filter(|p| git_projection::document(p))
            .map(|&p| {
                self.text(p)
                    .map(|text| [p, text])
                    .map_err(|_| "non-regular repository entry: FILEMAP bytes are not strict UTF-8")
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let request = serde_json::to_vec(
            &serde_json::json!({"regular":regular,"links":links,"documents":documents}),
        )
        .map_err(|e| e.to_string())?;
        let checker = managed.join("trureturing-ci-check");
        let reply = process::helper(
            &managed.join(""),
            checker.to_str().ok_or("invalid checker path")?,
            &["filemap-snapshot-links"],
            &request,
            1024 * 1024,
        )?;
        if reply.code != 0 {
            let message = std::str::from_utf8(&reply.error)
                .map_err(|e| e.to_string())?
                .trim_end();
            return Err(message
                .strip_prefix("FILEMAP_SNAPSHOT_INVALID ")
                .unwrap_or(message)
                .into());
        }
        if let Some(root) = worktree
            && self.files.len() != self.inventory.len()
        {
            self.recheck_directories(root, &links)?;
        }
        Ok(())
    }

    // The checker receives only present entries. Revisit omitted directory
    // members in discovery order after it has accepted the link declarations.
    fn recheck_directories(&self, root: &Path, links: &[[&str; 2]]) -> Result<()> {
        for &[path, target] in links {
            let Some(target) = referent(path, target) else {
                continue;
            };
            if self.files.contains_key(&target) {
                continue;
            }
            let prefix = format!("{target}/");
            for member in self.inventory.keys() {
                if member.starts_with(&prefix)
                    && !self.files.contains_key(member)
                    && metadata(&root.join(member), false)?.is_some()
                {
                    return Err(format!(
                        "non-regular repository entry {path}: target directory must contain plain files, all present in the same snapshot"
                    ));
                }
            }
        }
        Ok(())
    }
}
pub(super) fn fold_path(path: &str) -> String {
    path.chars()
        .map(|ch| {
            // OrdinalIgnoreCase uses simple uppercase. Rust expands Greek
            // vowels with iota subscript to two or three code points instead.
            match ch {
                '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => {
                    return char::from_u32(ch as u32 + 8).unwrap_or(ch);
                }
                '\u{1fb3}' => return '\u{1fbc}',
                '\u{1fc3}' => return '\u{1fcc}',
                '\u{1ff3}' => return '\u{1ffc}',
                _ => {}
            }
            let mut upper = ch.to_uppercase();
            let first = upper.next().unwrap_or(ch);
            if upper.next().is_some() || matches!(ch, '\u{131}' | '\u{17f}') {
                ch
            } else {
                first
            }
        })
        .collect()
}
fn valid(path: &str) -> bool {
    policy::repository_path(&path.encode_utf16().collect::<Vec<_>>())
}
fn wants(path: &str) -> bool {
    semantic_path::historical(path) == 0
}
fn metadata(path: &Path, ancestor: bool) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        // The file probe reports the full path even when an ancestor is too long.
        Err(e) if e.kind() == io::ErrorKind::InvalidFilename && ancestor => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::InvalidFilename => Err(format!(
            "The path '{}' is too long, or a component of the specified path is too long.",
            path.display()
        )),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
fn inspect(
    root: &Path,
    path: &str,
    tracked: Option<&git::Row>,
    inspected: &mut HashSet<String>,
) -> Result<()> {
    if !valid(path) {
        return Err(format!("git emitted an invalid repository path: {path}"));
    }
    if let Some(row) = tracked
        && !row.valid(false)
    {
        return Err(format!(
            "non-regular repository entry {path} has git mode {}",
            row.mode
        ));
    }
    for (i, _) in path.match_indices('/') {
        let parent = &path[..i];
        if !inspected.contains(parent) {
            if metadata(&root.join(parent), true)?.is_some_and(|m| m.is_symlink()) {
                return Err(format!(
                    "non-regular repository entry {path}: repository entry has a symlink ancestor"
                ));
            }
            inspected.insert(parent.to_owned());
        }
    }
    Ok(())
}
// PathProbe records a failed read but checks the installed kind and mode
// before raising BodyFailure. An unread body supplies no bytes to compare.
fn checked_body(
    path: &str,
    kind: u32,
    member: Option<&archive::Member>,
    body: Result<Option<Arc<[u8]>>>,
) -> Result<Option<Arc<[u8]>>> {
    let observed = body.as_ref().ok().and_then(|data| data.as_deref());
    if member.is_some_and(|file| !file.matches(kind, observed, None)) {
        return Err(format!(
            "installed file differs from pinned tools release: {path}"
        ));
    }
    body
}

fn load(
    root: &Path,
    path: &str,
    read_body: bool,
    member: Option<&archive::Member>,
) -> Result<Option<Entry>> {
    let full = root.join(path);
    let info = metadata(&full, false)?;
    let kind = policy::snapshot::current(
        info.as_ref().is_some_and(|m| m.is_symlink()),
        info.as_ref().is_some_and(|m| m.is_dir()),
        info.is_some(),
        info.as_ref().is_some_and(|m| !m.is_file()),
        info.as_ref()
            .is_some_and(|m| m.permissions().mode() & 0o111 != 0),
    );
    let body = if kind >= 4
        && policy::snapshot::read(true, read_body || git_projection::document(path), false) == 1
    {
        fs::read(&full)
            .map(|bytes| Some(Arc::from(bytes)))
            .map_err(|e| super::read_error(&full, e))
    } else {
        Ok(None)
    };
    let body = checked_body(path, kind, member, body)?;
    let mode = match kind {
        0 => "120000",
        1 => {
            return Err(format!(
                "non-regular repository entry {path} is a directory"
            ));
        }
        2 => return Ok(None),
        3 => {
            return Err(format!(
                "non-regular repository entry {path} is not a plain file"
            ));
        }
        4 => "100644",
        _ => "100755",
    };
    Ok(Some(Entry {
        body,
        identity: None,
        mode,
    }))
}
fn target(root: &Path, path: &str) -> Result<Arc<[u8]>> {
    let full = root.join(path);
    let name = full.to_str().ok_or("invalid repository root")?;
    let mut data = process::helper(root, "readlink", &[name], &[], 64 * 1024)?
        .success("git command failed")?;
    if data.pop() != Some(b'\n') {
        return Err(format!("readlink emitted invalid output for {name}"));
    }
    std::str::from_utf8(&data).map_err(|_| {
        format!("non-regular repository entry {name}: symlink target must be strict UTF-8")
    })?;
    Ok(Arc::from(data))
}
pub(super) fn current(root: &Path, managed: &Path) -> Result<Snapshot> {
    process::check_repository_git(root)?;
    let snapshot = collect(root, None, wants)?;
    snapshot.links(managed, Some(root))?;
    Ok(snapshot)
}

pub(super) fn literal(path: &str) -> bool {
    valid(path)
        && !path.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '*' | '?' | '[' | ']' | ':')
        })
}

pub(super) fn referent(path: &str, target: &str) -> Option<String> {
    let mut parts: Vec<_> = path.split('/').collect();
    parts.pop();
    let mut descending = false;
    for part in target.split('/') {
        if part == ".." && !descending {
            parts.pop()?;
        } else if literal(part) {
            parts.push(part);
            descending = true;
        } else {
            return None;
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub(super) fn retained<'a>(
    root: &Path,
    managed: &Path,
    paths: impl Iterator<Item = &'a String>,
) -> Result<Snapshot> {
    let mut specs: Vec<_> = paths.map(|p| format!(":(literal){p}")).collect();
    specs.extend(["Meta/FILEMAP.toml".into(), "Meta/FILEMAP.*.toml".into()]);
    selected(root, managed, specs, |_| true)
}

pub(super) fn selected(
    root: &Path,
    managed: &Path,
    mut specs: Vec<String>,
    read_body: fn(&str) -> bool,
) -> Result<Snapshot> {
    let mut snapshot = collect(root, Some(specs.clone()), read_body)?;
    // Scoped links may point outside the initial enumeration. The FILEMAP
    // validator disallows chains, so the reader widens the scope only once.
    let mut missing: Vec<_> = snapshot
        .files
        .iter()
        .filter(|(_, file)| file.mode == "120000")
        .filter_map(|(path, file)| referent(path, std::str::from_utf8(file.bytes()).ok()?))
        .filter(|path| !snapshot.inventory.contains_key(path))
        .collect();
    if !missing.is_empty() {
        missing.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        missing.dedup();
        specs.extend(missing.iter().map(|p| format!(":(literal){p}")));
        snapshot = collect(root, Some(specs), read_body)?;
    }
    snapshot.links(managed, Some(root))?;
    Ok(snapshot)
}

fn collect(
    root: &Path,
    paths: Option<Vec<String>>,
    read_body: fn(&str) -> bool,
) -> Result<Snapshot> {
    let (tracked, untracked) = git::index(root, paths.clone())?;
    let pin = root.join(git::PIN);
    let release = if pin.is_file() {
        let bytes = fs::read(&pin).map_err(|e| super::read_error(&pin, e))?;
        Some(retired::load_pin(root, &bytes)?)
    } else {
        None
    };
    let selected = if let Some(files) = &release {
        git_projection::select_members(files.keys().cloned().collect(), paths.unwrap_or_default())
            .map_err(|_| "invalid native Git scope")?
    } else {
        Vec::new()
    };
    let pinned = selected.len();
    let paths: Vec<_> = tracked
        .iter()
        .map(|r| r.path.clone())
        .chain(selected)
        .chain(untracked)
        .collect();
    let order = git_inventory::merge(git_inventory::Inventory {
        paths: paths.clone(),
        tracked: tracked.len(),
        pinned,
    })
    .map_err(|code| match code {
        -3 => "candidate contains both tracked tools and a tools release pin",
        _ => "invalid native Git inventory",
    })?;
    let mut snapshot = Snapshot::default();
    let mut inspected = HashSet::new();
    for window in order.chunks(4096) {
        let mut probes: Vec<_> = window
            .iter()
            .map(|&i| inspect(root, &paths[i], tracked.get(i), &mut inspected).map(|_| None))
            .collect();
        let workers = if window.len() < 64 {
            1
        } else {
            thread::available_parallelism().map_or(1, usize::from)
        };
        let chunk = window.len().div_ceil(workers);
        thread::scope(|scope| {
            for (rows, results) in window.chunks(chunk).zip(probes.chunks_mut(chunk)) {
                let paths = &paths;
                let release = release.as_deref();
                scope.spawn(move || {
                    for (&i, out) in rows.iter().zip(results) {
                        if out.is_ok() {
                            let member = release.and_then(|files| files.get(&paths[i]));
                            *out = load(root, &paths[i], read_body(&paths[i]), member);
                        }
                    }
                });
            }
        });
        for (&i, result) in window.iter().zip(probes) {
            let path = &paths[i];
            snapshot
                .inventory
                .insert(path.clone(), tracked.get(i).map(|row| row.mode.clone()));
            if let Some(mut file) = result? {
                if file.mode == "120000" {
                    file.body = Some(target(root, path)?);
                }
                snapshot.files.insert(path.clone(), file);
            }
        }
    }
    Ok(snapshot)
}
pub(super) fn baseline(
    root: &Path,
    managed: &Path,
    revision: &str,
    retired: Option<&[String]>,
) -> Result<Snapshot> {
    projected_baseline(root, managed, revision, retired, wants)
}

pub(super) fn projected_baseline(
    root: &Path,
    managed: &Path,
    revision: &str,
    retired: Option<&[String]>,
    requested: impl Fn(&str) -> bool,
) -> Result<Snapshot> {
    let rows = git::tree(root, revision)?;
    let plan = projection(&rows, &requested)?;
    let blobs = git::batch(root, &rows, &plan)?;
    let mut snapshot = Snapshot::projected(rows, plan, &blobs)?;
    snapshot.links(managed, None)?;
    if let Some(paths) = retired {
        snapshot.add_retired(paths)?;
    } else {
        snapshot.expand_release(root, true, requested)?;
    }
    Ok(snapshot)
}

impl Snapshot {
    // AtRevision runs after validating links. A tools-only read needs the
    // pin for authentication but does not expose it in the selected result.
    pub(super) fn expand_release(
        &mut self,
        root: &Path,
        keep_pin: bool,
        requested: impl Fn(&str) -> bool,
    ) -> Result<()> {
        match retired::source(self) {
            0 => return Ok(()),
            1 => (),
            _ => return Err("revision contains both tracked tools and a tools release pin".into()),
        }
        let files = retired::load_pin(root, self.files[git::PIN].bytes())?;
        if !keep_pin {
            self.files.shift_remove(git::PIN);
            self.inventory.shift_remove(git::PIN);
        } else if !requested(git::PIN) {
            self.files[git::PIN].body = None;
        }
        for (path, member) in files.iter() {
            self.files.insert(
                path.clone(),
                Entry {
                    body: requested(path).then(|| Arc::clone(&member.body)),
                    identity: None,
                    mode: member.mode,
                },
            );
            self.inventory.insert(path.clone(), None);
        }
        self.files
            .sort_by(|a, _, b, _| a.encode_utf16().cmp(b.encode_utf16()));
        self.inventory
            .sort_by(|a, _, b, _| a.encode_utf16().cmp(b.encode_utf16()));
        Ok(())
    }

    // Selector members only contribute paths. Git inventory and link checks
    // describe the projected revision before these placeholders are added.
    fn add_retired(&mut self, paths: &[String]) -> Result<()> {
        for path in paths {
            if self.files.contains_key(path) {
                return Err(format!("duplicate repository entry: {path}"));
            }
            self.files.insert(
                path.clone(),
                Entry {
                    body: None,
                    identity: None,
                    mode: "100644",
                },
            );
        }
        self.files
            .sort_by(|a, _, b, _| a.encode_utf16().cmp(b.encode_utf16()));
        Ok(())
    }

    fn projected(
        rows: Vec<git::Row>,
        plan: git_projection::ProjectionPlan,
        blobs: &[Option<Arc<[u8]>>],
    ) -> Result<Self> {
        // git::tree sorts by UTF-16 path before projection. The batch has
        // already read every requested object, including both duplicate rows.
        let linked = rows.iter().any(|row| row.mode == "120000");
        let mut snapshot = Self::default();
        let mut repeated = None;
        snapshot.append_rows(rows, plan, blobs, |path| {
            if linked {
                // FileMapSymlinkPolicy builds its dictionary before checking links.
                return Err(format!(
                    "An item with the same key has already been added. Key: {path}"
                ));
            }
            repeated.get_or_insert_with(|| path.to_owned());
            Ok(())
        })?;
        snapshot.repeated = repeated;
        Ok(snapshot)
    }

    pub(super) fn append(
        &mut self,
        rows: Vec<git::Row>,
        plan: git_projection::ProjectionPlan,
        blobs: &[Option<Arc<[u8]>>],
    ) -> Result<()> {
        self.append_rows(rows, plan, blobs, |path| {
            Err(format!("duplicate repository entry: {path}"))
        })
    }

    fn append_rows(
        &mut self,
        rows: Vec<git::Row>,
        plan: git_projection::ProjectionPlan,
        blobs: &[Option<Arc<[u8]>>],
        mut on_duplicate: impl FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        for (row, delivery) in rows.into_iter().zip(plan.rows) {
            let body = delivery
                .body
                .map(|i| blobs[i].clone().ok_or("missing projected object"))
                .transpose()?;
            let mode = if delivery.target.is_some() {
                "120000"
            } else if row.mode == "100755" {
                "100755"
            } else {
                "100644"
            };
            let algorithm = if delivery.sha1 {
                "git-sha1:"
            } else {
                "git-sha256:"
            };
            let entry = Entry {
                body,
                identity: Some(format!("{algorithm}{}", row.oid)),
                mode,
            };
            match self.files.entry(row.path) {
                indexmap::map::Entry::Occupied(slot) => on_duplicate(slot.key())?,
                indexmap::map::Entry::Vacant(slot) => {
                    self.inventory.insert(slot.key().clone(), Some(row.mode));
                    slot.insert(entry);
                }
            }
        }

        Ok(())
    }
}

pub(super) fn projection(
    rows: &[git::Row],
    requested: impl Fn(&str) -> bool,
) -> Result<git_projection::ProjectionPlan> {
    git_projection::project_rows(git_projection::Projection {
        rows: rows
            .iter()
            .map(|r| git_projection::Row {
                path: r.path.clone(),
                oid: r.oid.clone(),
                requested: requested(&r.path),
                link: r.mode == "120000",
            })
            .collect(),
        hashing: false,
    })
    .map_err(|_| "invalid native Git projection".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn mode_mismatch_precedes_body_failure_but_a_matching_mode_surfaces_it() {
        let executable = archive::Member {
            mode: "100755",
            body: Arc::from([]),
            hash: [0; 32],
        };
        let denied = |kind| checked_body("tools/x", kind, Some(&executable), Err("denied".into()));
        assert_eq!(
            denied(4).unwrap_err(),
            "installed file differs from pinned tools release: tools/x"
        );
        assert_eq!(denied(5).unwrap_err(), "denied");
    }

    #[test]
    fn frozen_projection_keeps_the_inventory_and_reads_only_required_bodies() {
        let frozen = "Golden/Frozen/state/changed";
        let rows = [
            ("D5/alias.lean", 1, "100644"),
            (frozen, 1, "100644"),
            ("Golden/Frozen/state/other", 2, "100644"),
            ("Meta/FILEMAP.toml", 3, "100644"),
            (git::PIN, 4, "100644"),
            ("link", 5, "120000"),
        ]
        .into_iter()
        .map(|(path, id, mode)| git::Row {
            path: path.into(),
            oid: format!("{id:040x}"),
            mode: mode.into(),
            kind: "blob".into(),
            size: 1,
        })
        .collect::<Vec<_>>();
        let plan = projection(&rows, |p| p == frozen).unwrap();
        assert_eq!(plan.objects, [0, 3, 4, 5]);
        let mut snapshot = Snapshot::default();
        let mut bytes = vec![None; rows.len()];
        for &i in &plan.retain {
            bytes[i] = Some(b"a".as_slice().into());
        }
        snapshot.append(rows, plan, &bytes).unwrap();
        assert_eq!(snapshot.inventory.len(), 6);
        assert_eq!(snapshot.files[frozen].bytes(), b"a");
        assert!(snapshot.files["Golden/Frozen/state/other"].body.is_none());
        assert!(snapshot.files["D5/alias.lean"].body.is_none());
        for name in ["Meta/FILEMAP.toml", git::PIN, "link"] {
            assert_eq!(snapshot.files[name].bytes(), b"a");
        }
    }

    fn repeated_rows(names: &[(&str, &str)], bodies: &[u8]) -> Result<Snapshot> {
        let rows = names
            .iter()
            .enumerate()
            .map(|(i, &(path, mode))| git::Row {
                path: path.into(),
                mode: mode.into(),
                kind: "blob".into(),
                oid: format!("{i:040x}"),
                size: 1,
            })
            .collect::<Vec<_>>();
        let plan = projection(&rows, |_| true)?;
        let bytes = bodies
            .iter()
            .map(|&b| Some(Arc::<[u8]>::from([b])))
            .collect::<Vec<_>>();
        Snapshot::projected(rows, plan, &bytes)
    }

    #[test]
    fn repeated_historical_rows_follow_the_first_body_and_precede_later_errors() {
        let file = ("tools/P.csproj", "100644");
        let later = ("tools/Q.csproj", "100644");
        let rows = [file, file, later, later];
        let s = repeated_rows(&rows, &[b'a', 255, 255, 255]).unwrap();
        assert_eq!(s.files[file.0].bytes(), b"a");
        assert_eq!(
            s.decode().unwrap_err(),
            "Repository path is duplicated or case-colliding: tools/P.csproj."
        );
        let s = repeated_rows(&rows, &[255, b'a', b'b', b'c']).unwrap();
        assert_eq!(
            s.decode().unwrap_err(),
            "Repository file must be strict UTF-8: tools/P.csproj."
        );
        let restored = repeated_rows(&[file, later], b"ab").unwrap();
        restored.decode().unwrap();
    }

    #[test]
    fn duplicate_link_and_selected_inventory_are_rejected_before_decode() {
        let file = ("tools/P.csproj", "100644");
        for rows in [
            [file, (file.0, "120000"), ("x", "100644")],
            [file, file, ("x", "120000")],
        ] {
            assert_eq!(
                repeated_rows(&rows, b"abc").err().unwrap(),
                "An item with the same key has already been added. Key: tools/P.csproj"
            );
        }
        let mut selected = repeated_rows(&[file], b"a").unwrap();
        let rows = vec![git::Row {
            path: file.0.into(),
            mode: file.1.into(),
            kind: "blob".into(),
            oid: "a".repeat(40),
            size: 1,
        }];
        let plan = projection(&rows, |_| true).unwrap();
        assert_eq!(
            selected
                .append(rows, plan, &[Some(Arc::from(b"b".as_slice()))])
                .unwrap_err(),
            "duplicate repository entry: tools/P.csproj"
        );
    }

    #[test]
    fn ordinal_paths_use_simple_uppercase_and_keep_expansions_distinct() {
        for (lower, upper) in [
            ("ᾀᾁᾂᾃᾄᾅᾆᾇ", "ᾈᾉᾊᾋᾌᾍᾎᾏ"),
            ("ᾐᾑᾒᾓᾔᾕᾖᾗ", "ᾘᾙᾚᾛᾜᾝᾞᾟ"),
            ("ᾠᾡᾢᾣᾤᾥᾦᾧ", "ᾨᾩᾪᾫᾬᾭᾮᾯ"),
            ("ᾳῃῳ", "ᾼῌῼ"),
            ("𐐨ςµ", "𐐀ΣΜ"),
        ] {
            assert_eq!(fold_path(lower), upper);
            assert_eq!(fold_path(upper), upper);
        }
        for (left, right) in [("ı", "I"), ("ſ", "S"), ("ß", "ẞ"), ("ß", "SS"), ("ᾳ", "ΑΙ")]
        {
            assert_ne!(fold_path(left), fold_path(right));
        }
    }

    #[test]
    fn retired_members_sort_with_entries_without_entering_git_inventory() {
        let mut snapshot = Snapshot::default();
        let pin = git::PIN.to_owned();
        snapshot
            .inventory
            .insert(pin.clone(), Some("100644".into()));
        snapshot.files.insert(
            pin.clone(),
            Entry {
                body: Some(Arc::from(b"pin".as_slice())),
                identity: Some("git-sha1:original".to_owned()),
                mode: "100644",
            },
        );
        let members = ["tools/\u{e000}".to_owned(), "tools/\u{10000}".to_owned()];
        snapshot.add_retired(&members).unwrap();
        assert_eq!(snapshot.inventory.keys().collect::<Vec<_>>(), [&pin]);
        assert_eq!(
            snapshot.files.keys().collect::<Vec<_>>(),
            [&pin, &members[1], &members[0]]
        );
        assert_eq!(snapshot.files[&pin].bytes(), b"pin");
        for path in &members {
            let entry = &snapshot.files[path];
            assert!(
                entry.body.is_none()
                    && entry.identity.is_none()
                    && !snapshot.inventory.contains_key(path)
            );
        }
    }

    #[test]
    fn directory_links_recheck_only_omitted_members_in_link_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut snapshot = Snapshot::default();
        let links = [[".codex/skills", "../skills"], ["alias", "docs"]];
        for target in ["docs", "skills"] {
            fs::create_dir(root.join(target)).unwrap();
            let file = format!("{target}/present");
            fs::write(root.join(&file), "body").unwrap();
            let entry = load(root, &file, true, None).unwrap().unwrap();
            snapshot
                .inventory
                .insert(file.clone(), Some("100644".into()));
            snapshot.files.insert(file, entry);
            snapshot
                .inventory
                .insert(format!("{target}/missing"), Some("100644".into()));
        }
        fs::write(root.join("skills-other"), "").unwrap();
        snapshot.inventory.insert("skills-other".into(), None);
        snapshot.recheck_directories(root, &links).unwrap();

        let missing = root.join("skills/missing");
        fs::write(&missing, "returned").unwrap();
        symlink("absent", root.join("docs/missing")).unwrap();
        let error = |path| {
            format!(
                "non-regular repository entry {path}: target directory must contain plain files, all present in the same snapshot"
            )
        };
        assert_eq!(
            snapshot.recheck_directories(root, &links),
            Err(error(".codex/skills"))
        );
        fs::remove_file(&missing).unwrap();
        assert_eq!(
            snapshot.recheck_directories(root, &links),
            Err(error("alias"))
        );
        fs::remove_file(root.join("docs/missing")).unwrap();
        snapshot.recheck_directories(root, &links).unwrap();
    }

    #[test]
    fn overlong_component_reports_the_full_file_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let component = "x".repeat(8192);
        for path in [component.clone(), format!("{component}/leaf")] {
            inspect(root, &path, None, &mut HashSet::new()).unwrap();
            let expected = format!(
                "The path '{}' is too long, or a component of the specified path is too long.",
                root.join(&path).display()
            );
            assert_eq!(load(root, &path, true, None).err(), Some(expected));
        }
    }

    #[test]
    fn scoped_referents_expand_only_literal_relative_paths() {
        for (path, target, expected) in [
            ("AGENTS.md", "CLAUDE.md", "CLAUDE.md"),
            (".codex/skills", "../skills", "skills"),
            (
                "Meta/reference",
                "../docs/reference.md",
                "docs/reference.md",
            ),
            ("Meta/deep/link", "../../docs/reference", "docs/reference"),
            ("Meta/link", "skills/\u{fffd}.md", "Meta/skills/\u{fffd}.md"),
        ] {
            assert_eq!(referent(path, target).as_deref(), Some(expected));
        }
        for target in [
            "",
            "..",
            "../../outside",
            "/absolute",
            "./CLAUDE.md",
            "docs/../skills",
            "docs//page",
            "docs/",
            "docs\\page",
            "docs/*",
            "docs/[a]",
            "docs/a?",
            ":(glob)docs",
            "docs/a b",
            "docs/page\n",
        ] {
            assert_eq!(referent("Meta/reference", target), None, "{target:?}");
        }
    }

    #[test]
    fn current_members_reject_linked_ancestors_and_directory_replacements() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = "skills/example/SKILL.md";
        symlink("elsewhere", root.join("skills")).unwrap();
        let mut inspected = HashSet::new();
        let gitlink = git::Row {
            path: path.into(),
            mode: "160000".into(),
            kind: String::new(),
            oid: "a".repeat(40),
            size: -1,
        };
        assert_eq!(
            inspect(root, path, Some(&gitlink), &mut inspected).unwrap_err(),
            format!("non-regular repository entry {path} has git mode 160000")
        );
        assert_eq!(
            inspect(root, path, None, &mut inspected).unwrap_err(),
            format!("non-regular repository entry {path}: repository entry has a symlink ancestor")
        );
        fs::remove_file(root.join("skills")).unwrap();
        let member = root.join(path);
        fs::create_dir_all(&member).unwrap();
        inspect(root, path, None, &mut inspected).unwrap();
        assert_eq!(
            load(root, path, false, None).err().unwrap(),
            format!("non-regular repository entry {path} is a directory")
        );
        fs::remove_dir(&member).unwrap();
        fs::write(member, "restored").unwrap();
        assert_eq!(
            load(root, path, true, None).unwrap().unwrap().bytes(),
            b"restored"
        );
    }

    #[test]
    fn links_check_target_bytes_before_documents_and_skip_plain_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let managed = dir.path();
        let fragment = ("Meta/FILEMAP.skills.toml", "100644");
        let plain = repeated_rows(&[("AGENTS.md", "100644"), fragment], b"a\xff").unwrap();
        let linked = [fragment, ("alias", "120000")];
        let bad_target = repeated_rows(&linked, b"\xff\xff").unwrap();
        let bad_document = repeated_rows(&linked, b"\xffx").unwrap();
        for checkout in [None, Some(managed)] {
            plain.links(managed, checkout).unwrap();
            assert_eq!(
                bad_target.links(managed, checkout).unwrap_err(),
                "non-regular repository entry alias: symlink target must exactly match its FILEMAP declaration"
            );
            assert_eq!(
                bad_document.links(managed, checkout).unwrap_err(),
                "non-regular repository entry: FILEMAP bytes are not strict UTF-8"
            );
        }
    }

    #[test]
    #[ignore = "requires the Rust snapshot link command mock"]
    fn snapshot_link_command_contract() {
        use serde_json::{Value, json};
        use std::{env, ffi::OsStr, os::unix::ffi::OsStrExt, path::PathBuf, process::Command};

        // Only the child test resolves readlink through this private PATH.
        const CHILD: &str = "fixture-snapshot-links";
        if env::args().next_back().as_deref() != Some(CHILD) {
            let runner = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap());
            let dir = tempfile::tempdir_in(&runner).unwrap();
            let managed = dir.path().canonicalize().unwrap();
            for program in ["trureturing-ci-check", "readlink"] {
                fs::copy(
                    runner.join("mock-links/trureturing-ci-check"),
                    managed.join(program),
                )
                .unwrap();
            }
            let output = Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    thread::current().name().unwrap(),
                    CHILD,
                ])
                .current_dir(&managed)
                .env("PATH", &managed)
                .output()
                .unwrap();
            assert!(
                output.status.success() && managed.join("request.json").is_file(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        let managed = env::current_dir().unwrap();
        assert_eq!(env::var_os("PATH").as_deref(), Some(managed.as_os_str()));
        let root = managed.join("repo");
        for name in [".codex", "Meta", "skills"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let agent = root.join("AGENTS.md");
        let member = "skills/\u{fffd}.md";
        fs::write(root.join(member), "real Unicode filename\n").unwrap();
        symlink(OsStr::from_bytes(b"skills/\xff.md"), &agent).unwrap();
        assert_eq!(
            target(&root, "AGENTS.md").unwrap_err(),
            format!(
                "non-regular repository entry {}: symlink target must be strict UTF-8",
                agent.display()
            )
        );
        fs::remove_file(&agent).unwrap();
        symlink("./CLAUDE.md\n", &agent).unwrap();
        assert_eq!(
            target(&root, "AGENTS.md").unwrap().as_ref(),
            b"./CLAUDE.md\n"
        );
        fs::remove_file(&agent).unwrap();
        symlink(member, &agent).unwrap();
        symlink("../skills", root.join(".codex/skills")).unwrap();

        let map = "Meta/FILEMAP.toml";
        let fragment = "Meta/FILEMAP.skills.toml";
        let policy = "schema_version = 3\ninclude = [\"FILEMAP.skills.toml\"]\n";
        let current_rules = concat!(
            "schema_version = 3\n[[files]]\npattern = \".codex/skills\"\n",
            "symlink = { target = \"../skills\", kind = \"directory\" }\n",
            "[[files]]\npattern = \"AGENTS.md\"\n",
            "symlink = { target = \"skills/\\uFFFD.md\", kind = \"file\" }\n",
        );
        fs::write(root.join(map), policy).unwrap();
        fs::write(root.join(fragment), current_rules).unwrap();
        let mut current = Snapshot::default();
        for path in [".codex/skills", "AGENTS.md", fragment, map, member] {
            let mut entry = load(&root, path, false, None).unwrap().unwrap();
            if entry.mode == "120000" {
                assert!(entry.body.is_none());
                entry.body = Some(target(&root, path).unwrap());
            }
            current.inventory.insert(path.into(), None);
            current.files.insert(path.into(), entry);
        }
        assert!(current.files[member].body.is_none());
        current.decode().unwrap();
        let request = json!({
            "regular": [fragment, map, member],
            "links": [[".codex/skills", "../skills"], ["AGENTS.md", member]],
            "documents": [[fragment, current_rules], [map, policy]]
        });
        let check =
            |snapshot: &Snapshot, checkout: Option<&Path>, reply: &str, expected: &Value| {
                fs::write(managed.join("reply"), reply).unwrap();
                let capture = managed.join("request.json");
                fs::write(&capture, []).unwrap();
                let result = snapshot.links(&managed, checkout);
                let actual: Value = serde_json::from_slice(&fs::read(capture).unwrap()).unwrap();
                assert_eq!(&actual, expected);
                result
            };

        let omitted = "skills/replaced.md";
        current
            .inventory
            .insert(omitted.into(), Some("100644".into()));
        fs::create_dir(root.join(omitted)).unwrap();
        let checkout = |reply| check(&current, Some(&root), reply, &request);
        assert_eq!(checkout("invalid").unwrap_err(), "invalid snapshot");
        assert_eq!(checkout("failure").unwrap_err(), "checker failed");
        assert_eq!(
            checkout("ok").unwrap_err(),
            "non-regular repository entry .codex/skills: target directory must contain plain files, all present in the same snapshot"
        );
        check(&current, None, "ok", &request).unwrap();
        fs::remove_dir(root.join(omitted)).unwrap();
        checkout("ok").unwrap();

        // The revision supplies its own link, target and included policy.
        fs::remove_file(root.join(fragment)).unwrap();
        fs::write(root.join(map), [0xff]).unwrap();
        let committed = concat!(
            "schema_version = 3\n[[files]]\npattern = \"AGENTS.md\"\n",
            "symlink = { target = \"CLAUDE.md\", kind = \"file\" }\n",
        );
        let input = [
            ("AGENTS.md", "120000", "CLAUDE.md"),
            ("CLAUDE.md", "100644", "# Committed instructions\n"),
            (fragment, "100644", committed),
            (map, "100644", policy),
        ];
        let rows = input
            .iter()
            .enumerate()
            .map(|(i, &(path, mode, body))| git::Row {
                path: path.into(),
                mode: mode.into(),
                kind: "blob".into(),
                oid: format!("{:040x}", i + 1),
                size: body.len() as i64,
            })
            .collect::<Vec<_>>();
        let plan = projection(&rows, |path| path == "CLAUDE.md").unwrap();
        let blobs = input.map(|(_, _, body)| Some(Arc::from(body.as_bytes())));
        let history = Snapshot::projected(rows, plan, &blobs).unwrap();
        assert_eq!(
            history.files["AGENTS.md"].identity.as_deref(),
            Some("git-sha1:0000000000000000000000000000000000000001")
        );
        assert_eq!(
            history.text("CLAUDE.md").unwrap(),
            "# Committed instructions\n"
        );
        history.decode().unwrap();
        let prior = json!({
            "regular": ["CLAUDE.md", fragment, map],
            "links": [["AGENTS.md", "CLAUDE.md"]],
            "documents": [[fragment, committed], [map, policy]]
        });
        let revision = |reply| check(&history, None, reply, &prior);
        assert_eq!(revision("invalid").unwrap_err(), "invalid snapshot");
        assert_eq!(revision("failure").unwrap_err(), "checker failed");
        // A working checker on PATH cannot replace the missing managed one.
        fs::write(managed.join("reply"), "ok").unwrap();
        fs::remove_file(managed.join("request.json")).unwrap();
        assert_eq!(
            history.links(&root, None).unwrap_err(),
            format!(
                "An error occurred trying to start process '{}' with working directory '{}'. No such file or directory",
                root.join("trureturing-ci-check").display(),
                root.join("").display()
            )
        );
        assert!(!managed.join("request.json").exists());
        revision("ok").unwrap();
    }
}
