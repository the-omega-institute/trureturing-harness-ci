use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fmt::Write as _,
    fs::{self, File, Metadata},
    io::{self, Read, Seek},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};

use super::{
    RouteResult,
    decision::{DIRECTORY_FILE_LIMIT, has_room},
    input::{json_error, utf8},
    policy::{Policy, below},
    semantic::Coordinate,
};

pub(super) const PIN: &str = "Meta/tools-release.json";

pub(super) fn relative(path: &str) -> bool {
    !path.contains(['\\', '\0']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

pub(super) fn read_file(root: &Path, relative: &str) -> RouteResult<Vec<u8>> {
    let path = root.join(relative);
    fs::read(&path).map_err(|error| file_error(&path, error))
}

fn file_error(path: &Path, error: io::Error) -> String {
    let path_display = path.display();
    match error.kind() {
        io::ErrorKind::NotFound if path.parent().is_some_and(Path::is_dir) => {
            format!("Could not find file '{path_display}'.")
        }
        io::ErrorKind::NotFound => format!("Could not find a part of the path '{path_display}'."),
        io::ErrorKind::PermissionDenied | io::ErrorKind::IsADirectory => {
            format!("Access to the path '{path_display}' is denied.")
        }
        _ => error.to_string(),
    }
}

pub(super) fn git(root: &Path, args: &[&str]) -> RouteResult<Vec<u8>> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = utf8(&output.stderr)?.trim();
    if error.is_empty() {
        return Err(format!("git {} failed", args.join(" ")));
    }
    Err(error.to_owned())
}

fn records(bytes: &[u8]) -> RouteResult<impl Iterator<Item = RouteResult<&str>>> {
    let bytes = if bytes.is_empty() {
        bytes
    } else {
        bytes
            .strip_suffix(b"\0")
            .ok_or("git index emitted an unterminated entry")?
    };
    Ok(bytes
        .split(|byte| *byte == 0)
        .filter(move |_| !bytes.is_empty())
        .map(utf8))
}

fn tracked(bytes: &[u8]) -> RouteResult<BTreeMap<String, String>> {
    let mut paths = BTreeMap::new();
    for entry in records(bytes)? {
        let entry = entry?;
        let (metadata, path) = entry
            .split_once('\t')
            .filter(|(metadata, _)| !metadata.is_empty())
            .ok_or("git index emitted invalid metadata")?;
        let fields: Vec<_> = metadata.split(' ').collect();
        if let [mode, _, "0"] = fields.as_slice()
            && !paths.contains_key(path)
        {
            paths.insert(path.to_owned(), (*mode).to_owned());
        } else {
            return Err(format!("unmerged or duplicate repository entry: {path}"));
        }
    }
    Ok(paths)
}

pub(super) fn inventory(
    root: &Path,
    policy: &Policy,
    archive: bool,
    git: &impl Fn(&Path, &[&str]) -> RouteResult<Vec<u8>>,
) -> RouteResult<BTreeSet<String>> {
    let tracked = tracked(&git(root, &["ls-files", "--stage", "-z"])?)?;
    let untracked = git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let untracked = records(&untracked)?.collect::<RouteResult<Vec<_>>>()?;
    let released = if archive {
        release_members(root)?
    } else {
        BTreeMap::new()
    };
    if released.keys().any(|path| tracked.contains_key(path)) {
        return Err("candidate contains both tracked tools and a tools release pin".into());
    }

    let paths: BTreeSet<_> = tracked
        .keys()
        .chain(released.keys())
        .map(String::as_str)
        .chain(untracked)
        .collect();
    let mut ancestors = HashSet::new();
    let mut present = BTreeSet::new();
    let mut links = BTreeMap::new();
    for path in paths {
        if !relative(path) {
            return Err(format!("git emitted an invalid repository path: {path}"));
        }
        if let Some(mode) = tracked.get(path)
            && !matches!(mode.as_str(), "100644" | "100755" | "120000")
        {
            return Err(format!(
                "non-regular repository entry {path} has git mode {mode}"
            ));
        }
        plain_ancestors(root, path, &mut ancestors)?;
        let full = root.join(path);
        let metadata = metadata(&full)?;
        if let Some(expected_executable) = released.get(path)
            && !metadata.as_ref().is_some_and(|metadata| {
                metadata.is_file()
                    && (metadata.permissions().mode() & 0o100 != 0) == *expected_executable
            })
        {
            return Err(format!(
                "installed file differs from pinned tools release: {path}"
            ));
        }
        let Some(metadata) = metadata else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            let target = fs::read_link(full).map_err(|error| error.to_string())?;
            let target = utf8(target.as_os_str().as_encoded_bytes())?;
            links.insert(path.to_owned(), target.to_owned());
        } else if metadata.is_dir() {
            return Err(format!(
                "non-regular repository entry {path} is a directory"
            ));
        } else if !metadata.is_file() {
            return Err(format!(
                "non-regular repository entry {path} is not a plain file"
            ));
        }
        present.insert(path.to_owned());
    }
    validate_links(policy, &present, &links)?;
    Ok(present)
}

