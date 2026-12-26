//! Only the current checkout's authenticated release contributes inventory.
//! The catalog and its precedence are selected outside this crate.
use crate::{Failure, FailureKind, Result, policy};
use flate2::read::MultiGzDecoder;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, path::Path};

// Values encode the archive's owner execute bit. The path-only projection
// never compares ordinary file contents against the archive.
pub(super) fn members(root: &Path) -> Result<HashMap<String, bool>> {
    let mut files = HashMap::new();
    let pin = root.join("Meta/tools-release.json");
    if !pin.is_file() {
        return Ok(files);
    }
    let data = fs::read(&pin).map_err(|e| Failure::io(&pin, e))?;
    let value: serde_json::Value = serde_json::from_slice(&data)
        .map_err(|e| Failure::new(FailureKind::Json, format!("{}: {e}", pin.display())))?;
    let object = value
        .as_object()
        .ok_or_else(|| Failure::invalid("Meta/tools-release.json requires a JSON object"))?;
    let digest = match object.get("sha256") {
        Some(serde_json::Value::String(s)) => s.as_str(),
        Some(serde_json::Value::Null) => "",
        None => {
            return Err(Failure::new(
                FailureKind::KeyNotFound,
                "Missing sha256 in Meta/tools-release.json",
            ));
        }
        _ => {
            return Err(Failure::invalid(
                "Meta/tools-release.json requires a string sha256",
            ));
        }
    };
    if !policy::valid_digest(digest.as_bytes()) {
        return Err(Failure::data("invalid SHA-256 in Meta/tools-release.json"));
    }
    let archive = root
        .join("build/tools-releases")
        .join(format!("{digest}.tar.gz"));
    let bytes = fs::read(&archive).map_err(|e| Failure::io(&archive, e))?;
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if !policy::equal(hash.as_bytes(), digest.as_bytes()) {
        return Err(Failure::data(format!(
            "tools release digest mismatch: {}",
            archive.display()
        )));
    }
    let invalid = |e: std::io::Error| Failure::data(format!("{}: {e}", archive.display()));
    let mut reader = tar::Archive::new(MultiGzDecoder::new(bytes.as_slice()));
    for item in reader.entries().map_err(invalid)? {
        let mut entry = item.map_err(invalid)?;
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            continue;
        }
        let name = entry.path_bytes();
        let path = std::str::from_utf8(&name)
            .map_err(|_| Failure::data("invalid tools release member: invalid UTF-8"))?;
        if !policy::release_entry(
            kind.is_file(),
            policy::declared(path.as_bytes(), b"tools"),
            policy::repository_path(&path.encode_utf16().collect::<Vec<_>>()),
        ) {
            return Err(Failure::data(format!(
                "invalid tools release member: {path}"
            )));
        }
        let executable = entry.header().mode().map_err(invalid)? & 0o100 != 0;
        let key = path.to_owned();
        // Reading through the member also rejects a truncated final file.
        let size = entry.size();
        if std::io::copy(&mut entry, &mut std::io::sink()).map_err(invalid)? != size {
            return Err(Failure::data(format!(
                "incomplete tools release member: {key}"
            )));
        }
        if files.insert(key.clone(), executable).is_some() {
            return Err(Failure::new(
                FailureKind::Argument,
                format!("An item with the same key has already been added. Key: {key}"),
            ));
        }
    }
    if files.is_empty() {
        return Err(Failure::data("empty tools release"));
    }
    Ok(files)
}
