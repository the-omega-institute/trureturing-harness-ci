//! Preserve source occurrences, even when several have one signature.
//! Ordinary method applicability here is deliberately limited to identity conversions.
use super::parse::{children, field, id, name, token};
use super::*;
use std::borrow::Cow;
use tree_sitter::Node;

#[derive(Debug)]
enum Signature {
    Block(Vec<static_extensions::Method>),
    Method(Vec<Target>),
    Property,
}
pub(super) type Unsupported = Cow<'static, str>;

#[derive(Debug)]
pub struct Member<'a> {
    pub site: Site<'a>,
    pub name: String,
    pub kind: String,
    // A declaration with an unsupported signature must still block a
    // same-name query. Avoid allocating a message for every such member.
    signature: Result<Signature, Unsupported>,
}

pub(super) struct Pending {
    owner: usize,
    index: usize,
    scope: usize,
    parameters: Vec<Name>,
}

/// Exact ordinary member lookup on an already bound source type.
#[derive(Debug, PartialEq, Eq)]
pub enum StaticBinding<'a> {
    Bound(Site<'a>),
    /// An established null symbol with every equally good occurrence.
    Ambiguous(Vec<Site<'a>>),
}

impl<'a> Definition<'a> {
    /// Resolve an accessible ordinary static method after receiver binding.
    /// The caller supplies the original source path for file-local visibility.
    /// Supply the positional argument types from this compilation. An
    /// unsupported lookup is an error, including no exact signature.
    pub fn exact_static_call(
        &self,
        path: &str,
        name: &str,
        arguments: &[Target],
    ) -> Result<StaticBinding<'a>, String> {
        self.select(path, name, Some(arguments))
    }

    /// Read a public or internal expression-bodied static property.
    pub fn static_property(&self, path: &str, name: &str) -> Result<StaticBinding<'a>, String> {
        self.select(path, name, None)
    }

    fn select(
        &self,
        path: &str,
        name: &str,
        arguments: Option<&[Target]>,
    ) -> Result<StaticBinding<'a>, String> {
        let mut exact = vec![false; self.members.len()];
        let mut complete = self.kind == "class_declaration"
            && self.enclosing.is_none()
            && self.parameters.is_empty()
            && !self.has_bases
            && self.file_scope.is_none_or(|p| p == path);
        for (i, member) in self
            .members
            .iter()
            .enumerate()
            .filter(|(_, m)| m.name == name)
        {
            match (&member.signature, arguments) {
                (Ok(Signature::Method(types)), Some(args)) => {
                    if types == args {
                        exact[i] = true;
                    }
                }
                (Ok(Signature::Property), None) => exact[i] = true,
                (Ok(_), _) => complete = false,
                (Err(reason), _) => {
                    return Err(format!(
                        "{}: byte {}: {reason} for {name}",
                        member.site.path, member.site.byte
                    ));
                }
            }
        }
        complete &= !arguments
            .unwrap_or_default()
            .iter()
            .any(|t| matches!(t, Target::Namespace(_) | Target::Parameter { .. }));
        let matches = policy::occurrences(&exact);
        match policy::exact_member(&matches, complete) {
            Some(Some(i)) => Ok(StaticBinding::Bound(self.members[i].site)),
            Some(None) => Ok(StaticBinding::Ambiguous(
                matches.into_iter().map(|i| self.members[i].site).collect(),
            )),
            None => Err(format!(
                "unsupported exact member {}.{name} in {path}",
                self.qualified_name
            )),
        }
    }
}

pub(super) struct Parameter {
    pub name: Name,
    pub out: bool,
}

