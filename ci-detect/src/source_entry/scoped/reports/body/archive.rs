//! Material ownership is per report. Removing the capture directory must not
//! change which bytes are seen by a declaration loaded later.
mod identity;
mod zip;

use super::super::{ReportScope, capture};
use super::{INVALID, Module, Result, changed, lean_report};
use indexmap::IndexMap;
use lean_report::{AddressSet, Material};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex},
};
use zip::Archive;

struct Materials {
    archive: Archive,
    cache: HashMap<String, Result<Arc<str>>>,
}

pub struct AuthenticatedModule {
    row: Module,
    materials: Arc<Mutex<Materials>>,
}

fn entry_name(address: &str) -> String {
    // Declaration addresses have already passed the frozen syntax check.
    format!("sha256/{}", &address[7..])
}

impl AuthenticatedModule {
    pub fn row(&self) -> &Module {
        &self.row
    }

    /// A late read checks the material address, not the precomputed statement
    /// identity. Keep failures as well as successes for the life of the report.
    pub fn material(&self, declaration: usize) -> Result<Arc<str>> {
        let address = &self
            .row
            .declarations
            .get(declaration)
            .ok_or(INVALID)?
            .type_sha256;
        let mut guard = self.materials.lock().map_err(|_| INVALID)?;
        let Materials { archive, cache } = &mut *guard;
        cache
            .entry(address.clone())
            .or_insert_with(|| identity::read(archive, address))
            .clone()
    }

    pub(in super::super) fn authenticate(
        path: &Path,
        scope: &ReportScope<'_>,
        rows: IndexMap<String, Module>,
    ) -> Result<IndexMap<String, Self>> {
        let path = capture::append_suffix(&changed::full_path(path)?, capture::MATERIALS);
        let mut archive = Archive::open(&path)?;
        let targets: HashSet<_> = scope.targets.iter().collect();
        let action = |path: &String, row: &Module| {
            lean_report::material(row.protected, targets.contains(path))
        };
        let mut allowed = HashSet::new();
        let mut required = HashSet::new();
        for (path, row) in &rows {
            let optional = action(path, row) == Material::Optional;
            for declaration in &row.declarations {
                let name = entry_name(&declaration.type_sha256);
                if !optional {
                    required.insert(name.clone());
                }
                allowed.insert(name);
            }
        }
        // Valid names are ASCII. The first absent required entry takes priority
        // over any entry outside the complete set of referenced addresses.
        let missing = required
            .iter()
            .filter(|name| archive.length(name).is_none())
            .min();
        let extra = archive
            .names()
            .filter(|name| !allowed.contains(*name))
            .min();
        match lean_report::coverage(missing.is_some(), extra.is_some()) {
            AddressSet::Missing => {
                return Err(format!(
                    "Lean statement material archive is missing {}.",
                    missing.ok_or(INVALID)?
                ));
            }
            AddressSet::Extra => {
                return Err(format!(
                    "Lean statement material archive has unreferenced entry {}.",
                    extra.ok_or(INVALID)?
                ));
            }
            AddressSet::Complete => (),
        }
        let mut buffer = identity::Buffer::new();
        for (path, row) in &rows {
            if action(path, row) == Material::Verify {
                for declaration in &row.declarations {
                    buffer.verify(&mut archive, path, declaration)?;
                }
            }
        }
        let materials = Arc::new(Mutex::new(Materials {
            archive,
            cache: HashMap::new(),
        }));
        Ok(rows
            .into_iter()
            .map(|(path, row)| {
                (
                    path,
                    Self {
                        row,
                        materials: Arc::clone(&materials),
                    },
                )
            })
            .collect())
    }
}

#[cfg(test)]
mod tests;