fn metadata(path: &Path) -> RouteResult<Option<Metadata>> {
    match path.symlink_metadata() {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(file_error(path, error)),
    }
}

pub(super) fn plain_ancestors(
    root: &Path,
    path: &str,
    inspected: &mut HashSet<PathBuf>,
) -> RouteResult<()> {
    let mut ancestor = root.to_owned();
    if let Some((parent, _)) = path.rsplit_once('/') {
        for part in parent.split('/') {
            ancestor.push(part);
            if inspected.insert(ancestor.clone())
                && metadata(&ancestor)?.is_some_and(|meta| meta.file_type().is_symlink())
            {
                return Err(non_regular(path, "repository entry has a symlink ancestor"));
            }
        }
    }
    Ok(())
}

fn non_regular(path: &str, reason: &str) -> String {
    format!("non-regular repository entry {path}: {reason}")
}

fn validate_links(
    policy: &Policy,
    paths: &BTreeSet<String>,
    links: &BTreeMap<String, String>,
) -> RouteResult<()> {
    if links.is_empty() {
        return Ok(());
    }
    if policy
        .documents
        .iter()
        .any(|path| !paths.contains(path) || links.contains_key(path))
    {
        return Err(non_regular(
            super::policy::FILEMAP,
            "a plain FILEMAP must be present in the same snapshot",
        ));
    }
    for (path, target) in links {
        let link = policy
            .links
            .get(path)
            .filter(|link| link.target == *target)
            .ok_or_else(|| {
                non_regular(
                    path,
                    "symlink target must exactly match its FILEMAP declaration",
                )
            })?;
        let resolved = &link.resolved;
        if links
            .keys()
            .any(|other| resolved == other || below(resolved, other))
        {
            return Err(non_regular(
                path,
                "symlink target must have no symlink ancestors or chains",
            ));
        }
        if link.directory {
            let prefix = format!("{resolved}/");
            let mut members = paths
                .range(prefix.clone()..)
                .take_while(|item| item.starts_with(&prefix))
                .peekable();
            if paths.contains(resolved)
                || members.peek().is_none()
                || members.any(|member| links.contains_key(member))
            {
                return Err(non_regular(
                    path,
                    "target directory must contain plain files, all present in the same snapshot",
                ));
            }
        } else if !paths.contains(resolved) {
            return Err(non_regular(
                path,
                "plain target file must be present in the same snapshot",
            ));
        }
    }
    Ok(())
}

