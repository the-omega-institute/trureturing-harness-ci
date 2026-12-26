//! Keep only declaration facts between files. Never retain a syntax tree
//! for the whole selection.
use super::*;
use tree_sitter::{Node, Parser};

fn children(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..node.named_child_count())
        .filter_map(move |i| node.named_child(i as _))
        .filter(|c| !matches!(c.kind(), "comment" | "documentation_comment"))
}

fn token(node: Node<'_>, kind: &str) -> bool {
    node.children(&mut node.walk()).any(|n| n.kind() == kind)
}

fn field<'t>(node: Node<'t>, key: &str) -> Result<Node<'t>, String> {
    node.child_by_field_name(key)
        .ok_or_else(|| format!("missing {key} on {}", node.kind()))
}

fn id(s: Source<'_>, n: Node<'_>) -> Result<String, String> {
    s.id(n)
        .map_err(|_| format!("unsupported identifier {}", s.text(n)))
}

fn name(s: Source<'_>, n: Node<'_>) -> Result<Name, String> {
    let mut out = Name::default();
    match n.kind() {
        "identifier" => out.parts.push(id(s, n)?),
        "predefined_type" => {
            out.predefined = true;
            out.parts.push(s.text(n).into());
        }
        "generic_name" => {
            let mut cs = children(n);
            out.parts
                .push(id(s, cs.next().ok_or("missing generic type")?)?);
            out.arguments = children(cs.next().ok_or("missing type arguments")?)
                .map(|t| name(s, t))
                .collect::<Result<_, _>>()?;
            if out.arguments.is_empty() {
                return Err("open generic type".into());
            }
        }
        "qualified_name" | "alias_qualified_name" => {
            out = name(s, field(n, "name")?)?;
            if n.kind() == "alias_qualified_name" {
                out.root = Some(id(s, field(n, "alias")?)?);
            } else {
                let mut left = name(s, field(n, "qualifier")?)?;
                if !left.arguments.is_empty() {
                    return Err(format!("constructed qualifier {}", s.text(n)));
                }
                left.parts.append(&mut out.parts);
                out.parts = left.parts;
                out.root = left.root;
            }
        }
        "array_type" => {
            out = name(s, field(n, "type")?)?;
            let rank = field(n, "rank")?;
            if children(rank).next().is_some() {
                return Err("nonliteral array rank".into());
            }
            out.ranks.push('[');
            out.ranks.extend(
                rank.children(&mut rank.walk())
                    .filter(|n| n.kind() == ",")
                    .map(|_| ','),
            );
            out.ranks.push(']');
        }
        _ => return Err(format!("unsupported signature type {}", s.text(n))),
    }
    Ok(out)
}

struct Input<'a, 's> {
    path: &'a str,
    source: Source<'s>,
    synthetic: bool,
}

impl<'a> Input<'a, '_> {
    fn site(&self, n: Node<'_>) -> Site<'a> {
        Site {
            path: self.path,
            byte: n.start_byte(),
        }
    }

    fn modifier(&self, n: Node<'_>, m: &str) -> bool {
        children(n).any(|c| c.kind() == "modifier" && self.source.text(c) == m)
    }

    fn directive(&self, scope: usize, n: Node<'_>) -> Result<Directive<'a>, String> {
        let alias = n
            .child_by_field_name("name")
            .map(|node| id(self.source, node))
            .transpose()?;
        let target = children(n).last().ok_or("missing using target")?;
        let global = token(n, "global");
        if self.synthetic && !global {
            return Err("expected a global implicit import".into());
        }
        let name = name(self.source, target)?;
        if !name.ranks.is_empty() {
            return Err("unsupported array alias".into());
        }
        Ok(Directive {
            site: self.site(n),
            scope,
            global,
            is_static: token(n, "static"),
            alias,
            name,
        })
    }

    fn method(
        &self,
        n: Node<'_>,
        scope: usize,
        owner: usize,
    ) -> Result<Option<Method<'a>>, String> {
        if children(n).any(|x| x.kind() == "explicit_interface_specifier")
            || id(self.source, field(n, "name")?)? != "Main"
        {
            return Ok(None);
        }
        if n.child_by_field_name("type_parameters").is_some() || self.modifier(n, "partial") {
            return Err("generic or partial Main requires method normalization".into());
        }
        let parameters = children(field(n, "parameters")?)
            .map(|p| {
                if p.kind() != "parameter" || children(p).any(|n| n.kind() == "modifier") {
                    return Err("unsupported Main parameter modifier".into());
                }
                name(self.source, field(p, "type")?)
            })
            .collect::<Result<_, String>>()?;
        Ok(Some(Method {
            site: self.site(n),
            scope,
            owner,
            is_static: self.modifier(n, "static"),
            is_public: self.modifier(n, "public"),
            result: name(self.source, field(n, "returns")?)?,
            parameters,
        }))
    }
}

impl<'a> Compilation<'a> {
    pub(super) fn parse(
        &mut self,
        parser: &mut Parser,
        path: &'a str,
        text: &str,
        synthetic: bool,
    ) {
        let input = Input {
            path,
            source: Source {
                relative_path: path,
                text,
            },
            synthetic,
        };
        let Some(tree) = parser.parse(text, None) else {
            self.error(Site { path, byte: 0 }, "C# parser stopped");
            return;
        };
        let root = tree.root_node();
        if root.has_error() {
            let mut pending = vec![root];
            while let Some(n) = pending.pop() {
                if n.is_error() || n.is_missing() {
                    self.error(input.site(n), format!("invalid C# syntax ({})", n.kind()));
                }
                pending.extend(n.children(&mut n.walk()).filter(|c| c.has_error()));
            }
            return;
        }
        let scope = self.scopes.len();
        self.scopes.push(Scope {
            parent: Some(0),
            ..Default::default()
        });
        self.visit(&input, root, scope, None);
    }

