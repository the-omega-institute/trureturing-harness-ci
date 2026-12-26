//! Lookup identity is independent of the display string. File-local types
//! have a per-source namespace index. Nested types use the actual parent ID.
use super::*;

impl<'a> Declarations<'a> {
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
            Target::Source(i) => self.types[*i as usize].file_scope.is_some(),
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
        let types = &mut self.types;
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
                    if self.types[id as usize].parts[0].path == def.parts[0].path)
            });
            policy::declaration_group(local, ordinary, def.file_scope.is_some(), same_source)
        };
        if let Some(i) = prior {
            match self.symbols[i].target {
                Target::Source(id) => {
                    let other = &mut self.types[id as usize];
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
        let id = self.types.len();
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
            via_alias: false,
            key: path.clone(),
            display: def.qualified_name.clone(),
            target: Target::Source(def.id),
        });
        self.keys.push(path);
        self.types.push(def);
        Ok(id)
    }
}

impl<'a> Declarations<'a> {
    /// Run after indexing all parts, before any import can affect lookup.
    /// Revisit only files with an absent root, keeping at most one tree.
    pub(super) fn classify_imports(
        &mut self,
        parser: &mut tree_sitter::Parser,
        metadata: &std::collections::BTreeSet<String>,
        missing: &mut Vec<NoSymbol<'a>>,
    ) {
        if let Some(site) = self.misplaced {
            self.error(site, "misplaced using directive");
        }
        if !self.errors.0.is_empty() {
            return;
        }

        // Include file-local groups and different arities even if the ordinary
        // visible index has hidden a candidate. All aliases block a negative.
        let mut occupied: HashSet<_> = self
            .symbols
            .iter()
            .filter(|s| !s.key.contains('.'))
            .map(|s| {
                s.key
                    .split_once('`')
                    .map_or(s.key.as_str(), |(name, _)| name)
            })
            .collect();
        if !self.globals.is_empty() {
            occupied.insert("Program");
        }
        let directives = std::mem::take(&mut self.directives);
        let aliases: HashSet<_> = directives.iter().filter_map(|d| d.alias.clone()).collect();
        let mut last = None;
        let mut tree = None;
        for d in directives {
            let name = &d.name;
            let Some(first) = name.parts.first() else {
                self.errors.0.push(Diagnostic {
                    site: d.site,
                    detail: "empty import".into(),
                });
                continue;
            };
            let root = &first.ident;
            let plain = name.root.is_none()
                && !name.predefined
                && name.parts.iter().all(|p| p.arguments.is_empty());
            if !policy::missing_import(
                self.scopes[d.scope].parent == Some(0),
                d.global,
                d.is_static,
                d.alias.is_some(),
                plain,
                occupied.contains(root.as_str()) || aliases.contains(root),
                metadata.contains(root),
            ) {
                self.directives.push(d);
                continue;
            }
            let path = d.site.path;
            let text = self.files[path].text;
            if last != Some(path) {
                tree = parser.parse(text, None);
                last = Some(path);
            }
            let Some(tree) = tree.as_ref() else {
                self.errors.0.push(Diagnostic {
                    site: d.site,
                    detail: "C# parser stopped".into(),
                });
                continue;
            };
            if let Err(detail) = segments(
                tree,
                Source {
                    relative_path: path,
                    text,
                },
                &d,
                missing,
            ) {
                self.errors.0.push(Diagnostic {
                    site: d.site,
                    detail,
                });
            }
        }
    }
}

/// Roslyn scans UTF-16 code units. Check escapes before format characters
/// are removed, and test keywords on the raw spelling so @ and escapes work.
pub(super) fn check_identifier(
    source: Source<'_>,
    node: tree_sitter::Node<'_>,
) -> Result<(), String> {
    let raw = source.text(node);
    let keyword =
        reserved(raw) || matches!(raw, "__arglist" | "__makeref" | "__reftype" | "__refvalue");
    let decoded = source
        .decoded_identifier(node)
        .map_err(|_| "unsupported census identifier")?;
    if !policy::census_identifier(decoded.as_bytes(), keyword) {
        return Err(format!("unsupported census identifier {raw}"));
    }
    Ok(())
}

fn segments<'a>(
    tree: &tree_sitter::Tree,
    source: Source<'a>,
    directive: &Directive<'a>,
    out: &mut Vec<NoSymbol<'a>>,
) -> Result<(), String> {
    let site = directive.site;
    let node = tree
        .root_node()
        .named_descendant_for_byte_range(site.byte, site.byte + 1)
        .filter(|n| n.kind() == "using_directive" && n.start_byte() == site.byte)
        .filter(|n| n.parent().is_some_and(|p| p.kind() == "compilation_unit"))
        .ok_or("expected a top-level namespace import")?;
    if !node.children(&mut node.walk()).all(|n| {
        matches!(
            n.kind(),
            "using" | "identifier" | "qualified_name" | ";" | "comment" | "documentation_comment"
        )
    }) {
        return Err("unsupported namespace import".into());
    }
    let mut name = parse::children(node).next().ok_or("missing import name")?;
    let start = out.len();
    for part in directive.name.parts.iter().rev() {
        let leaf = if name.kind() == "qualified_name" {
            let right = parse::field(name, "name")?;
            name = parse::field(name, "qualifier")?;
            right
        } else {
            name
        };
        check_identifier(source, leaf)?;
        if parse::id(source, leaf)? != part.ident {
            return Err("mismatched namespace import".into());
        }
        out.push(NoSymbol {
            site: Site {
                path: site.path,
                byte: leaf.start_byte(),
            },
            end_byte: leaf.end_byte(),
            directive: site,
            reason: NoSymbolReason::MissingRoot,
        });
    }
    out[start..].reverse();
    Ok(())
}
