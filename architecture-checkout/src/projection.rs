use crate::{
    Failure, File, Result, exists, git, links, order,
    policy::{self, Probe},
    read_body, release, supports_file,
};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    os::unix::fs::PermissionsExt,
    path::Path,
};

pub(super) fn reject(name: &str, message: &str) -> Failure {
    Failure::invalid(format!("non-regular repository entry {name}: {message}"))
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(Failure::io(path, e)),
    }
}

pub(super) fn ancestors(root: &Path, path: &str, inspected: &mut HashSet<String>) -> Result<()> {
    for (slash, _) in path.match_indices('/') {
        let part = &path[..slash];
        if !inspected.contains(part) {
            if metadata(&root.join(part))?.is_some_and(|m| m.is_symlink()) {
                return Err(reject(path, "repository entry has a symlink ancestor"));
            }
            inspected.insert(part.to_owned());
        }
    }
    Ok(())
}

pub(super) fn read(root: &Path, git: &dyn git::Git) -> Result<Vec<File>> {
    let base = std::path::absolute(root).map_err(|e| Failure::io(root, e))?;
    let index = git::index(&base, git)?;
    let mut names = git::others(&base, git)?;
    let release = release::members(&base)?;
    if release
        .keys()
        .any(|p| !policy::projected(index.contains_key(p), true))
    {
        return Err(Failure::data(
            "candidate contains both tracked tools and a tools release pin",
        ));
    }
    names.extend(index.keys().cloned());
    names.extend(release.keys().cloned());
    order(&mut names);
    names.dedup();
    let mut inspected = HashSet::new();
    let mut docs = HashMap::new();
    let mut aliases = Vec::new();
    let mut effective = HashSet::new();
    for name in &names {
        let path = name.as_str();
        if !policy::repository_path(&path.encode_utf16().collect::<Vec<_>>()) {
            return Err(Failure::invalid(format!(
                "git emitted an invalid repository path: {path}"
            )));
        }
        if let Some(mode) = index.get(path)
            && !policy::mode(mode == "100644", mode == "100755", mode == "120000")
        {
            return Err(Failure::invalid(format!(
                "non-regular repository entry {path} has git mode {mode}"
            )));
        }
        ancestors(&base, path, &mut inspected)?;
        let full = base.join(path);
        let meta = metadata(&full)?;
        let document = links::document(path);
        let supported = meta.as_ref().is_some_and(|m| supports_file(m, document));
        let valid = release.get(path).is_none_or(|expected| {
            policy::installed(
                supported,
                meta.as_ref()
                    .is_some_and(|m| m.permissions().mode() & 0o111 != 0),
                *expected,
            )
        });
        match policy::probe(
            valid,
            meta.as_ref().is_some_and(fs::Metadata::is_symlink),
            meta.as_ref().is_some_and(fs::Metadata::is_dir),
            meta.is_some(),
            supported,
            document,
        ) {
            Probe::Drift => {
                return Err(Failure::data(format!(
                    "installed file differs from pinned tools release: {path}"
                )));
            }
            Probe::Directory => {
                return Err(Failure::invalid(format!(
                    "non-regular repository entry {path} is a directory"
                )));
            }
            Probe::Irregular => {
                return Err(Failure::invalid(format!(
                    "non-regular repository entry {path} is not a plain file"
                )));
            }
            Probe::Missing => continue,
            Probe::Alias => {
                let raw = fs::read_link(&full).map_err(|e| Failure::io(&full, e))?;
                let target = raw.into_os_string().into_string().map_err(|_| {
                    reject(
                        &full.display().to_string(),
                        "symlink target must be strict UTF-8",
                    )
                })?;
                aliases.push((path, target));
            }
            Probe::Document => {
                docs.insert(path, read_body(&full)?);
            }
            Probe::File => {}
        }
        effective.insert(path);
    }
    links::validate(&base, &names, &effective, &aliases, &docs, &mut inspected)?;
    Ok(names
        .iter()
        .filter_map(|name| {
            let full_path = root.join(name);
            let live = effective.contains(name.as_str());
            policy::present(live, live && exists(&full_path)).then(|| File {
                relative_path: name.clone(),
                full_path,
            })
        })
        .collect())
}
