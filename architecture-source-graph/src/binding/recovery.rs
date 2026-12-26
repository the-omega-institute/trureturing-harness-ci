//! Lookup identity is independent of the display string. File-local types
//! have a per-source namespace index. Nested types use the actual parent ID.
use super::*;

impl<'a> Compilation<'a> {
    pub(super) fn get(&self, scope: usize, path: &str) -> Option<&Symbol> {
        let local = self
            .local
            .get(&self.scopes[scope].source)
            .and_then(|m| m.get(path))
            .copied();
        policy::visible(local, self.index.get(path).copied()).map(|i| &self.symbols[i])
    }

    pub(super) fn nested_type(&self, owner: u64, key: &str) -> Option<&Symbol> {
        self.nested.get(&owner)?.get(key).map(|&i| &self.symbols[i])
    }

    pub(super) fn child(&self, scope: usize, parent: &Symbol, key: &str) -> Option<&Symbol> {
        match parent.target.original_definition() {
            Target::Source(id) => self.nested_type(*id, key),
            Target::Namespace(_) => self.get(scope, &qualify(&parent.key, key)),
            _ => None,
        }
    }

    pub(super) fn contains_local(&self, t: &Target) -> bool {
        match t {
            Target::Source(i) => self.output.types[*i as usize].file_scope.is_some(),
            Target::Constructed {
                definition,
                containing,
                arguments,
            } => {
                self.contains_local(definition)
                    || containing.as_ref().is_some_and(|s| self.contains_local(s))
                    || arguments.iter().any(|a| self.contains_local(a))
            }
            Target::Array { element, .. } => self.contains_local(element),
            _ => false,
        }
    }

    // Keep the first declaration's grouping key until the last input.
    // When an ordinary group acquires file scope, later ordinary parts
    // can still join it, but lookup outside that file must not see it.
    pub(super) fn finish_visibility(&mut self) {
        // A child can precede the part that gives its owner file scope.
        // IDs are allocated parent first, including for merged types.
        let types = &mut self.output.types;
        for i in 0..types.len() {
            if let Some(parent) = types[i].enclosing {
                types[i].file_scope = types[parent as usize].file_scope;
            }
        }
        self.index.retain(|path, slot| {
            let Target::Source(id) = self.symbols[*slot].target else {
                return true;
            };
            let local = types[id as usize].file_scope.is_some();
            if let Some(visible) =
                policy::ordinary_slot(*slot, local, self.references.get(path).copied())
            {
                *slot = visible;
                true
            } else {
                false
            }
        });
    }

    pub(super) fn declare(
        &mut self,
        scope: usize,
        mut def: Definition<'a>,
    ) -> Result<usize, String> {
        let prefix = def
            .enclosing
            .map_or(self.scopes[scope].prefix.as_str(), |id| {
                self.keys[id as usize].as_str()
            });
        let simple = key(&def.name, def.parameters.len());
        let path = qualify(prefix, &simple);
        let source = self.scopes[scope].source;
        let prior = if let Some(parent) = def.enclosing {
            self.nested
                .get(&parent)
                .and_then(|m| m.get(&simple))
                .copied()
        } else {
            let local = self.local.get(&source).and_then(|m| m.get(&path)).copied();
            let ordinary = self.index.get(&path).copied();
            let same_source = ordinary.is_some_and(|i| {
                matches!(self.symbols[i].target, Target::Source(id)
                    if self.output.types[id as usize].parts[0].path == def.parts[0].path)
            });
            policy::declaration_group(local, ordinary, def.file_scope.is_some(), same_source)
        };
        if let Some(i) = prior {
            match self.symbols[i].target {
                Target::Source(id) => {
                    let other = &mut self.output.types[id as usize];
                    if !policy::merge_parts(
                        other.partial,
                        def.partial,
                        other.kind.as_bytes(),
                        def.kind.as_bytes(),
                        other.parameters == def.parameters,
                    ) {
                        let first = other.parts[0];
                        return Err(format!(
                            "conflicting declarations of {path} (first at {}: byte {})",
                            first.path, first.byte
                        ));
                    }
                    if def.enclosing.is_none()
                        && def.file_scope.is_some()
                        && other.file_scope.is_none()
                    {
                        other.file_scope = def.file_scope;
                        self.local.entry(source).or_default().insert(path, i);
                    }
                    other.ref_like |= def.ref_like;
                    other.partial &= def.partial;
                    other.parts.append(&mut def.parts);
                    return Ok(id as usize);
                }
                Target::Namespace(_) => {
                    return Err(format!("type conflicts with namespace {path}"));
                }
                Target::Metadata(_) => {} // A source type hides an imported type.
                _ => return Err(format!("invalid definition for {path}")),
            }
        }
        let id = self.output.types.len();
        def.id = id as u64;
        let symbol = self.symbols.len();
        if let Some(parent) = def.enclosing {
            self.nested
                .entry(parent)
                .or_default()
                .insert(simple, symbol);
        } else if def.file_scope.is_some() {
            self.local
                .entry(source)
                .or_default()
                .insert(path.clone(), symbol);
        } else {
            self.index.insert(path.clone(), symbol);
        }
        self.symbols.push(Symbol {
            key: path.clone(),
            display: def.qualified_name.clone(),
            target: Target::Source(def.id),
        });
        self.keys.push(path);
        self.output.types.push(def);
        Ok(id)
    }
}
