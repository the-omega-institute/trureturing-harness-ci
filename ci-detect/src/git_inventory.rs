//! Scope and combine current Git inventories before ordered filesystem probes.
use crate::policy;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Scope {
    root: Option<PathBuf>,
    paths: Option<Vec<String>>,
}

// Git must handle exclusions and other pathspec magic as one expression.
fn other_magic(path: &str) -> bool {
    path.starts_with(':') && !path.starts_with(":(literal)") && !path.starts_with(":(glob)")
}

fn plain(root: &Path, prefix: &str) -> bool {
    let mut dir = root.to_owned();
    prefix.split('/').all(|part| {
        dir.push(part);
        fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir())
    })
}

fn scopes(request: Scope, limit: usize) -> Result<Vec<Vec<String>>, i32> {
    let Some(paths) = request.paths else {
        return Ok(vec![vec![]]);
    };
    if paths.is_empty() {
        return Ok(vec![vec!["--".into()]]);
    }
    let magic = paths.iter().any(|p| other_magic(p));
    let mut batches = Vec::new();
    let mut batch = vec!["--".to_owned()];
    let mut used = 0;
    let mut add = |arg: String| {
        let extra = arg.len() + 1 + size_of::<usize>();
        if policy::git_scope_break(magic, batch.len() > 1, used, extra, limit) {
            batches.push(std::mem::replace(&mut batch, vec!["--".into()]));
            used = 0;
        }
        used += extra;
        batch.push(arg);
    };
    for path in paths {
        if let (Some(root), Some(prefix)) = (
            &request.root,
            path.strip_prefix(":(glob)")
                .and_then(|s| s.strip_suffix("/*")),
        ) {
            let simple = !prefix.contains(['*', '?', '[', ']']);
            let valid =
                simple && policy::repository_path(&prefix.encode_utf16().collect::<Vec<_>>());
            let directory = !magic && valid && plain(root, prefix);
            if policy::git_expand_shallow(magic, simple, valid, directory) {
                for entry in fs::read_dir(root.join(prefix)).map_err(|_| -4)? {
                    let entry = entry.map_err(|_| -4)?;
                    if !entry.file_type().map_err(|_| -4)?.is_dir() {
                        let name = entry.file_name().into_string().map_err(|_| -2)?;
                        add(format!(":(literal){prefix}/{name}"));
                    }
                }
                continue;
            }
        }
        add(path);
    }
    // An empty shallow match does not grant an unrestricted query.
    if batch.len() > 1 {
        batches.push(batch);
    }
    Ok(batches)
}

pub(crate) fn untracked(mut data: &[u8]) -> Result<Vec<&str>, i32> {
    let mut paths = Vec::new();
    while !data.is_empty() {
        let end = policy::git_record_end(data).unwrap_or(data.len());
        if end != 0 {
            paths.push(std::str::from_utf8(&data[..end]).map_err(|_| -2)?);
        }
        data = data.get(end + 1..).unwrap_or_default();
    }
    Ok(paths)
}

#[derive(Deserialize)]
pub(crate) struct Inventory {
    pub(crate) paths: Vec<String>,
    pub(crate) tracked: usize,
    pub(crate) pinned: usize,
}

// The probe order is StringComparer.Ordinal (UTF-16), including supplementary characters.
pub(crate) fn merge(input: Inventory) -> Result<Vec<usize>, i32> {
    let end = input
        .tracked
        .checked_add(input.pinned)
        .filter(|n| *n <= input.paths.len())
        .ok_or(-1)?;
    let mut first = BTreeMap::new();
    for (i, path) in input.paths.into_iter().enumerate() {
        let ordinal = *first
            .entry(path.encode_utf16().collect::<Vec<_>>())
            .or_insert(i);
        if policy::git_inventory_conflict(
            ordinal < input.tracked,
            (input.tracked..end).contains(&i),
            false,
        ) {
            return Err(-3);
        }
    }
    Ok(first.into_values().collect())
}

fn scope_limit() -> usize {
    if cfg!(windows) { 16 * 1024 } else { 64 * 1024 }
}

pub(crate) fn literal_scopes(paths: Vec<String>) -> Result<Vec<Vec<String>>, i32> {
    // Only literal paths and FILEMAP documents. No shallow glob expansion.
    scopes(
        Scope {
            root: None,
            paths: Some(paths),
        },
        scope_limit(),
    )
}

fn run(operation: i32, data: &[u8]) -> Result<Vec<u8>, i32> {
    match operation {
        0 => {
            let input = serde_json::from_slice(data).map_err(|_| -1)?;
            serde_json::to_vec(&scopes(input, scope_limit())?)
        }
        1 => serde_json::to_vec(&untracked(data)?),
        2 => {
            let modes: Vec<(Option<String>, String)> =
                serde_json::from_slice(data).map_err(|_| -1)?;
            let changed = modes.iter().position(|(old, new)| {
                policy::git_inventory_conflict(old.is_some(), false, old.as_ref() != Some(new))
            });
            serde_json::to_vec(&changed)
        }
        3 => serde_json::to_vec(&merge(serde_json::from_slice(data).map_err(|_| -1)?)?),
        4..=7 | 11 => return crate::git_projection::run(operation, data),
        8..=9 => return crate::git_release::run(operation, data),
        10 => return crate::topology_debt::evaluate(data),
        _ => return Err(-1),
    }
    .map_err(|_| -1)
}

