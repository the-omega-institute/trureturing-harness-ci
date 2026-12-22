//! Resolve the changed modules before Scribe and statement projection.
//! The index is append-only. Seed IDs occupy the first contiguous range.
use super::{Inputs, Output, Result, Seeds, seeds, utility};
use crate::{
    policy::{
        lean_consumers,
        lean_plan::{self, Affected, Source},
    },
    source_entry::reg::imports,
};
use indexmap::{IndexMap, IndexSet, map::Entry};

#[derive(Debug)]
pub struct LeanPlan {
    pub targets: Vec<String>,
    pub programs: Vec<String>,
    pub definitions: IndexMap<String, Vec<String>>,
    pub projection_affected: bool,
}

impl LeanPlan {
    /// ByDefinition emits one row for each selected definition, including
    /// definitions that contributed no additional roots.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.definitions.keys().map(String::as_str)
    }
}

#[derive(Debug)]
struct Modules {
    pub targets: IndexSet<String>,
    pub programs: IndexSet<String>,
    pub scribe_paths: IndexSet<String>,
}

#[derive(Default)]
struct Graph {
    nodes: IndexMap<String, Source>,
    consumers: Vec<Vec<usize>>,
}

impl Graph {
    fn index(&mut self, name: String) -> usize {
        let entry = self.nodes.entry(name);
        let id = entry.index();
        if let Entry::Vacant(slot) = entry {
            slot.insert(Source::Other);
            self.consumers.push(Vec::new());
        }
        id
    }

    fn register(&mut self, kind: Source, name: String, path: &str, body: &[u8]) -> Result<()> {
        let id = self.index(name);
        // A dependency can precede its source. Register each source once,
        // before reading its header, even for an unreachable module.
        let (name, slot) = self.nodes.get_index_mut(id).unwrap();
        if *slot != Source::Other {
            return Err(format!(
                "An item with the same key has already been added. Key: {name}"
            ));
        }
        *slot = kind;
        let text = std::str::from_utf8(body)
            .map_err(|_| format!("Repository file must be strict UTF-8: {path}."))?;
        let mut dependencies = imports::strict(text)?;
        dependencies.extend(utility::references(text));
        for dependency in dependencies {
            let producer = self.index(dependency);
            self.consumers[producer].push(id);
        }
        Ok(())
    }
}

impl Inputs {
    /// Both readers operate on the original inputs. A successful projection
    /// distinguishes an unaffected snapshot (None) from no fixture roots.
    pub(super) fn plan_with(
        &self,
        scribe: impl FnOnce(&IndexSet<String>) -> Result<IndexMap<String, Vec<String>>>,
        projection: impl FnOnce() -> Result<Option<Vec<String>>>,
    ) -> std::result::Result<LeanPlan, Output> {
        super::timed(
            "lean-scope",
            || {
                let Modules {
                    mut targets,
                    mut programs,
                    scribe_paths,
                } = self.affected_modules()?;
                let mut definitions = scribe(&scribe_paths).map_err(|e| self.failure(e))?;
                targets.extend(definitions.values().flatten().cloned());
                let projected = projection().map_err(|e| self.failure(e))?;
                let projection_affected = projected.is_some();
                if let Some(roots) = projected {
                    targets.extend(roots);
                }

                // Add this file only after all roots are known. It is not a seed.
                const DEBT: &str = "D5/X_Assumptions/AxiomDebt.lean";
                if lean_plan::include_debt(targets.len(), self.current.files.contains_key(DEBT)) {
                    targets.insert(seeds::module(DEBT).unwrap().1);
                }
                let ordinal = |a: &String, b: &String| a.encode_utf16().cmp(b.encode_utf16());
                targets.sort_by(ordinal);
                programs.sort_by(ordinal);
                definitions.sort_by(|a, _, b, _| ordinal(a, b));
                Ok(LeanPlan {
                    targets: targets.into_iter().collect(),
                    programs: programs.into_iter().collect(),
                    definitions,
                    projection_affected,
                })
            },
            |_| false,
        )
    }

    fn affected_modules(&self) -> std::result::Result<Modules, Output> {
        let seeds = self.plan_seeds()?;
        self.propagate(seeds)
            .map_err(|message| self.failure(message))
    }

    fn propagate(&self, seeds: Seeds) -> Result<Modules> {
        let Seeds {
            changed,
            targets,
            scribe_paths,
            include_internal,
        } = seeds;
        let mut result = Modules {
            targets,
            programs: IndexSet::new(),
            scribe_paths,
        };
        if changed.is_empty() {
            return Ok(result);
        }
        let mut graph = Graph::default();
        let count = changed.len();
        for name in changed {
            graph.index(name);
        }
        // Installed Inspector rows have already been checked for collisions.
        // They participate only in the graph, never in the Scribe snapshot.
        let current = self
            .current
            .files
            .iter()
            .map(|(path, file)| (path, file.bytes()));
        let extra = self
            .unchanged_inspector
            .iter()
            .map(|(path, bytes)| (path, bytes.as_ref()));
        for (path, bytes) in current.chain(extra) {
            let Some((kind, name)) = seeds::module(path) else {
                continue;
            };
            if kind != Source::Internal || include_internal {
                graph.register(kind, name, path, bytes)?;
            }
        }
        // Every node gets one row and every edge uses a registered index.
        // Classify in queue order so competing missing roots retain seed order.
        for id in lean_consumers::propagate(&graph.consumers, count) {
            let (name, &kind) = graph.nodes.get_index(id).unwrap();
            let frozen = kind == Source::Other
                && self.current.files.contains_key(&format!(
                    "Golden/Frozen/state/{}.lean.json",
                    name.replace('.', "/")
                ));
            match lean_plan::affected(kind, frozen) {
                Affected::Target => {
                    result.targets.insert(name.clone());
                }
                Affected::Program => {
                    result.programs.insert(name.clone());
                }
                Affected::Missing => return Err(format!("frozen module is missing: {name}")),
                Affected::Removed => (),
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
