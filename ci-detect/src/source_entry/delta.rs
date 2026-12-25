//! Protected delta needs the installed project inventory and source bodies.
//! Keep its historical selector separate from the source/scope member list.
use super::{
    Result,
    git::{self, PIN},
    process, registration, retired,
    snapshot::{self, Snapshot},
};
use crate::{
    git_release::{self, Changes},
    historical_delta::Inputs,
    policy,
};
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};

pub(super) const MAP: &str = "Meta/FILEMAP.toml";
const LIMIT: usize = 4 * 1024 * 1024;

pub(super) struct Baseline {
    pub snapshot: Snapshot,
    pub projects: BTreeMap<String, String>,
}

fn removed(before: &Snapshot, current: &Snapshot) -> bool {
    let (Some(old), Some(new)) = (before.files.get(MAP), current.files.get(MAP)) else {
        return false;
    };
    old.mode == "100644"
        && current.index_mode(MAP) == Some(old.mode)
        && new.mode == old.mode
        && old
            .body
            .as_deref()
            .zip(new.body.as_deref())
            .is_some_and(|(a, b)| registration::removed(a, b))
}

fn active(snapshot: &Snapshot) -> bool {
    snapshot
        .inventory
        .keys()
        .chain(snapshot.files.keys())
        .any(|p| p == PIN || p == "tools" || git_release::tool(p))
}

fn absent(root: &Path, path: &str) -> Result<bool> {
    if !retired::absent(&root.join(path)) {
        return Ok(false);
    }
    for (i, _) in path.match_indices('/') {
        if fs::symlink_metadata(root.join(&path[..i])).is_ok_and(|m| m.is_symlink()) {
            return Err(format!(
                "non-regular repository entry {path}: repository entry has a symlink ancestor"
            ));
        }
    }
    Ok(true)
}

// Ignored report files are allowed. A stamp or an obstructed directory
// anywhere under tools prevents use of the installed projection.
fn ordinary_tree(root: &Path) -> std::io::Result<bool> {
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Ok(false);
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                return Ok(false);
            }
            if kind.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    Ok(true)
}

fn obstruction(root: &Path) -> Result<bool> {
    if !absent(root, PIN)? {
        return Ok(true);
    }
    let tools = root.join("tools");
    Ok(!retired::absent(&tools)
        && (!retired::absent(&tools.join(".release-sha256"))
            || !ordinary_tree(&tools).unwrap_or(false)))
}

fn reply(output: process::Output<Vec<u8>>, removed: bool) -> Result<Option<Inputs>> {
    if output.code != 0 || !output.error.is_empty() {
        let message = process::strict(&output.error)?.trim_end();
        if policy::delta_selector_unavailable(
            removed,
            output.code,
            output.data.is_empty(),
            message.starts_with("unknown field `registration_removed`,"),
        ) {
            return Ok(None);
        }
        return Err(format!("protected delta inputs: {message}"));
    }
    serde_json::from_slice(&output.data).map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct Request<'a> {
    digest: &'a str,
    change_count: usize,
    pin_deleted: bool,
    candidate_has_release_paths: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    registration_removed: Option<bool>,
}

