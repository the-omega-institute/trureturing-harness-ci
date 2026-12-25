//! SL-017 resolves only the formal sources of the scoped report. The
//! dependency graph includes every report row, including non-formal members.
use super::{DeltaRuleContext, Result, reports};
use crate::{
    finding_order::anchor_references::{AnchorReader, Field},
    policy::generality,
    source_entry::{
        process,
        scoped::{AuthenticatedModule, Finding, utility},
    },
};
use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

type Graph<'a> = HashMap<String, (&'a str, &'a [String])>;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

impl DeltaRuleContext<'_> {
    pub fn resolvable_anchors(
        &self,
        files: &IndexMap<String, AuthenticatedModule>,
    ) -> Result<Vec<Finding>> {
        let mut rows = self.literature_findings()?;
        rows.extend(self.anchor_references(files)?);
        Ok(rows)
    }

    pub(super) fn anchor_references(
        &self,
        files: &IndexMap<String, AuthenticatedModule>,
    ) -> Result<Vec<Finding>> {
        let all = self.implementation_changed || self.lean_producer_affected();
        let mut graph = Graph::new();
        for (path, file) in files {
            let name = reports::module(path);
            if graph
                .insert(name.clone(), (path, &file.row().imports))
                .is_some()
            {
                return Err(format!(
                    "An item with the same key has already been added. Key: {name}"
                ));
            }
        }

        // Materialize before ordering or reading any header.
        let mut sources = Vec::new();
        let mut paths = Vec::new();
        for path in files.keys() {
            let units = wide(path);
            if !generality::formal(&units, &b"D5/".map(u16::from), &b".lean".map(u16::from)) {
                continue;
            }
            let file = self.current.files.get(path).ok_or_else(|| {
                format!("The given key '{path}' was not present in the dictionary.")
            })?;
            paths.push(units);
            sources.push((path.as_str(), file.bytes()));
        }
        let mut reader = References {
            context: self,
            sources,
            graph,
            dependencies: &[],
            anchors: Vec::new(),
            findings: Vec::new(),
        };
        reader.evaluate(&paths.iter().map(Vec::as_slice).collect::<Vec<_>>(), all)?;
        Ok(reader.findings)
    }
}

struct References<'a> {
    context: &'a DeltaRuleContext<'a>,
    sources: Vec<(&'a str, &'a [u8])>,
    graph: Graph<'a>,
    dependencies: &'a [String],
    anchors: Vec<&'a str>,
    findings: Vec<Finding>,
}

impl References<'_> {
    // RepositoryPaths includes the start path. Only imports mapped to a
    // report path participate in the impact check.
    fn affected(&self, start: &str) -> bool {
        let mut paths = HashSet::new();
        let mut pending = vec![start];
        while let Some(path) = pending.pop() {
            if !paths.insert(path) {
                continue;
            }
            let (_, imports) = self.graph[&reports::module(path)];
            for import in imports {
                if let Some(&(child, _)) = self.graph.get(import) {
                    pending.push(child);
                }
            }
        }
        paths
            .into_iter()
            .any(|p| self.context.base_fact_affected(p))
            || self.context.lean_producer_affected()
    }
}

impl AnchorReader<String> for References<'_> {
    fn invalid() -> String {
        "invalid native anchor evaluation".into()
    }

    fn number(&mut self, field: Field, file: i32, index: i32) -> Result<i32> {
        let (path, bytes) = self.sources[file as usize];
        let i = index as usize;
        Ok(match field {
            Field::Header => {
                let text = process::strict(utility::ordinary_prefix(bytes))?;
                self.anchors = utility::content_fields(text)
                    .map(|(_, a)| {
                        a.split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                self.anchors.len() as i32
            }
            Field::Affected => i32::from(self.affected(path)),
            Field::Parse => {
                let value = self.anchors[i];
                if !utility::canonical_anchor(value) {
                    0
                } else if value.starts_with("lake/module/") {
                    1
                } else if value.starts_with("mathlib/module/") {
                    2
                } else if value.starts_with("mathlib/decl/") {
                    3
                } else {
                    4
                }
            }
            Field::Contains => i32::from(self.graph.contains_key(&self.dependencies[i])),
            Field::Undecidable | Field::Unreachable => {
                let anchor = self.anchors[i];
                let message = if field == Field::Undecidable {
                    format!(
                        "anchor '{anchor}' cannot be decided against the Lean import graph; only lake/module and mathlib/module anchors are verifiable there"
                    )
                } else {
                    format!(
                        "anchor '{anchor}' is not reachable through this file's repository import closure"
                    )
                };
                self.findings.push(Finding::new(path, &message, None));
                0
            }
            _ => return Err(Self::invalid()),
        })
    }

    fn text(&mut self, field: Field, file: i32, index: i32) -> Result<Option<Vec<u16>>> {
        let i = index as usize;
        Ok(Some(match field {
            Field::Start => wide(&reports::module(self.sources[file as usize].0)),
            Field::Target => wide(
                self.anchors[i]
                    .rsplit_once('/')
                    .ok_or_else(Self::invalid)?
                    .1,
            ),
            Field::Import => wide(&self.dependencies[i]),
            _ => return Err(Self::invalid()),
        }))
    }

    fn lookup(&mut self, module: &[u16]) -> Result<i32> {
        let key = String::from_utf16(module).map_err(|_| Self::invalid())?;
        let Some(&(_, imports)) = self.graph.get(&key) else {
            return Ok(-1);
        };
        self.dependencies = imports;
        Ok(imports.len() as i32)
    }
}