fn release_members(root: &Path) -> RouteResult<BTreeMap<String, bool>> {
    let pin = read_file(root, PIN)?;
    let text = utf8(&pin)?;
    let pin: serde_json::Value =
        serde_json::from_str(text).map_err(|error| json_error(text, error, "tools release pin"))?;
    let digest = pin
        .get("sha256")
        .and_then(serde_json::Value::as_str)
        .filter(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
        .ok_or_else(|| format!("invalid SHA-256 in {PIN}"))?;

    let path = root
        .join("build/tools-releases")
        .join(format!("{digest}.tar.gz"));
    let mut archive = File::open(&path).map_err(|error| file_error(&path, error))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = archive
            .read(&mut buffer)
            .map_err(|error| file_error(&path, error))?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    let actual: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if actual != digest {
        return Err(format!("tools release digest mismatch: {}", path.display()));
    }
    archive.rewind().map_err(|error| file_error(&path, error))?;
    let mut archive = tar::Archive::new(GzDecoder::new(archive));
    let mut members = BTreeMap::new();
    for entry in archive.entries().map_err(|error| error.to_string())? {
        let mut entry = entry.map_err(|error| error.to_string())?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let name = utf8(&entry.path_bytes())?.to_owned();
        if !entry.header().entry_type().is_file() || !name.starts_with("tools/") || !relative(&name)
        {
            return Err(format!("invalid tools release member: {name}"));
        }
        let mode = entry.header().mode().map_err(|error| error.to_string())?;
        let size = io::copy(&mut entry, &mut io::sink()).map_err(|error| error.to_string())?;
        if size != entry.size() {
            return Err(format!("truncated tools release member: {name}"));
        }
        if members.insert(name.clone(), mode & 0o100 != 0).is_some() {
            return Err(format!(
                "An item with the same key has already been added. Key: {name}"
            ));
        }
    }
    if members.is_empty() {
        return Err("empty tools release".into());
    }
    Ok(members)
}

fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or(".", |(parent, _)| parent)
}

fn excluded(path: &str) -> bool {
    const PREFIXES: [&str; 4] = [
        "docs/develop/",
        "Meta/Digestion/backfill/",
        "Meta/Digestion/atoms/sha256/",
        "Golden/Frozen/state/",
    ];
    matches!(path, "lake-manifest.json" | "Meta/BACKFILL.yaml")
        || PREFIXES.iter().any(|prefix| path.starts_with(prefix))
        || path.starts_with("Blueprint/") && path.ends_with(".md")
        || path
            .strip_prefix("Problems/")
            .and_then(|leaf| leaf.strip_suffix(".md"))
            .is_some_and(|slug| {
                slug.split('-').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase())
                })
            })
}

pub(super) fn capacity(
    paths: &BTreeSet<String>,
    policy: &Policy,
    coordinate: &Coordinate,
    stem: &str,
) -> Option<String> {
    let mut counts = BTreeMap::new();
    for path in paths.iter().filter(|path| !excluded(path)) {
        *counts.entry(directory(path)).or_insert(0usize) += 1;
    }
    let mut failures = Vec::new();
    for output in [
        format!("{stem}.lean"),
        format!("Blueprint/{stem}.scribe.cs"),
    ] {
        let bucket = directory(&output);
        let present = paths.contains(&output);
        let current = counts.get(bucket).copied().unwrap_or(0);
        if has_room(current, present) {
            continue;
        }
        let parent = directory(bucket);
        let bucket_name = bucket.rsplit('/').next().unwrap_or(bucket);
        let mut siblings = BTreeMap::new();
        if let Some(stratum) = coordinate.stratum
            && policy.domains.get(bucket_name) == Some(&stratum)
        {
            siblings.extend(
                policy
                    .domains
                    .iter()
                    .filter(|(_, assigned)| **assigned == stratum)
                    .map(|(domain, _)| (domain.as_str(), 0)),
            );
        }
        for (&other, &count) in counts
            .iter()
            .filter(|(other, _)| directory(other) == parent)
        {
            if let Some((_, name)) = other.rsplit_once('/') {
                siblings.insert(name, count);
            }
        }
        let mut summary = String::new();
        for (index, (name, count)) in siblings.into_iter().enumerate() {
            if index != 0 {
                summary.push_str(", ");
            }
            write!(&mut summary, "{name}={count}").unwrap();
        }
        let projected = current as u128 + u128::from(!present);
        failures.push(format!(
            "bucket at capacity — 只裂不迁: {bucket} projected occupancy {projected} exceeds maximum {DIRECTORY_FILE_LIMIT}; split only, choose a sibling bucket or a new bucket, or create a subdomain in this bucket. Same-stratum buckets: {summary}"
        ));
    }
    (!failures.is_empty()).then(|| failures.join(" "))
}
