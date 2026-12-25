//! The captured body is checked once before visiting any module or opening
//! its statement materials. Keep the raw rows for protected source digests.
mod archive;
pub use archive::AuthenticatedModule;
mod canonical;
pub(in super::super) use canonical::JsonSink;
mod rows;
use super::{
    INVALID, Result,
    capture::{SharedFile, read_error},
    changed, process,
};
use crate::{
    policy::lean_report::{self, Schema},
    source_entry::materials,
};
pub use rows::{Declaration, Module, Refutation};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

const SCOPED: &str = "stratalint-scoped-lean-report-v2";
const FACTS: &str = "stratalint-scoped-lean-report-facts-v1";
const SELECTION: &str = "lean-report-fact-selection-v1";

pub(in crate::source_entry::scoped) fn read(path: &Path) -> Result<Vec<u8>> {
    let path = changed::full_path(path)?;
    SharedFile::read(&path).map_err(|error| read_error(&path, error))
}

#[derive(Debug)]
pub struct ReportBody<'a> {
    pub modules: Vec<&'a [u8]>,
    pub protected: Option<HashMap<String, String>>,
}

impl<'a> ReportBody<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        Self::parse_with(bytes, || {
            std::env::var_os("STRATALINT_REPORT_FACT_SELECTION").map(PathBuf::from)
        })
    }

    fn parse_with(bytes: &'a [u8], selection: impl FnOnce() -> Option<PathBuf>) -> Result<Self> {
        let text = process::strict(bytes)?;
        let root = materials::document(text).map_err(|_| "Raw Lean report is not valid JSON.")?;
        canonical::require(root, bytes)?;
        if !root.get().starts_with('{') {
            return Err("scoped Lean report must be an object.".into());
        }
        let members: materials::Members =
            serde_json::from_str(root.get()).map_err(|e| e.to_string())?;
        let field = |name: &str| {
            members
                .0
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.get().as_bytes())
        };
        let modules = field("modules");
        let schema = field("schema");
        if !lean_report::fields(members.0.len(), modules.is_some(), schema.is_some()) {
            return Err("scoped Lean report has unexpected fields.".into());
        }
        let schema = materials::document_string(schema.ok_or(INVALID)?)
            .ok()
            .flatten()
            .ok_or("Raw Lean report field schema must be a string.")?;
        let invalid = || format!("Lean report schema must be {SCOPED}.");
        let protected = match lean_report::scope_schema(schema == SCOPED, schema == FACTS) {
            Schema::Ordinary => None,
            Schema::Selection => {
                let path = selection()
                    .filter(|p| !p.as_os_str().is_empty())
                    .ok_or_else(invalid)?;
                Some(protected_rows(&read(&path)?)?)
            }
            Schema::Reject => return Err(invalid()),
        };
        // The old reader opens a lazy material handle here. No file is
        // accessed before the modules array and its contents are read.
        let modules = materials::document_array(modules.ok_or(INVALID)?)
            .map_err(|_| "Raw Lean report field modules must be an array.")?;
        Ok(Self { modules, protected })
    }
}

fn protected_rows(bytes: &[u8]) -> Result<HashMap<String, String>> {
    let schema = materials::document_property(bytes, "schema")?;
    if materials::document_string(schema)?.as_deref() != Some(SELECTION) {
        return Err("Invalid protected report selection.".into());
    }
    let rows = materials::document_property(bytes, "rows")?;
    let mut seen = HashMap::new();
    for (name, digest) in materials::document_members(rows)? {
        let key = materials::document_string(name)?.ok_or(INVALID)?;
        let value =
            materials::document_string(digest)?.ok_or("Missing protected report digest.")?;
        if seen.insert(key.clone(), value).is_some() {
            return Err(format!(
                "An item with the same key has already been added. Key: {key}"
            ));
        }
    }
    Ok(seen)
}

#[cfg(test)]
mod tests;