pub(super) fn read(
    root: &Path,
    managed: &Path,
    revision: &str,
    current: &Snapshot,
    changes: &Changes,
) -> Result<Option<(Vec<String>, Baseline)>> {
    let executable = managed.with_file_name("trureturing-admission");
    if !executable.is_file() {
        return Ok(None);
    }
    let declaration = policy::delta_declaration(changes.len(), changes.get(MAP).copied());
    let selection = if declaration {
        git::ReleaseRead::WithDeclaration
    } else {
        git::ReleaseRead::Gateway
    };
    let previous = git::release_entries(selection, root, managed, revision)?;
    if retired::source(&previous) != 1 {
        return Ok(None);
    }
    let digest = retired::digest(previous.files[PIN].bytes())?;
    let archive = format!("build/tools-releases/{digest}.tar.gz");
    if !absent(root, &archive)? {
        return Ok(None);
    }
    let registration_removed = declaration && removed(&previous, current);
    let request = serde_json::to_vec(&Request {
        digest: &digest,
        change_count: changes.len(),
        pin_deleted: changes.get(PIN) == Some(&2),
        candidate_has_release_paths: active(current) || obstruction(root)?,
        registration_removed: registration_removed.then_some(true),
    })
    .map_err(|e| e.to_string())?;
    let output = process::helper(
        root,
        executable
            .to_str()
            .ok_or("invalid admission executable path")?,
        &["protected-delta-inputs"],
        &request,
        LIMIT,
    )?;
    let Some(inputs) = reply(output, registration_removed)? else {
        return Ok(None);
    };
    let mut snapshot = snapshot::baseline(root, managed, revision, Some(&inputs.paths))?;
    for path in &inputs.paths {
        if let Some(body) = inputs.sources.get(path) {
            snapshot.files[path].body = Some(Arc::from(body.as_bytes()));
        }
    }
    if snapshot.decode().is_ok() && !super::reg::readable(&snapshot) {
        return Ok(None);
    }
    if !absent(root, &archive)? || obstruction(root)? {
        return Ok(None);
    }
    let mut scope = vec!["tools".to_owned(), PIN.to_owned()];
    if declaration {
        scope.push(MAP.to_owned());
    }
    // The live check needs just the inventory and policy documents. Only the
    // two-change case selects FILEMAP, whose bytes the reader always retains.
    let live = snapshot::selected(root, managed, scope, |_| false)?;
    let present = active(&live);
    if !policy::retired_eligible(
        executable.is_file(),
        absent(root, &archive)?,
        present,
        !declaration || (!present && removed(&previous, &live)),
    ) {
        return Ok(None);
    }
    Ok(Some((
        inputs.paths,
        Baseline {
            snapshot,
            projects: inputs.projects,
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::super::snapshot::Entry;
    use super::*;
    use std::os::unix::fs::symlink;

    fn output(code: i32, out: &[u8], err: &[u8]) -> process::Output<Vec<u8>> {
        process::Output {
            code,
            data: out.to_vec(),
            error: err.to_vec(),
        }
    }

    #[test]
    fn fallback_is_specific_to_no_selection_or_the_older_selector() {
        let unknown = b"unknown field `registration_removed`, expected digest\n";
        assert!(reply(output(0, b"null", b""), false).unwrap().is_none());
        assert!(reply(output(1, b"", unknown), true).unwrap().is_none());
        for (code, data, removed) in [
            (0, "", true),
            (1, "null", true),
            (1, "", false),
            (2, "", true),
        ] {
            assert_eq!(
                reply(output(code, data.as_bytes(), unknown), removed).unwrap_err(),
                "protected delta inputs: unknown field `registration_removed`, expected digest"
            );
        }
        assert_eq!(
            reply(output(1, b"", b"\xff"), true).unwrap_err(),
            process::strict(b"\xff").unwrap_err()
        );
        assert!(reply(output(0, b"{", b""), true).is_err());
        let data = br#"{"paths":["tools/A.lean"],"projects":{"tools/a.csproj":"hash"},"sources":{"tools/A.lean":""}}"#;
        let inputs = reply(output(0, data, b""), true).unwrap().unwrap();
        assert_eq!(inputs.paths, ["tools/A.lean"]);
        assert_eq!(inputs.sources["tools/A.lean"], "");
        assert_eq!(inputs.projects["tools/a.csproj"], "hash");
    }

    #[test]
    fn registration_needs_both_modes_original_bytes_and_an_index_entry() {
        let make = |body: &[u8]| {
            let mut snapshot = Snapshot::default();
            snapshot.inventory.insert(MAP.into(), Some("100644".into()));
            snapshot.files.insert(
                MAP.into(),
                Entry {
                    body: Some(Arc::from(body)),
                    identity: None,
                    mode: "100644",
                },
            );
            snapshot
        };
        let old = make(b"files = [\n {pattern = 'Meta/tools-release.json'},\n]\n");
        let mut new = make(b"files = [\n]\n");
        assert!(removed(&old, &new));
        new.inventory[MAP] = None;
        assert!(!removed(&old, &new));
        new.inventory[MAP] = Some("100755".into());
        assert!(!removed(&old, &new));
        new.inventory[MAP] = Some("100644".into());
        new.files[MAP].mode = "100755";
        assert!(!removed(&old, &new));
        new.files[MAP].mode = "100644";
        new.files[MAP].body = None;
        assert!(!removed(&old, &new));
    }

    #[test]
    fn ignored_reports_do_not_hide_a_stamp_link_or_active_inventory() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("tools/report")).unwrap();
        fs::write(root.join("tools/report/content"), "ok").unwrap();
        assert!(!obstruction(root).unwrap());
        for path in ["tools/.release-sha256", "tools/report/link"] {
            let item = root.join(path);
            symlink("missing", &item).unwrap();
            assert!(obstruction(root).unwrap());
            fs::remove_file(item).unwrap();
        }
        assert!(!obstruction(root).unwrap());
        symlink("tools", root.join("Meta")).unwrap();
        assert!(obstruction(root).unwrap_err().contains("symlink ancestor"));
        let mut snapshot = Snapshot::default();
        for path in [PIN, "tools", "tools/late.lean", "toolshed/x"] {
            snapshot.inventory.clear();
            snapshot.inventory.insert(path.into(), None);
            assert_eq!(active(&snapshot), path != "toolshed/x");
        }
    }
}
