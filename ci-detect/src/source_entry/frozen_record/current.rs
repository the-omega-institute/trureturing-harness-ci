//! The scoped report has already authenticated both addresses. SL-008 never
//! loads statement material or includes measurements in the inventory.
use super::{Record, Result, ordinal, policy, read};
use crate::{gate_authority::Canonical, report_sources::sha256_hex, source_entry::scoped::Module};
use serde::Serialize;
use std::collections::HashMap;

impl Record {
    // Only wrapped format errors are findings. Invalid UTF-16 from GetString
    // propagates to the catalog without the loader's path prefix.
    pub(in crate::source_entry) fn current(
        path: &str,
        bytes: &[u8],
    ) -> Result<std::result::Result<Self, String>> {
        match read::parse(path, bytes) {
            Ok(record) => Ok(Ok(record)),
            Err(read::Failure::Format(e)) => Ok(Err(e)),
            Err(read::Failure::Decode(e)) => Err(e),
        }
    }

    pub(in crate::source_entry) fn has_inventory(&self, report: &Module) -> bool {
        let mut actual: Vec<_> = report
            .declarations
            .iter()
            .filter(|d| d.include_in_statement)
            .collect();
        actual.sort_by(|a, b| {
            ordinal(&a.name_key, &b.name_key)
                .cmp(&0)
                .then_with(|| ordinal(&a.kind, &b.kind).cmp(&0))
        });
        let rows: Vec<_> = actual
            .iter()
            .map(|d| (d.name_key.as_bytes(), d.kind.as_bytes()))
            .collect();
        policy::frozen::inventory_matches(&self.rows(), &rows)
    }

    pub(in crate::source_entry) fn paired_error(&self, report: &Module) -> Result<Option<String>> {
        if !self.declarations.iter().any(|d| d.strict_omega.is_some()) {
            return Ok(None);
        }
        let mut current = HashMap::new();
        for d in report
            .declarations
            .iter()
            .filter(|d| d.include_in_statement)
        {
            let identity = (d.name_key.as_str(), d.kind.as_str());
            if current.insert(identity, d.type_sha256.as_str()).is_some() {
                return Err(format!(
                    "An item with the same key has already been added. Key: ({}, {})",
                    d.name_key, d.kind
                ));
            }
        }
        for d in &self.declarations {
            if let Some(strict) = &d.strict_omega
                && current.get(&d.identity()).copied()
                    != Some(strict.official_statement_type_address.as_str())
            {
                return Ok(Some(format!(
                    "strict_omega official statement address does not match current report: {}",
                    d.declaration_name_key
                )));
            }
        }
        Ok(None)
    }

    pub(in crate::source_entry) fn pin(&self) -> &str {
        &self.statement_id
    }
}

// StructuredCanonicalWriter orders fields by ordinal name. The module pin
// hashes the complete canonical line including LF, with the statement domain.
#[derive(Serialize)]
struct Item<'a> {
    kind: &'a str,
    name_key: &'a str,
    statement_id: &'a str,
}

#[derive(Serialize)]
struct Statement<'a> {
    declarations: Vec<Item<'a>>,
    module_path: &'a str,
    schema: &'static str,
}

pub(in crate::source_entry) fn module_pin(path: &str, report: &Module) -> Result<String> {
    let mut declarations: Vec<_> = report
        .declarations
        .iter()
        .filter(|d| d.include_in_statement)
        .map(|d| Item {
            kind: &d.kind,
            name_key: &d.name_key,
            statement_id: &d.statement_id,
        })
        .collect();
    declarations.sort_by(|a, b| {
        ordinal(a.name_key, b.name_key)
            .cmp(&0)
            .then_with(|| ordinal(a.kind, b.kind).cmp(&0))
            .then_with(|| ordinal(a.statement_id, b.statement_id).cmp(&0))
    });
    let value = Statement {
        declarations,
        module_path: path,
        schema: "module-statement-v1",
    };
    let mut bytes = b"trureturing:statement:v1\0".to_vec();
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes, Canonical,
        ))
        .map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(format!("sha256:{}", sha256_hex(&bytes)))
}