/// # Safety
/// The caller provides len readable bytes and a disjoint output pointer. On success
/// free the returned allocation exactly once with trureturing_git_inventory_free_v1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_git_inventory_v1(
    operation: i32,
    data: *const u8,
    len: i32,
    result: *mut *mut u8,
) -> i32 {
    if len < 0 || (len > 0 && data.is_null()) || result.is_null() || !result.is_aligned() {
        return -1;
    }
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len as usize) }
    };
    let value = match std::panic::catch_unwind(|| run(operation, bytes)).unwrap_or(Err(-1)) {
        Ok(value) => value,
        Err(code) => return code,
    };
    let Ok(size) = i32::try_from(value.len()) else {
        return -1;
    };
    unsafe {
        result.write(Box::into_raw(value.into_boxed_slice()).cast());
    }
    size
}

/// # Safety
/// Use only the exact pointer and positive length returned by a successful invocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_git_inventory_free_v1(data: *mut u8, len: i32) {
    if !data.is_null() && len > 0 {
        unsafe {
            drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                data,
                len as usize,
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plan(paths: &[&str], root: Option<&Path>) -> Vec<Vec<String>> {
        scopes(
            Scope {
                root: root.map(Path::to_owned),
                paths: Some(paths.iter().map(|s| s.to_string()).collect()),
            },
            10,
        )
        .unwrap()
    }

    #[test]
    fn preserve_explicit_scope_and_exclusions() {
        assert_eq!(run(0, br#"{"paths":null}"#).unwrap(), b"[[]]");
        assert_eq!(plan(&[], None), [["--"]]);
        assert_eq!(plan(&["a", "b"], None), [["--", "a"], ["--", "b"]]);
        assert_eq!(
            plan(&["a", ":(exclude)b"], None),
            [["--", "a", ":(exclude)b"]]
        );
        assert!(!policy::git_scope_break(false, true, 2, 8, 10));
        assert!(policy::git_scope_break(false, true, usize::MAX, 1, 10));
    }
    #[test]
    fn only_immediate_files_expand_as_literal_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("Meta/nested")).unwrap();
        fs::write(root.join("Meta/nested/unselected"), b"").unwrap();
        let input = [":(glob)Meta/*"];
        assert!(plan(&input, Some(root)).is_empty());
        fs::write(root.join("Meta/[name]"), b"").unwrap();
        assert_eq!(plan(&input, Some(root)), [["--", ":(literal)Meta/[name]"]]);
        assert_eq!(plan(&input, None), [["--", ":(glob)Meta/*"]]);
        assert_eq!(
            plan(&[":(glob)Meta/*", ":!Meta/[name]"], Some(root)),
            [["--", ":(glob)Meta/*", ":!Meta/[name]"]]
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("Meta", root.join("link")).unwrap();
            assert_eq!(
                plan(&[":(glob)link/nested/*"], Some(root)),
                [["--", ":(glob)link/nested/*"]]
            );
        }
    }
    #[test]
    fn preserve_untracked_names_and_exception_type() {
        assert_eq!(untracked(b"\0a\tb\0\0tail").unwrap(), ["a\tb", "tail"]);
        assert_eq!(untracked(b"bad\xff\0"), Err(-2));
        let mut target = std::ptr::null_mut();
        let len = unsafe { trureturing_git_inventory_v1(1, std::ptr::null(), 0, &mut target) };
        assert_eq!(len, 2);
        assert_eq!(unsafe { std::slice::from_raw_parts(target, 2) }, b"[]");
        unsafe {
            trureturing_git_inventory_free_v1(target, len);
        }
    }
    #[test]
    fn conflict_precedence_and_utf16_union() {
        assert_eq!(
            run(2, br#"[[null,"a"],["b","b"],["c","d"]]"#).unwrap(),
            b"2"
        );
        assert_eq!(run(2, br#"[[null,"a"],["b","b"]]"#).unwrap(), b"null");
        assert_eq!(
            run(3, br#"{"paths":["a","a"],"tracked":1,"pinned":1}"#),
            Err(-3)
        );
        assert_eq!(
            run(
                3,
                br#"{"paths":["\ue000","\ud800\udc00","a","a","\ue000"],"tracked":1,"pinned":2}"#
            )
            .unwrap(),
            b"[2,1,0]"
        );
        assert_eq!(run(3, br#"{"paths":[],"tracked":1,"pinned":1}"#), Err(-1));
    }
}
