//! Bind each module to the selected snapshot before decoding its declarations.
//! Material authentication and construction of the final report follow this pass.
use super::super::{ReportScope, scope};
use super::{INVALID, ReportBody, Result, materials};
use crate::source_entry::{reg::imports, scoped::utility};
use crate::{gid, policy, report_sources::sha256_hex};
use indexmap::IndexMap;
use serde_json::value::RawValue;
use std::collections::HashMap;

mod declarations;
pub use declarations::{Declaration, Refutation};

#[derive(Debug)]
pub struct Module {
    pub imports: Vec<String>,
    pub declarations: Vec<Declaration>,
    pub refutation: Option<Refutation>,
    pub information_templates: Option<Vec<u8>>,
    pub information_registration_errors: Option<Vec<String>>,
    /// True only if the protected selection contained a matching singleton digest.
    pub protected: bool,
}

struct Fields<'a>(IndexMap<String, &'a [u8]>);

impl<'a> Fields<'a> {
    fn read(bytes: &'a [u8], context: &str, required: &[&str], optional: &[&str]) -> Result<Self> {
        // The canonical reader has already rejected duplicate keys.
        if !bytes.starts_with(b"{") {
            // Module.TryGetProperty probes optional fields before RequireProperties.
            if context == "raw Lean module" {
                return Err(materials::element_type("Object", bytes));
            }
            return Err(format!("{context} must be an object."));
        }
        let fields: materials::Members =
            serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let map: IndexMap<_, _> = fields
            .0
            .into_iter()
            .map(|(k, v)| (k, v.get().as_bytes()))
            .collect();
        if required.iter().any(|k| !map.contains_key(*k))
            || map
                .keys()
                .any(|k| !required.contains(&k.as_str()) && !optional.contains(&k.as_str()))
        {
            return Err(format!("{context} has unexpected fields."));
        }
        Ok(Self(map))
    }

    fn text(&self, name: &str) -> Result<String> {
        self.0
            .get(name)
            .and_then(|raw| materials::document_string(raw).ok().flatten())
            .ok_or_else(|| format!("Raw Lean report field {name} must be a string."))
    }

    fn boolean(&self, name: &str) -> Result<bool> {
        match self.0.get(name).copied() {
            Some(b"true") => Ok(true),
            Some(b"false") => Ok(false),
            _ => Err(format!("Raw Lean report field {name} must be a boolean.")),
        }
    }

    fn array(&self, name: &str) -> Result<Vec<&'a [u8]>> {
        let rows: Vec<&RawValue> =
            serde_json::from_slice(self.0.get(name).copied().unwrap_or_default())
                .map_err(|_| format!("Raw Lean report field {name} must be an array."))?;
        Ok(rows.into_iter().map(|v| v.get().as_bytes()).collect())
    }

    fn sorted(&self, name: &str) -> Result<Vec<String>> {
        let mut values: Vec<String> = Vec::new();
        for raw in self.array(name)? {
            let value = materials::document_string(raw)
                .ok()
                .flatten()
                .ok_or_else(|| format!("Raw Lean report {name} must contain strings."))?;
            ordered(values.last().map(String::as_str), &value, name)?;
            values.push(value);
        }
        Ok(values)
    }
}

fn ordered(previous: Option<&str>, next: &str, context: &str) -> Result<()> {
    if let Some(prev) = previous
        && policy::finding::ordinal(
            &prev.encode_utf16().collect::<Vec<_>>(),
            &next.encode_utf16().collect::<Vec<_>>(),
        ) >= 0
    {
        return Err(format!(
            "Raw Lean report {context} must be sorted and unique."
        ));
    }
    Ok(())
}

fn singleton(raw: &[u8]) -> String {
    let bytes = [
        b"{\"modules\": [".as_slice(),
        raw,
        b"], \"schema\": \"stratalint-raw-lean-report-v4\"}\n",
    ]
    .concat();
    sha256_hex(&bytes)
}

impl ReportBody<'_> {
    pub fn rows(&self, scope: &ReportScope<'_>) -> Result<IndexMap<String, Module>> {
        let expected: HashMap<_, _> = scope
            .paths
            .iter()
            .map(|path| (scope::module(path), path.as_str()))
            .collect();
        let mut reports = IndexMap::new();
        let mut previous = None;
        for raw in &self.modules {
            let fields = Fields::read(
                raw,
                "raw Lean module",
                &[
                    "declarations",
                    "imports",
                    "module",
                    "source_path",
                    "source_sha256",
                ],
                &[
                    "information_templates",
                    "utility_refutation",
                    "information_registration_errors",
                ],
            )?;
            let module = fields.text("module")?;
            ordered(previous.as_deref(), &module, "modules")?;
            let path = fields.text("source_path")?;
            let expected_path = expected
                .get(&module)
                .ok_or_else(|| format!("Raw Lean report contains unknown module {module}."))?;
            if *expected_path != path {
                return Err(format!(
                    "Raw Lean report maps {module} to unexpected path {path}."
                ));
            }
            let body = scope.source(&path).ok_or(INVALID)?;
            let source_hash = fields.text("source_sha256")?;
            let expected_hash = format!("sha256:{}", sha256_hex(body));
            if !policy::report_bytes_equal(source_hash.as_bytes(), expected_hash.as_bytes()) {
                return Err(format!(
                    "Raw Lean report source hash does not match {path}."
                ));
            }
            let digest = self.protected.as_ref().and_then(|p| p.get(&module));
            let protected = match digest {
                Some(expected) => {
                    policy::report_bytes_equal(expected.as_bytes(), singleton(raw).as_bytes())
                }
                None => false,
            };
            if digest.is_some() && !protected {
                return Err(format!(
                    "Scoped report differs from protected module: {module}"
                ));
            }
            let imports = fields.sorted("imports")?;
            let source = std::str::from_utf8(body).map_err(|_| INVALID)?;
            if imports != imports::reported(source)? {
                return Err(format!(
                    "Scoped Lean report imports do not match source for {path}."
                ));
            }
            let row = Module {
                imports,
                declarations: declarations::read(&fields)?,
                refutation: declarations::refutation(&fields, source, &path, scope)?,
                information_templates: fields.0.get("information_templates").map(|s| s.to_vec()),
                information_registration_errors: fields
                    .0
                    .contains_key("information_registration_errors")
                    .then(|| fields.sorted("information_registration_errors"))
                    .transpose()?,
                protected,
            };
            if reports.insert(path.clone(), row).is_some() {
                return Err(format!("Raw Lean report contains duplicate path {path}."));
            }
            previous = Some(module);
        }
        let mut missing: Vec<_> = expected
            .values()
            .copied()
            .filter(|p| !reports.contains_key(*p))
            .collect();
        if !missing.is_empty() {
            missing.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            return Err(format!(
                "Raw Lean report is missing modules: {}",
                missing.join(", ")
            ));
        }
        Ok(reports)
    }
}

#[cfg(test)]
mod tests;