pub(super) fn parameters(
    s: Source<'_>,
    node: Node<'_>,
    extension: bool,
) -> Result<Option<Vec<Parameter>>, Unsupported> {
    if !matches!(node.kind(), "method_declaration" | "property_declaration") {
        return Err("non-callable member".into());
    }
    let modifiers: Vec<_> = children(node)
        .filter(|n| n.kind() == "modifier")
        .map(|n| s.text(n))
        .collect();
    if !modifiers.contains(&"static")
        || !modifiers
            .iter()
            .any(|m| matches!(*m, "public" | "internal"))
        || modifiers.iter().any(|m| {
            matches!(
                *m,
                "private" | "protected" | "partial" | "abstract" | "virtual"
            )
        })
        || children(node).any(|c| {
            matches!(
                c.kind(),
                "type_parameter_list" | "explicit_interface_specifier" | "attribute_list"
            ) || c.kind().starts_with("preproc_")
        })
    {
        return Err("unsupported static member".into());
    }
    if node.kind() == "property_declaration" {
        return if children(node).any(|n| n.kind() == "arrow_expression_clause") {
            Ok(None)
        } else {
            Err("unsupported property accessors".into())
        };
    }
    let list = field(node, "parameters")?;
    if token(list, "params") {
        return Err("params array".into());
    }
    children(list)
        .map(|p| {
            if p.kind() != "parameter"
                || token(p, "=")
                || children(p)
                    .any(|c| c.kind() == "attribute_list" || c.kind().starts_with("preproc_"))
            {
                return Err("unsupported argument mode".into());
            }
            let modes = children(p)
                .filter(|c| c.kind() == "modifier")
                .map(|c| s.text(c))
                .collect::<Vec<_>>();
            let out = match modes.as_slice() {
                [] => false,
                ["out"] if extension => true,
                _ => return Err("unsupported argument mode".into()),
            };
            Ok(Parameter {
                name: name(s, field(p, "type")?)?,
                out,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

impl<'a> Declarations<'a> {
    pub(super) fn record_member(
        &mut self,
        path: &'a str,
        source: Source<'_>,
        owner: usize,
        scope: usize,
        n: Node<'_>,
    ) -> Result<(), String> {
        let mut add = |member: Node<'_>| -> Result<(), String> {
            let simple = if let Some(label) = member.child_by_field_name("name") {
                id(source, label)?
            } else {
                // Operators, indexers and extension blocks have no ordinary
                // identifier. Retain their locations without inventing one.
                String::new()
            };
            let def = &mut self.types[owner];
            let signature = if n.kind() == "extension_declaration" {
                static_extensions::block(
                    source,
                    n,
                    owner,
                    scope,
                    def.members.len(),
                    &mut self.extension_signatures,
                )
                .map(Signature::Block)
            } else {
                match parameters(source, n, false) {
                    Ok(None) => Ok(Signature::Property),
                    Ok(Some(parameters)) if parameters.is_empty() => Ok(Signature::Method(vec![])),
                    Ok(Some(parameters)) => {
                        self.signatures.push(Pending {
                            owner,
                            index: def.members.len(),
                            scope,
                            parameters: parameters.into_iter().map(|p| p.name).collect(),
                        });
                        Err("unresolved parameter list".into())
                    }
                    Err(reason) => Err(reason),
                }
            };
            let accessors = if n.kind() == "property_declaration" {
                property_accessors(n, path, &simple)?
            } else {
                Vec::new()
            };
            def.members.push(Member {
                name: simple,
                site: Site {
                    path,
                    byte: member.start_byte(),
                },
                kind: n.kind().into(),
                signature,
            });
            def.members.extend(accessors);
            Ok(())
        };
        if matches!(n.kind(), "field_declaration" | "event_field_declaration") {
            let vars = children(n)
                .find(|x| x.kind() == "variable_declaration")
                .ok_or("missing field declaration")?;
            for field in children(vars).filter(|x| x.kind() == "variable_declarator") {
                add(field)?;
            }
        } else {
            add(n)?;
        }
        Ok(())
    }

    pub(super) fn bind_member_signatures(&mut self) {
        for pending in std::mem::take(&mut self.extension_signatures) {
            let bound = pending.bind(self);
            if let Ok(Signature::Block(methods)) =
                &mut self.types[pending.owner].members[pending.index].signature
            {
                methods[pending.method].signature = bound;
            }
        }
        for p in std::mem::take(&mut self.signatures) {
            let bound = p
                .parameters
                .iter()
                .map(|param| {
                    self.ty(param, p.scope, Some(p.owner), false)
                        .map(|s| s.target)
                })
                .collect::<Result<Vec<_>, _>>();
            self.types[p.owner].members[p.index].signature =
                bound.map(Signature::Method).map_err(Unsupported::from);
        }
    }
}

fn property_accessors<'a>(
    n: Node<'_>,
    path: &'a str,
    property: &str,
) -> Result<Vec<Member<'a>>, String> {
    let mut result = Vec::new();
    let mut push = |prefix: &str, node: Node<'_>| {
        result.push(Member {
            name: format!("{prefix}_{property}"),
            site: Site {
                path,
                byte: node.start_byte(),
            },
            kind: "accessor_declaration".into(),
            signature: Err("property accessor".into()),
        })
    };
    for child in children(n) {
        if child.kind() == "arrow_expression_clause" {
            push("get", child);
        } else if child.kind() == "accessor_list" {
            for accessor in children(child) {
                if token(accessor, "get") {
                    push("get", accessor);
                } else if token(accessor, "set") || token(accessor, "init") {
                    push("set", accessor);
                } else {
                    return Err("unsupported property accessor".into());
                }
            }
        }
    }
    Ok(result)
}

impl Member<'_> {
    pub(super) fn block(&self) -> Result<&[static_extensions::Method], String> {
        match &self.signature {
            Ok(Signature::Block(methods)) => Ok(methods),
            Err(detail) => Err(format!(
                "{}: byte {}: {detail}",
                self.site.path, self.site.byte
            )),
            _ => Err("missing extension block".into()),
        }
    }
}

