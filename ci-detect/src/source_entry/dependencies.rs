//! The installed reader supplements a report snapshot, never the original
//! repository. The optional historical handoff runs earlier, before planning.
use super::{
    Prepared, Result,
    git::PIN,
    materials, process,
    snapshot::{Entry, Snapshot},
};
use crate::{
    git_release, policy,
    report_sources::{REGISTRATIONS, sha256_hex},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use indexmap::IndexMap;
use serde::Serialize;
use std::{env, path::Path, sync::Arc};

const BINDING: &str = REGISTRATIONS[2];
const SOURCE_LIMIT: usize = 64 * 1024 * 1024;

pub type Sources = IndexMap<String, Arc<[u8]>>;
type Reply = Result<process::Output<Vec<u8>>>;

pub(super) struct Reader<'a, F> {
    pub current: &'a Snapshot,
    pub content: bool,
    pub run: F,
}

pub(super) fn installed<'a>(
    current: &'a Snapshot,
    root: &'a Path,
    managed: &'a Path,
) -> Reader<'a, impl FnMut(&str, &[u8], usize) -> Reply + 'a> {
    let program = managed.with_file_name("trureturing-admission");
    Reader {
        current,
        content: env::var_os("TRURETURING_SCRIBE_CONTENT").is_some_and(|s| !s.is_empty()),
        run: move |command: &str, input: &[u8], limit: usize| {
            process::helper(
                root,
                program
                    .to_str()
                    .ok_or("invalid admission executable path")?,
                &[command],
                input,
                limit,
            )
        },
    }
}

#[derive(Serialize)]
struct SourceRequest<'a> {
    files: IndexMap<&'static str, String>,
    manifest_sha256: Option<String>,
    readable: Vec<&'a str>,
    observed: Vec<&'a str>,
    changed: &'a [&'a str],
}

#[derive(Serialize)]
struct Retained<'a> {
    archive: &'a str,
    registration: IndexMap<&'static str, &'a [u8]>,
    hashes: IndexMap<&'a str, String>,
}

fn encode(request: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(request).map_err(|e| e.to_string())
}

fn registration<'a>(
    s: &'a Snapshot,
    path: &str,
    retirement: bool,
    changed: bool,
) -> Option<&'a [u8]> {
    let entry = s.files.get(path)?;
    if !policy::inspector_registration(
        s.index_mode(path) == Some("100644"),
        entry.mode != "120000",
        entry.body.is_some(),
        retirement,
        entry.mode == "100644",
        changed,
    ) {
        return None;
    }
    entry.body.as_deref()
}

fn supplement(current: &Snapshot, changed: &[&str], data: &[u8]) -> Result<Sources> {
    let json = std::str::from_utf8(data).map_err(|e| e.to_string())?;
    let sources: Option<materials::Members> =
        serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut decoded = IndexMap::new();
    // Strict dictionary decoding finishes before checking path conflicts.
    for (path, raw) in sources
        .ok_or("missing installed report dependency sources")?
        .0
    {
        let invalid = || {
            let key = if path.contains([
                '.', '/', '\\', '[', ']', '(', ')', '"', '\'', ' ', '\t', '\r', '\n',
            ]) {
                format!("$['{path}']")
            } else {
                format!("$.{path}")
            };
            materials::conversion(json, raw, "System.Byte[]", &key)
        };
        let text: Option<String> = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
        let body = text
            .map(|mut value| {
                // System.Text.Json accepts only these four whitespace characters
                // inside an otherwise canonical padded Base64 string.
                value.retain(|ch| !matches!(ch, ' ' | '\r' | '\n' | '\t'));
                STANDARD.decode(value).map_err(|_| invalid())
            })
            .transpose()?;
        if decoded.insert(path, body).is_some() {
            return Err("Duplicate properties not allowed during deserialization.".into());
        }
    }
    let mut extra = Snapshot::default();
    for (path, body) in decoded {
        if !policy::inspector_supplement(
            body.is_some(),
            current.files.contains_key(&path),
            path.ends_with(".lean") && current.index_mode(&path).is_some(),
            changed.contains(&path.as_str()),
        ) {
            return Err(format!("invalid supplement to report snapshot: {path}"));
        }
        extra.files.insert(
            path,
            Entry {
                body: body.map(Arc::from),
                identity: None,
                mode: "100644",
            },
        );
    }
    // Decode only the missing rows. Their Git identity and inventory are empty.
    extra.decode()?;
    Ok(extra
        .files
        .into_iter()
        .filter_map(|(name, file)| file.body.map(|bytes| (name, bytes)))
        .collect())
}

