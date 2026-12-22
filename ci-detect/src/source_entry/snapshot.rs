use super::{Result, git, process};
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

#[derive(Default)]
pub(super) struct Snapshot {
    pub files: IndexMap<String, Entry>,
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
                return Err(format!(
                    "Repository path is duplicated or case-colliding: {path}."
                ));
            }
            match policy::semantic::snapshot_body(
                semantic_path::historical(path) >= 2,
                std::str::from_utf8(file.bytes()).is_ok(),
                file.identity
                    .as_deref()
                    .is_none_or(semantic_path::trusted_blob),
            ) {
                1 => return Err(format!("Repository file must be strict UTF-8: {path}.")),
                2 => {
                    return Err(format!(
                        "Repository file has an invalid trusted Git blob identity: {path}."
                    ));
                }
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
            managed,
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
fn load(root: &Path, path: &str, read_body: bool) -> Result<Option<Entry>> {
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
    let body = if kind != 0
        && policy::snapshot::read(true, read_body || git_projection::document(path), false) == 1
    {
        Some(Arc::from(
            fs::read(&full).map_err(|e| format!("{}: {e}", full.display()))?,
        ))
    } else {
        None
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
    let (tracked, untracked) = git::index(root, paths)?;
    let pin = root.join(git::PIN);
    if pin.is_file() {
        let bytes = fs::read(&pin).map_err(|e| super::read_error(&pin, e))?;
        super::retired::verify_pin(root, &bytes)?;
        return Err("native tools release expansion unavailable".into());
    }
    let paths: Vec<_> = tracked
        .iter()
        .map(|r| r.path.clone())
        .chain(untracked)
        .collect();
    let order = git_inventory::merge(git_inventory::Inventory {
        paths: paths.clone(),
        tracked: tracked.len(),
        pinned: 0,
    })
    .map_err(|_| "invalid native Git inventory")?;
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
                scope.spawn(move || {
                    for (&i, out) in rows.iter().zip(results) {
                        if out.is_ok() {
                            *out = load(root, &paths[i], read_body(&paths[i]));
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
    let plan = projection(&rows, requested)?;
    let blobs = git::batch(root, &rows, &plan)?;
    let mut snapshot = Snapshot::default();
    snapshot.append(rows, plan, &blobs)?;
    snapshot.links(managed, None)?;
    if snapshot.files.contains_key(git::PIN) && retired.is_none() {
        super::retired::verify_revision(root, &snapshot)?;
        return Err("native tools release expansion unavailable".into());
    }
    if let Some(paths) = retired {
        snapshot.add_retired(paths)?;
    }
    Ok(snapshot)
}

impl Snapshot {
    // Release members only contribute paths. Git inventory and link checks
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

    pub(super) fn append(
        &mut self,
        rows: Vec<git::Row>,
        plan: git_projection::ProjectionPlan,
        blobs: &[Option<Arc<[u8]>>],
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
            self.inventory.insert(row.path.clone(), Some(row.mode));
            if self.files.insert(row.path.clone(), entry).is_some() {
                return Err(format!("duplicate repository entry: {}", row.path));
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
            let entry = load(root, &file, true).unwrap().unwrap();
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
            assert_eq!(load(root, &path, true).err(), Some(expected));
        }
    }
}