impl<'a> Declarations<'a> {
    /// Resolve an ordinary static method at this invocation. No method group
    /// or extension fallback is inferred from an absent exact overload.
    pub fn invocation(
        &self,
        source: Source<'_>,
        node: Node<'_>,
    ) -> Result<StaticBinding<'a>, String> {
        if node.kind() != "invocation_expression" {
            return Err("expected an invocation".into());
        }
        let function = field(node, "function")?;
        if function.kind() != "member_access_expression" {
            return Err("expected a qualified static call".into());
        }
        let label = field(function, "name")?;
        let receiver = field(function, "expression")?;
        if !token(function, ".") || label.kind() != "identifier" {
            return Err("unsupported method or receiver".into());
        }
        let terminal = match receiver.kind() {
            "identifier" => receiver,
            "alias_qualified_name" | "member_access_expression" => field(receiver, "name")?,
            _ => return Err("unsupported receiver expression".into()),
        };
        let owner = match self.simple_name(source, terminal)? {
            NameBinding::Type(Target::Source(owner))
            | NameBinding::Alias(Target::Source(owner)) => owner,
            _ => return Err("expected an ordinary source receiver".into()),
        };
        let name = id(source, label)?;
        let arguments = children(field(node, "arguments")?)
            .map(|arg| {
                if arg.kind() != "argument" {
                    return Err("unsupported argument".into());
                }
                let value = children(arg).next().ok_or("missing argument")?;
                if !policy::literal_value(
                    arg.child_by_field_name("name").is_some(),
                    ["in", "out", "ref"].iter().any(|kind| token(arg, kind)),
                    token(value, "string_literal_encoding")
                        || source.text(value).ends_with("u8")
                        || source.text(value).ends_with("U8"),
                ) {
                    return Err("expected positional literal value".into());
                }
                let meta = match value.kind() {
                    "string_literal" | "verbatim_string_literal" | "raw_string_literal" => {
                        "System.String"
                    }
                    "boolean_literal" => "System.Boolean",
                    "character_literal" => "System.Char",
                    "integer_literal" if source.text(value).parse::<i32>().is_ok() => {
                        "System.Int32"
                    }
                    _ => return Err(format!("unsupported argument ({})", value.kind())),
                };
                if !self.references.contains_key(meta) {
                    return Err(format!("missing literal type {meta}"));
                }
                Ok(Target::Metadata(meta.into()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        self.types[owner as usize].exact_static_call(source.relative_path, &name, &arguments)
    }
}