impl<F: FnMut(&str, &[u8], usize) -> Reply> Reader<'_, F> {
    pub(super) fn read(&mut self, changed: &[&str]) -> Result<Sources> {
        let s = self.current;
        let Some(binding) = s.files.get(BINDING) else {
            return Ok(Sources::new());
        };
        if !self.content || s.files.contains_key(PIN) {
            return Ok(Sources::new());
        }

        let mut files = IndexMap::new();
        for path in [REGISTRATIONS[3], BINDING, REGISTRATIONS[0]] {
            let bytes = registration(s, path, false, false)
                .ok_or_else(|| format!("missing tracked report source registration: {path}"))?;
            files.insert(path, STANDARD.encode(bytes));
        }
        let manifest_sha256 = materials::document_string(materials::document_property(
            binding.bytes(),
            "manifest_sha256",
        )?)?;
        let mut readable = Vec::new();
        let mut observed = Vec::new();
        for (name, file) in &s.files {
            if name.ends_with(".lean") {
                observed.push(name.as_str());
                if file.body.is_some() && (s.index_mode(name).is_none() || file.mode != "120000") {
                    readable.push(name.as_str());
                }
            }
        }
        // The managed request includes tracked paths twice when also present.
        observed.extend(
            s.inventory
                .iter()
                .filter(|(p, m)| m.is_some() && p.ends_with(".lean"))
                .map(|(p, _)| p.as_str()),
        );
        let input = encode(&SourceRequest {
            files,
            manifest_sha256,
            readable,
            observed,
            changed,
        })?;
        let output = (self.run)("report-dependency-sources", &input, SOURCE_LIMIT)?;
        if output.code != 0 {
            return Err(format!(
                "report dependency source reader: {}",
                String::from_utf8_lossy(&output.error).trim_end()
            ));
        }
        supplement(s, changed, &output.data)
    }

    pub(super) fn unchanged(
        &mut self,
        enabled: bool,
        prepared: Option<&Prepared>,
        paths: &[String],
    ) -> Result<Sources> {
        let Some(Prepared {
            retired_archive: Some(archive),
            git_changes_before_release_expansion: Some(git),
            ..
        }) = prepared
        else {
            return Ok(Sources::new());
        };
        let s = self.current;
        if !policy::inspector_candidate(
            enabled,
            git.contains_key(PIN),
            git.keys().any(|p| git_release::tool(p)),
            !s.inventory.is_empty(),
            s.inventory
                .keys()
                .any(|p| p == "tools" || p == PIN || git_release::tool(p)),
        ) {
            return Ok(Sources::new());
        }
        let mut registration_bytes = IndexMap::new();
        for path in REGISTRATIONS {
            let Some(bytes) = registration(s, path, true, paths.iter().any(|p| p == path)) else {
                return Ok(Sources::new());
            };
            registration_bytes.insert(path, bytes);
        }
        let sources = self.read(&git.keys().map(String::as_str).collect::<Vec<_>>())?;
        if sources.is_empty() {
            return Ok(Sources::new());
        }
        let mut hashes = IndexMap::new();
        for (path, bytes) in &sources {
            if !paths.contains(path) {
                return Ok(Sources::new());
            }
            hashes.insert(path.as_str(), sha256_hex(bytes));
        }
        let input = encode(&Retained {
            archive,
            registration: registration_bytes,
            hashes,
        })?;
        let output = (self.run)("retired-inspector", &input, 1024)?;
        if output.code != 0 || !output.error.is_empty() {
            return Err(format!(
                "retired Inspector: {}",
                String::from_utf8_lossy(&output.error).trim_end()
            ));
        }
        if serde_json::from_slice::<bool>(&output.data).map_err(|e| e.to_string())? {
            Ok(sources)
        } else {
            Ok(Sources::new())
        }
    }
}

#[cfg(test)]
mod tests;