    fn visit(&mut self, input: &Input<'a, '_>, body: Node<'_>, scope: usize, owner: Option<usize>) {
        for n in children(body) {
            if body.child_by_field_name("name") == Some(n) {
                continue;
            }
            if let Err(detail) = self.item(input, n, scope, owner) {
                self.error(input.site(n), detail);
            }
        }
    }

    fn item(
        &mut self,
        input: &Input<'a, '_>,
        n: Node<'_>,
        scope: usize,
        owner: Option<usize>,
    ) -> Result<(), String> {
        let s = input.source;
        let site = input.site(n);
        if input.synthetic && n.kind() != "using_directive" {
            return Err("implicit input must contain only global imports".into());
        }
        match n.kind() {
            "using_directive" => {
                let d = input.directive(scope, n)?;
                if d.global && self.scopes[scope].parent != Some(0) {
                    return Err("global using inside namespace".into());
                }
                self.directives.push(d);
            }
            "namespace_declaration" | "file_scoped_namespace_declaration" => {
                let ns = name(s, field(n, "name")?)?;
                if ns.root.is_some() || !ns.arguments.is_empty() {
                    return Err("unsupported namespace".into());
                }
                let prefix = qualify(&self.scopes[scope].prefix, &ns.parts.join("."));
                self.namespace(site, &prefix);
                let child = self.scopes.len();
                self.scopes.push(Scope {
                    prefix,
                    parent: Some(scope),
                    ..Default::default()
                });
                self.visit(
                    input,
                    n.child_by_field_name("body").unwrap_or(n),
                    child,
                    None,
                );
            }
            "class_declaration"
            | "struct_declaration"
            | "interface_declaration"
            | "record_declaration"
            | "delegate_declaration"
            | "enum_declaration" => {
                if input.modifier(n, "file") {
                    return Err("file-local type requires file identity".into());
                }
                let simple = id(s, field(n, "name")?)?;
                let mut parameters = Vec::new();
                if let Some(list) = children(n).find(|c| c.kind() == "type_parameter_list") {
                    for t in children(list) {
                        parameters.push(id(s, field(t, "name")?)?)
                    }
                }
                let parent = owner.map_or(&self.scopes[scope].prefix, |id| {
                    &self.output.types[id].qualified_name
                });
                let qualified_name = qualify(parent, &display(&simple, &parameters));
                let kind = if n.kind() == "record_declaration" && token(n, "struct") {
                    "record_struct"
                } else {
                    n.kind()
                };
                let index = self.declare(
                    scope,
                    Definition {
                        id: 0,
                        enclosing: owner.map(|i| i as u64),
                        name: simple,
                        kind: kind.into(),
                        qualified_name,
                        parameters,
                        partial: input.modifier(n, "partial"),
                        parts: vec![site],
                    },
                )?;
                if let Some(list) = children(n).find(|c| c.kind() == "base_list") {
                    let bases = self.bases.entry(index).or_default();
                    for base in children(list) {
                        bases.push(Base {
                            scope,
                            name: id(s, base),
                        });
                    }
                }
                if owner.is_some()
                    && !input.modifier(n, "public")
                    && (!input.modifier(n, "internal") || input.modifier(n, "private"))
                {
                    self.restricted.insert(index);
                }
                if let Some(body) = n.child_by_field_name("body") {
                    self.visit(input, body, scope, Some(index));
                }
            }
            "method_declaration" => {
                let owner = owner.ok_or("missing method owner")?;
                if let Some(mut method) = input.method(n, scope, owner)? {
                    if self.output.types[owner].kind == "interface_declaration"
                        && !["private", "protected", "internal"]
                            .iter()
                            .any(|m| input.modifier(n, m))
                    {
                        method.is_public = true;
                    }
                    self.methods.push(method);
                }
            }
            "extension_declaration" => {
                let outer = owner.ok_or("extension without a container")?;
                let receiver = children(n)
                    .find(|c| c.kind() == "receiver_parameter")
                    .ok_or("missing extension receiver")?;
                let ty = name(s, field(receiver, "type")?)?;
                if children(n).any(|c| c.kind() == "type_parameter_list") {
                    return Err("generic extension receiver".into());
                }
                self.receivers.push((site, scope, outer, ty));
                let body = children(n)
                    .find(|c| c.kind() == "extension_body")
                    .ok_or("missing extension body")?;
                // Groupings are synthesized, never source type candidates.
                for member in children(body) {
                    if member.kind() == "method_declaration"
                        && id(s, field(member, "name")?)? == "Main"
                    {
                        return Err("Main in synthesized extension grouping".into());
                    }
                }
            }
            "global_statement" => self.output.globals.push(site),
            "preproc_if" | "preproc_define" | "preproc_undef" | "extern_alias_directive" => {
                return Err(format!("unsupported active scope ({})", n.kind()));
            }
            // Members other than types and ordinary methods cannot supply
            // a Main declaration. Do not descend into local functions.
            "field_declaration"
            | "property_declaration"
            | "indexer_declaration"
            | "constructor_declaration"
            | "destructor_declaration"
            | "operator_declaration"
            | "conversion_operator_declaration"
            | "event_declaration"
            | "event_field_declaration"
            | "enum_member_declaration"
            | "global_attribute"
            | "preproc_nullable"
            | "preproc_pragma"
            | "preproc_region"
            | "preproc_endregion" => {}
            unexpected => return Err(format!("unsupported declaration ({unexpected})")),
        }
        Ok(())
    }
}
