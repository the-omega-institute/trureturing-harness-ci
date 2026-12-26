//! Static C# 14 methods on an already bound receiver. Grouping IDs belong
//! to this compilation. Only the outer source ID is a census candidate.
use super::members::{Parameter, Unsupported, parameters};
use super::parse::{children, id};
use super::*;
use tree_sitter::Node;

#[derive(Debug)]
pub(super) struct Method {
    byte: usize,
    name: String,
    pub signature: Result<Vec<(Target, bool)>, Unsupported>,
}

pub(super) struct Pending {
    pub owner: usize,
    pub index: usize,
    pub method: usize,
    scope: usize,
    parameters: Vec<Parameter>,
}

impl Pending {
    pub fn bind(&self, c: &Declarations<'_>) -> Result<Vec<(Target, bool)>, Unsupported> {
        self.parameters
            .iter()
            .map(|p| {
                let ty = c.ty(&p.name, self.scope, Some(self.owner), false)?;
                Ok((ty.target, p.out))
            })
            .collect()
    }
}

pub(super) fn block(
    source: Source<'_>,
    node: Node<'_>,
    owner: usize,
    scope: usize,
    index: usize,
    pending: &mut Vec<Pending>,
) -> Result<Vec<Method>, Unsupported> {
    let body = children(node)
        .find(|n| n.kind() == "extension_body")
        .ok_or("missing extension body")?;
    let mut methods = vec![];
    for member in children(body) {
        // An operator has no simple method name. A same-name property,
        // instance method or generic method must block a successful lookup.
        if member.kind() == "operator_declaration" {
            continue;
        }
        let name = id(
            source,
            member
                .child_by_field_name("name")
                .ok_or("unnamed extension member")?,
        )?;
        let signature = match parameters(source, member, true) {
            Ok(Some(parameters)) => {
                pending.push(Pending {
                    owner,
                    scope,
                    index,
                    method: methods.len(),
                    parameters,
                });
                Err("unresolved extension signature".into())
            }
            Ok(None) => Err("extension property".into()),
            Err(e) => Err(e),
        };
        methods.push(Method {
            byte: member.start_byte(),
            name,
            signature,
        });
    }
    Ok(methods)
}

/// A positional argument with a known compile-time type.
pub enum Argument<'t> {
    /// For source definitions supply the implemented closed interfaces.
    /// Unknown or external boxing eligibility permits identity only.
    Value {
        ty: &'t Target,
        interfaces: &'t [Target],
    },
    /// For a metadata type the caller must establish which closed interfaces
    /// admit implicit reference or boxing conversions. InterfaceImpl rows
    /// alone are insufficient. Omit every unknown or disallowed conversion.
    MetadataValue {
        ty: &'t Target,
        implicit_interfaces: &'t [Target],
    },
    Out(&'t Target),
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct ExtensionSite<'a> {
    pub site: Site<'a>,
    pub group: u64,
    pub container: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExtensionBinding<'a> {
    Bound(ExtensionSite<'a>),
    Ambiguous(Vec<ExtensionSite<'a>>),
}

impl<'a> Declarations<'a> {
    /// Query one complete tier of accessible static extension containers
    /// after ordinary member lookup. The caller binds the qualifier and
    /// arguments, establishes accessibility and rules out dynamic dispatch.
    /// Only a single parameter signature per arity and mode is supported.
    pub fn static_extension_call(
        &self,
        path: &str,
        containers: &[u64],
        receiver: &Target,
        name: &str,
        arguments: &[Argument<'_>],
    ) -> Result<ExtensionBinding<'a>, String> {
        for &id in containers {
            let Some(t) = self.types.get(id as usize) else {
                return Err(format!("unknown extension container {id} in {path}"));
            };
            if t.id != id
                || t.kind != "class_declaration"
                || t.enclosing.is_some()
                || !t.parameters.is_empty()
                || t.has_bases
                || t.file_scope.is_some_and(|p| p != path)
            {
                return Err(format!(
                    "unsupported extension container {} in {path}",
                    t.qualified_name
                ));
            }
        }
        let mut sites = Vec::new();
        let mut signature = None;
        for group in self
            .extensions
            .iter()
            .filter(|g| containers.contains(&g.container) && &g.receiver == receiver)
        {
            let block = self.types[group.container as usize]
                .members
                .iter()
                .find(|m| m.site == group.site)
                .ok_or("missing source extension group")?;
            for method in block.block()?.iter().filter(|m| m.name == name) {
                let parameters = method.signature.as_ref().map_err(|detail| {
                    format!(
                        "{}: byte {}: {detail} for {name}",
                        group.site.path, method.byte
                    )
                })?;
                if parameters.len() != arguments.len()
                    || parameters
                        .iter()
                        .zip(arguments)
                        .any(|((_, out), a)| *out != matches!(a, Argument::Out(_)))
                {
                    continue;
                }
                if signature
                    .replace(parameters)
                    .is_some_and(|prev| prev != parameters)
                {
                    return Err(format!(
                        "unsupported extension overloads for {name} in {path}"
                    ));
                }
                sites.push(ExtensionSite {
                    site: Site {
                        path: group.site.path,
                        byte: method.byte,
                    },
                    group: group.id,
                    container: group.container,
                });
            }
        }
        let applicable = signature.is_some_and(|parameters| {
            let applied: Vec<_> = parameters
                .iter()
                .zip(arguments)
                .map(|((ty, out), arg)| {
                    let (supplied, interface, eligible) = match arg {
                        Argument::Value {
                            ty: actual,
                            interfaces,
                        } => {
                            let ref_like = match actual.original_definition() {
                                Target::Source(id) => self
                                    .types
                                    .get(*id as usize)
                                    .filter(|d| d.id == *id)
                                    .map(|d| d.ref_like),
                                _ => None,
                            };
                            (
                                *actual,
                                interfaces.contains(ty),
                                policy::source_interface(ref_like),
                            )
                        }
                        Argument::MetadataValue {
                            ty: actual,
                            implicit_interfaces,
                        } => (
                            *actual,
                            implicit_interfaces.contains(ty),
                            matches!(actual.original_definition(), Target::Metadata(_)),
                        ),
                        Argument::Out(actual) => (*actual, false, false),
                    };
                    !matches!(supplied, Target::Namespace(_) | Target::Parameter { .. })
                        && policy::extension_argument(
                            *out,
                            matches!(arg, Argument::Out(_)),
                            supplied == ty,
                            interface,
                            eligible,
                        )
                })
                .collect();
            policy::extension_signature(parameters.len(), arguments.len(), &applied)
        });
        match policy::extension_choice(sites.len(), applicable) {
            Some(true) => Ok(ExtensionBinding::Bound(sites[0])),
            Some(false) => Ok(ExtensionBinding::Ambiguous(sites)),
            None => Err(format!(
                "unsupported static extension call {name} in {path}"
            )),
        }
    }
}
