use super::{ROOT, Result, invalid};
use rustix::fd::OwnedFd;
use rustix::fs::{Mode, OFlags, open, openat};
use std::{
    fs::{self, File},
    io::Read,
};
use toml::{Table, Value};

pub fn fragment(name: &str) -> bool {
    let Some(parts) = name
        .strip_prefix("FILEMAP.")
        .and_then(|s| s.strip_suffix(".toml"))
    else {
        return false;
    };
    parts.split('.').all(|part| {
        part.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

pub fn tables<'a>(raw: &'a Value, location: &str) -> Result<Vec<&'a Table>> {
    let rows = raw
        .as_array()
        .and_then(|a| a.iter().map(Value::as_table).collect::<Option<Vec<_>>>())
        .ok_or_else(|| invalid(location, "files must be an array containing only tables"))?;
    if rows.is_empty() {
        return Err(invalid(location, "files must contain at least one entry"));
    }
    Ok(rows)
}

fn read_document(parent: &OwnedFd, name: &str, included: bool) -> Result<Table> {
    let location = format!("Meta/{name}");
    let unavailable = || invalid(&location, "included file is unavailable in this snapshot");
    let absolute = std::path::absolute(&location).map_err(|error| error.to_string())?;
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let descriptor = openat(parent, name, flags, Mode::empty()).map_err(|e| {
        if e == rustix::io::Errno::LOOP {
            invalid(&location, "FILEMAP sources must be regular files")
        } else if included {
            unavailable()
        } else if e == rustix::io::Errno::NOENT {
            format!("Could not find file '{}'.", absolute.display())
        } else if e == rustix::io::Errno::ACCESS {
            format!("Access to the path '{}' is denied.", absolute.display())
        } else {
            format!("{location}: {e}")
        }
    })?;
    let mut file = File::from(descriptor);
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if metadata.is_dir() {
        return Err(if included {
            unavailable()
        } else {
            format!("Access to the path '{}' is denied.", absolute.display())
        });
    }
    if !metadata.is_file() {
        return Err(invalid(&location, "FILEMAP sources must be regular files"));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    parse_bytes(bytes.as_slice(), &location)
}

pub(super) fn parse_bytes(bytes: &[u8], location: &str) -> Result<Table> {
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        return Err(invalid(&location, "bytes contain a UTF-8 BOM"));
    }
    if !super::super::policy::canonical_manifest_lines(&bytes) {
        return Err(invalid(
            &location,
            "bytes must be strict UTF-8 without BOM/CR and end in LF",
        ));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| invalid(&location, "bytes are not strict UTF-8"))?;
    toml::from_str(text).map_err(|e| invalid(&location, format!("invalid TOML: {e}")))
}

pub fn documents() -> Result<Vec<(String, Table)>> {
    let root_path = std::path::absolute(ROOT).map_err(|error| error.to_string())?;
    let meta = open(
        "Meta",
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::DIRECTORY,
        Mode::empty(),
    )
    .map_err(|e| {
        if fs::symlink_metadata("Meta").is_ok_and(|m| m.is_symlink()) {
            format!("non-regular repository entry {ROOT}: repository entry has a symlink ancestor")
        } else if matches!(e, rustix::io::Errno::NOENT | rustix::io::Errno::NOTDIR) {
            format!(
                "Could not find a part of the path '{}'.",
                root_path.display()
            )
        } else {
            format!("{ROOT}: {e}")
        }
    })?;
    collect(|name, included| read_document(&meta, name, included))
}

pub(super) fn captured(
    contents: &std::collections::HashMap<String, String>,
) -> Result<Vec<(String, Table)>> {
    collect(|name, _| {
        let path = format!("Meta/{name}");
        let text = contents
            .get(&path)
            .ok_or_else(|| format!("plain FILEMAP missing from snapshot: {path}"))?;
        parse_bytes(text.as_bytes(), &path)
    })
}

fn collect(read: impl Fn(&str, bool) -> Result<Table>) -> Result<Vec<(String, Table)>> {
    let root = read("FILEMAP.toml", false)?;
    let version = root.get("schema_version").and_then(Value::as_integer);
    if !matches!(version, Some(2..=6)) {
        return Err(invalid(ROOT, "root schema_version must be 2, 3, 4, 5 or 6"));
    }
    let mut documents = Vec::new();
    if let Some(raw) = root.get("include") {
        let names=raw.as_array().and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
            .filter(|a| !a.is_empty() && a.iter().all(|n|fragment(n)))
            .ok_or_else(||invalid(ROOT,"include must be a nonempty array of FILEMAP.<scope>.toml names; scope segments use lowercase letters and digits, separated by dots"))?;
        if names.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(invalid(
                ROOT,
                "include names must be unique and ordinally sorted",
            ));
        }
        for name in names {
            let doc = read(name, true)?;
            let location = format!("Meta/{name}");
            if doc.len() != 2
                || doc.get("schema_version").and_then(Value::as_integer) != version
                || !doc.contains_key("files")
            {
                return Err(invalid(
                    &location,
                    format!(
                        "included files require exactly schema_version = {} and nonempty files tables; nested include, resources, and residence_policy are not allowed",
                        version.unwrap()
                    ),
                ));
            }
            tables(&doc["files"], &location)?;
            documents.push((location, doc));
        }
    }
    documents.insert(0, (ROOT.to_owned(), root));
    Ok(documents)
}
