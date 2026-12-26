//! A projection of the shared declaration index. Local imports belong to
//! lexical scopes, not to a file name or a merged namespace symbol.
use super::*;

#[derive(Debug, PartialEq, Eq)]
pub struct EntryMethod<'a> {
    pub site: Site<'a>,
    pub name: String,
    pub is_static: bool,
    pub display: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct EntrySites<'a> {
    pub mains: Vec<EntryMethod<'a>>,
    pub globals: Vec<Site<'a>>,
}

/// Return all ordinary static Main overloads and individual global statements.
/// The caller retains project ownership, sorting and first-missing checks.
/// Supply the entire ordered selection, including library sources.
///
/// ```
/// use architecture_source_graph::{Source, binding::entry_sites};
/// let files = [Source { relative_path: "p.cs", text: "class P { static void Main() {} }" }];
/// let sites = entry_sites(&files, "", &["System.Void"])?;
/// assert_eq!(sites.mains[0].display, "P.Main()");
/// # Ok::<(), architecture_source_graph::binding::Diagnostics<'static>>(())
/// ```
pub fn entry_sites<'a>(
    sources: &[Source<'a>],
    implicit_usings: &str,
    references: &[&str],
) -> Result<EntrySites<'a>, Diagnostics<'a>> {
    let index = query(sources, implicit_usings, references, Some(Plan::default()))?;
    Ok(EntrySites {
        globals: index.globals,
        mains: index
            .mains
            .into_iter()
            .map(|m| EntryMethod {
                site: m.site,
                name: m.name,
                is_static: m.is_static,
                display: m.display,
            })
            .collect(),
    })
}

pub(super) struct Parent<'a> {
    pub scope: usize,
    pub site: Site<'a>,
    pub name: Result<Name, String>,
}

// An omitted modifier contributes no explicit accessibility. Resolve the
// default only after all parts of the same definition have been indexed.
#[derive(Default)]
pub(super) struct Access {
    pub interface_owner: bool,
    pub parts: policy::NestedAccess,
}

#[derive(Default)]
pub(super) struct Plan<'a> {
    pub access: HashMap<usize, Access>,
    pub parts: HashMap<usize, Vec<usize>>,
    pub bases: HashMap<usize, Vec<Parent<'a>>>,
    pub locals: HashMap<usize, Vec<Result<Directive<'a>, Diagnostic<'a>>>>,
    pub statements: Vec<usize>,
    parents: Vec<usize>,
}

// Follow symbol identities, including every component of an applied type.
pub(super) fn dependencies(target: &Target, pending: &mut Vec<usize>) {
    match target {
        Target::Source(id) | Target::Parameter { owner: id, .. } => pending.push(*id as usize),
        Target::Array { element, .. } => dependencies(element, pending),
        Target::Constructed {
            definition,
            containing,
            arguments,
        } => {
            dependencies(definition, pending);
            if let Some(owner) = containing {
                dependencies(owner, pending);
            }
            for argument in arguments {
                dependencies(argument, pending);
            }
        }
        Target::Metadata(_) | Target::Namespace(_) => {}
    }
}

impl<'a> Plan<'a> {
    pub(super) fn finish_access(&self, restricted: &mut HashSet<usize>) {
        for (&id, a) in &self.access {
            if !policy::nested_visible(a.parts, a.interface_owner) {
                restricted.insert(id);
            }
        }
    }

    pub(super) fn bind(mut self, c: &mut Compilation<'a>, mut pending: Vec<usize>) {
        self.parents = c.scopes.iter().map(|s| s.parent.unwrap_or(0)).collect();
        for scope in std::mem::take(&mut self.statements) {
            self.activate(c, scope, &mut pending);
        }
        // Base types in any declaring part may change lookup in a signature.
        pending.extend(c.methods.iter().map(|m| m.owner));
        self.expand(c, &mut pending);
        // A failed parameter must not hide dependencies of a valid sibling.
        c.bind_members(|target| dependencies(target, &mut pending));
        self.expand(c, &mut pending);
    }

    fn activate(&mut self, c: &mut Compilation<'a>, scope: usize, pending: &mut Vec<usize>) {
        let Some(route) = policy::local_route(&self.parents, scope) else {
            c.error(
                Site {
                    path: "<scopes>",
                    byte: 0,
                },
                "invalid lexical parent chain",
            );
            return;
        };
        for id in route.into_iter().rev() {
            for directive in self.locals.remove(&id).unwrap_or_default() {
                match directive {
                    Ok(d) => {
                        let site = d.site;
                        if let Err(detail) = c.import(d, Some(pending)) {
                            c.error(site, detail);
                        }
                    }
                    Err(error) => c.errors.0.push(error),
                }
            }
        }
    }

    fn expand(&mut self, c: &mut Compilation<'a>, pending: &mut Vec<usize>) {
        while let Some(id) = pending.pop() {
            // Removing the declaration's scopes visits every part exactly once.
            let Some(scopes) = self.parts.remove(&id) else {
                continue;
            };
            if let Some(outer) = c.output.types[id].enclosing {
                pending.push(outer as usize);
            }
            for scope in scopes {
                self.activate(c, scope, pending);
            }
            for parent in self.bases.remove(&id).unwrap_or_default() {
                if let Err(detail) = c.entry_base(id, &parent, pending) {
                    // Preserve the strict query's Main site and combined
                    // signature message for a failure on its own base list.
                    if c.methods.iter().any(|m| m.owner == id) {
                        c.entry_base_errors.entry(id).or_default().push(detail);
                    } else {
                        c.error(parent.site, detail);
                    }
                }
            }
        }
    }
}

impl Compilation<'_> {
    fn entry_base(
        &mut self,
        id: usize,
        parent: &Parent<'_>,
        pending: &mut Vec<usize>,
    ) -> Result<(), String> {
        let owner = &self.output.types[id];
        if owner.enclosing.is_some() || !owner.parameters.is_empty() {
            return Err(format!(
                "unsupported bases of nested or generic type {}",
                owner.qualified_name
            ));
        }
        let name = parent.name.as_ref().map_err(String::clone)?;
        let bound = self.signature_type(name, parent.scope, None, &mut |target| {
            dependencies(target, pending)
        })?;
        let Target::Source(base) = bound.target.original_definition() else {
            return Err(format!("unknown inheritance through {}", bound.display));
        };
        let base = *base as usize;
        let definition = &self.output.types[base];
        if definition.kind == "interface_declaration" && owner.kind != "interface_declaration" {
            return Ok(());
        }
        if owner.kind != "class_declaration"
            || definition.kind != "class_declaration"
            || !matches!(bound.target, Target::Source(_))
            || definition.enclosing.is_some()
        {
            return Err(format!("unsupported inheritance through {}", bound.display));
        }
        if let Some(previous) = self.superclasses.get(&id)
            && *previous != base
        {
            return Err(format!(
                "conflicting base classes of {}",
                owner.qualified_name
            ));
        }
        // Add a single class edge only after excluding a cycle. Lookup can
        // then walk nearest-first without recursion or a depth limit.
        let mut next = base;
        loop {
            if next == id {
                return Err(format!("cyclic inheritance of {}", owner.qualified_name));
            }
            let Some(&further) = self.superclasses.get(&next) else {
                break;
            };
            next = further;
        }
        self.superclasses.insert(id, base);
        Ok(())
    }
}
