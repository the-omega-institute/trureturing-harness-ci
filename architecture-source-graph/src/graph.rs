//! Resolve only exact, ordinary static signatures in a caller-selected compilation.
use crate::{
    Failure, Source, diagnostic,
    policy::{self, Query, Signature},
    syntax,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq, Eq)]
pub struct MethodSymbol<'a> {
    pub path: &'a str,
    pub owner: String,
    pub name: String,
    pub parameter: Option<&'static str>,
    pub result: String,
    pub private: bool,
}

impl MethodSymbol<'_> {
    pub fn display(&self) -> String {
        format!(
            "{}.{}({})",
            self.owner,
            self.name,
            self.parameter.unwrap_or_default()
        )
    }

    fn signature(&self) -> Signature<'_> {
        Signature {
            owner: self.owner.as_bytes(),
            name: self.name.as_bytes(),
            parameter: self.parameter.unwrap_or_default().as_bytes(),
            result: self.result.as_bytes(),
            path: self.path.as_bytes(),
            private: self.private,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    Invocation,
    MethodGroup,
}

#[derive(Debug)]
pub struct Reference<'g> {
    pub path: &'g str,
    pub byte_offset: usize,
    pub caller: &'g MethodSymbol<'g>,
    pub method: &'g MethodSymbol<'g>,
    /// A type name used as the receiver. An unqualified call has no such type use.
    pub receiver_type: Option<&'g str>,
    pub kind: ReferenceKind,
    declaration: usize,
}

#[derive(Debug)]
pub(crate) enum Use {
    Invocation { argument: Option<&'static str> },
    MethodGroup { delegate: String },
}

#[derive(Debug)]
pub(crate) struct Site {
    pub offset: usize,
    pub receiver: Option<String>,
    pub name: String,
    pub usage: Use,
}

#[derive(Debug)]
pub(crate) enum Type {
    Class {
        members: BTreeSet<String>,
    },
    Delegate {
        parameter: Option<&'static str>,
        result: &'static str,
    },
}

#[derive(Debug)]
pub(crate) struct Declaration<'a> {
    pub method: MethodSymbol<'a>,
    pub namespace: String,
    pub site: Option<Site>,
}

#[derive(Debug, Default)]
pub struct Graph<'a> {
    pub(crate) types: BTreeMap<String, Type>,
    pub(crate) declarations: Vec<Declaration<'a>>,
}

pub(crate) fn qualify(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_owned()
    } else {
        format!("{namespace}.{name}")
    }
}

impl<'a> Graph<'a> {
    /// Parse the complete selection. No project discovery, lexical prefilter or I/O.
    /// Call references separately so that Assert.Single runs before binding.
    pub fn from_sources(sources: &[Source<'a>]) -> Result<Self, Failure> {
        let mut graph = Self::default();
        let mut parser = syntax::parser()?;
        for source in sources {
            syntax::collect(&mut parser, *source, &mut graph)?;
        }
        Ok(graph)
    }

    /// Ordinary static methods in source order, including .scribe.cs declarations.
    pub fn methods(&self) -> impl Iterator<Item = &MethodSymbol<'a>> {
        self.declarations.iter().map(|d| &d.method)
    }

    fn signatures(&self) -> Vec<Signature<'_>> {
        self.methods().map(MethodSymbol::signature).collect()
    }

    /// Assert.Single over the non-Scribe definitions, before examining uses.
    pub fn single_method(&self, name: &str) -> Result<&MethodSymbol<'a>, Failure> {
        Ok(&self.declarations[self.single_id(name)?].method)
    }

    fn single_id(&self, name: &str) -> Result<usize, Failure> {
        let indices = policy::select(
            &self.signatures(),
            Query::Definition {
                name: name.as_bytes(),
            },
        );
        let Some(id) = policy::unique(&indices) else {
            let mut names: Vec<_> = indices
                .iter()
                .map(|&i| self.declarations[i].method.display())
                .collect();
            names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            return Err(Failure::assertion(diagnostic::single(&names)));
        };
        Ok(id)
    }

    /// Each site borrows the actual declaration in this graph. Reject the entire
    /// query if any method could need candidate-symbol or conversion semantics.
    pub fn references(&self) -> Result<Vec<Reference<'_>>, Failure> {
        let signatures = self.signatures();
        let mut references = Vec::new();
        for d in &self.declarations {
            let m = &d.method;
            let Some(site) = &d.site else { continue };
            let fail = |reason: &str| {
                Failure::unsupported(
                    m.path,
                    format!("byte {}: {reason} in {}", site.offset, m.display()),
                )
            };
            let receiver = if let Some(name) = &site.receiver {
                let Some(Type::Class { members }) = self.types.get(&m.owner) else {
                    return Err(fail("missing declaring class"));
                };
                if members.contains(name) {
                    return Err(fail("shadowed type receiver"));
                }
                qualify(&d.namespace, name)
            } else {
                m.owner.clone()
            };
            let (kind, parameter, result) = match &site.usage {
                Use::Invocation { argument } => {
                    (ReferenceKind::Invocation, *argument, m.result.as_str())
                }
                Use::MethodGroup { delegate } => {
                    let Some(Type::Delegate { parameter, result }) = self.types.get(delegate)
                    else {
                        return Err(fail("unresolved delegate"));
                    };
                    if delegate != &m.result {
                        return Err(fail("delegate conversion"));
                    }
                    (ReferenceKind::MethodGroup, *parameter, *result)
                }
            };
            let query = Query::Reference {
                receiver: receiver.as_bytes(),
                name: site.name.as_bytes(),
                parameter: parameter.unwrap_or_default().as_bytes(),
            };
            let candidates = policy::select(&signatures, query);
            let id = policy::unique(&candidates).ok_or_else(|| {
                fail(&format!(
                    "expected one exact binding for {receiver}.{}({}), found {}",
                    site.name,
                    parameter.unwrap_or_default(),
                    candidates.len()
                ))
            })?;
            if !policy::compatible(signatures[id], m.owner.as_bytes(), result.as_bytes()) {
                return Err(fail(&format!(
                    "inaccessible or incompatible method {receiver}.{}",
                    site.name
                )));
            }
            references.push(Reference {
                method: &self.declarations[id].method,
                caller: m,
                receiver_type: site
                    .receiver
                    .as_ref()
                    .map(|_| self.declarations[id].method.owner.as_str()),
                declaration: id,
                path: m.path,
                byte_offset: site.offset,
                kind,
            });
        }
        Ok(references)
    }

    /// Return distinct paths in StringComparer.Ordinal order for a unique target.
    pub fn production_reference_paths(&self, name: &str) -> Result<Vec<&str>, Failure> {
        let target = self.single_id(name)?;
        let sites = self
            .references()?
            .into_iter()
            .map(|s| (s.path, s.declaration))
            .collect::<Vec<_>>();
        let mut paths = policy::project(&sites, target);
        paths.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        paths.dedup();
        Ok(paths)
    }
}
