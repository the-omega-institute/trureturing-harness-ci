//! Translate a closed subset of C# into declarations and unresolved sites.
//! Unknown constructs must fail even in negative assertions.
use crate::{
    Failure, Graph, MethodSymbol, Source,
    graph::{Declaration, Site, Type, Use, qualify},
};
use std::collections::BTreeSet;
use tree_sitter::{Node, Parser};

type Result<T> = std::result::Result<T, Failure>;

pub fn parser() -> Result<Parser> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .map_err(|e| Failure::unsupported("C# grammar", e))?;
    Ok(parser)
}

fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|n| n.kind() != "comment")
        .collect()
}

pub fn collect<'a>(parser: &mut Parser, source: Source<'a>, graph: &mut Graph<'a>) -> Result<()> {
    let tree = parser
        .parse(source.text, None)
        .ok_or_else(|| Failure::unsupported(source.relative_path, "C# parser stopped"))?;
    let root = tree.root_node();
    if root.has_error() {
        return Err(source.error(root, "invalid or unsupported C# syntax"));
    }
    for item in children(root) {
        match item.kind() {
            "file_scoped_namespace_declaration" | "namespace_declaration" => {
                let name = source.field(item, "name")?;
                let namespace = source.id(name)?;
                let body = item.child_by_field_name("body").unwrap_or(item);
                for member in children(body) {
                    if member != name {
                        source.declare(member, &namespace, graph)?;
                    }
                }
            }
            _ => source.declare(item, "", graph)?,
        }
    }
    Ok(())
}

impl<'a> Source<'a> {
    pub(crate) fn text(self, node: Node<'_>) -> &'a str {
        &self.text[node.byte_range()]
    }

    fn error(self, node: Node<'_>, reason: &str) -> Failure {
        Failure::unsupported(
            self.relative_path,
            format!("byte {}: {reason} ({})", node.start_byte(), node.kind()),
        )
    }

    fn field<'t>(self, node: Node<'t>, field: &str) -> Result<Node<'t>> {
        node.child_by_field_name(field)
            .ok_or_else(|| self.error(node, field))
    }

    pub(crate) fn decoded_identifier(self, node: Node<'_>) -> Result<String> {
        let invalid = || self.error(node, "unsupported identifier");
        if node.kind() != "identifier" {
            return Err(invalid());
        }
        let raw = self.text(node);
        let mut chars = raw.strip_prefix('@').unwrap_or(raw).chars();
        let mut value = String::new();
        while let Some(mut c) = chars.next() {
            if c == '\\' {
                let size = match chars.next() {
                    Some('u') => 4,
                    Some('U') => 8,
                    _ => return Err(invalid()),
                };
                let hex = chars.by_ref().take(size).collect::<String>();
                if hex.len() != size || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(invalid());
                }
                c = u32::from_str_radix(&hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(invalid)?;
            }
            value.push(c);
        }
        Ok(value)
    }

    fn id(self, node: Node<'_>) -> Result<String> {
        let value = self.decoded_identifier(node)?;
        if value
            .chars()
            .enumerate()
            .any(|(i, c)| c != '_' && !c.is_ascii_alphabetic() && (i == 0 || !c.is_ascii_digit()))
        {
            return Err(self.error(node, "unsupported identifier"));
        }
        Ok(value)
    }

    fn name(self, node: Node<'_>) -> Result<String> {
        self.id(self.field(node, "name")?)
    }

    fn modifiers(self, node: Node<'_>, allowed: &[&str]) -> Result<BTreeSet<&'a str>> {
        let mut mods = BTreeSet::new();
        for m in children(node)
            .into_iter()
            .filter(|n| n.kind() == "modifier")
        {
            let text = self.text(m);
            if !allowed.contains(&text) || !mods.insert(text) {
                return Err(self.error(m, "unsupported modifier"));
            }
        }
        if mods
            .iter()
            .filter(|m| matches!(**m, "private" | "internal" | "public"))
            .count()
            > 1
        {
            return Err(self.error(node, "conflicting access"));
        }
        Ok(mods)
    }

    fn declare(self, node: Node<'_>, ns: &str, graph: &mut Graph<'a>) -> Result<()> {
        let mods = self.modifiers(node, &["public", "internal", "static"])?;
        let owner = qualify(ns, &self.name(node)?);
        if graph.types.contains_key(&owner) {
            return Err(self.error(node, "ambiguous or partial type"));
        }
        let ty = match node.kind() {
            "delegate_declaration" if !mods.contains("static") => {
                self.only(
                    node,
                    &[
                        "modifier",
                        "identifier",
                        "predefined_type",
                        "parameter_list",
                    ],
                )?;
                let (parameter, _) = self.parameter(node)?;
                Type::Delegate {
                    parameter,
                    result: self.primitive(self.field(node, "type")?)?,
                }
            }
            "class_declaration" if mods.contains("static") => {
                self.only(node, &["modifier", "identifier", "declaration_list"])?;
                let mut members = BTreeSet::new();
                for member in children(self.field(node, "body")?) {
                    match member.kind() {
                        "method_declaration" => {
                            let d = self.method(member, ns, &owner)?;
                            members.insert(d.method.name.clone());
                            graph.declarations.push(d);
                        }
                        "field_declaration" => {
                            members.insert(self.string_constant(member)?);
                        }
                        _ => return Err(self.error(member, "unsupported class member")),
                    }
                }
                Type::Class { members }
            }
            _ => return Err(self.error(node, "expected static class or delegate")),
        };
        graph.types.insert(owner, ty);
        Ok(())
    }

    fn only(self, node: Node<'_>, kinds: &[&str]) -> Result<()> {
        if let Some(n) = children(node)
            .into_iter()
            .find(|n| !kinds.contains(&n.kind()))
        {
            return Err(self.error(n, "unsupported declaration syntax"));
        }
        Ok(())
    }

    fn string_constant(self, field: Node<'_>) -> Result<String> {
        let mods = self.modifiers(field, &["public", "internal", "private", "const"])?;
        self.only(field, &["modifier", "variable_declaration"])?;
        let invalid = || self.error(field, "expected a constant string literal");
        let declaration = children(field)
            .into_iter()
            .find(|n| n.kind() == "variable_declaration")
            .ok_or_else(invalid)?;
        let [ty, var] = children(declaration)[..] else {
            return Err(invalid());
        };
        let [name, value] = children(var)[..] else {
            return Err(invalid());
        };
        if !mods.contains("const")
            || self.text(ty) != "string"
            || !matches!(
                value.kind(),
                "string_literal" | "verbatim_string_literal" | "raw_string_literal"
            )
        {
            return Err(invalid());
        }
        self.id(name)
    }

    fn primitive(self, node: Node<'_>) -> Result<&'static str> {
        match self.text(node) {
            "int" => Ok("int"),
            "bool" => Ok("bool"),
            _ => Err(self.error(node, "unsupported type")),
        }
    }

    fn parameter(self, node: Node<'_>) -> Result<(Option<&'static str>, Option<String>)> {
        let params = self.field(node, "parameters")?;
        match &children(params)[..] {
            [] => Ok((None, None)),
            [p] if p.kind() == "parameter" && children(*p).len() == 2 => Ok((
                Some(self.primitive(self.field(*p, "type")?)?),
                Some(self.name(*p)?),
            )),
            _ => Err(self.error(params, "unsupported parameter list")),
        }
    }

    fn method(self, node: Node<'_>, ns: &str, owner: &str) -> Result<Declaration<'a>> {
        self.only(
            node,
            &[
                "modifier",
                "predefined_type",
                "identifier",
                "parameter_list",
                "arrow_expression_clause",
                "block",
            ],
        )?;
        let mods = self.modifiers(node, &["private", "public", "internal", "static"])?;
        if !mods.contains("static") {
            return Err(self.error(node, "expected static method"));
        }
        let (parameter, variable) = self.parameter(node)?;
        let returns = self.field(node, "returns")?;
        let result = if returns.kind() == "identifier" {
            qualify(ns, &self.id(returns)?)
        } else {
            self.primitive(returns)?.to_owned()
        };
        let method = MethodSymbol {
            path: self.relative_path,
            owner: owner.to_owned(),
            name: self.name(node)?,
            parameter,
            result,
            private: !mods.contains("public") && !mods.contains("internal"),
        };
        let body = self.field(node, "body")?;
        let [mut expr] = children(body)[..] else {
            return Err(self.error(body, "expected one return expression"));
        };
        if body.kind() == "block" {
            let [value] = children(expr)[..] else {
                return Err(self.error(expr, "expected one return expression"));
            };
            if expr.kind() != "return_statement" {
                return Err(self.error(expr, "expected return"));
            }
            expr = value;
        }
        let scalar = |arg| self.scalar(arg, parameter, variable.as_deref());
        let site = match expr.kind() {
            "invocation_expression" => {
                let arguments = self.field(expr, "arguments")?;
                let argument = match children(arguments).as_slice() {
                    [] => None,
                    [arg] if arg.kind() == "argument" && children(*arg).len() == 1 => {
                        if arg
                            .children(&mut arg.walk())
                            .any(|n| matches!(n.kind(), "in" | "out" | "ref"))
                        {
                            return Err(self.error(*arg, "argument modifier"));
                        }
                        Some(scalar(children(*arg)[0])?)
                    }
                    _ => return Err(self.error(arguments, "unsupported arguments")),
                };
                Some(self.site(
                    self.field(expr, "function")?,
                    variable.as_deref(),
                    Use::Invocation { argument },
                )?)
            }
            "cast_expression" => {
                let delegate = qualify(ns, &self.id(self.field(expr, "type")?)?);
                Some(self.site(
                    self.field(expr, "value")?,
                    variable.as_deref(),
                    Use::MethodGroup { delegate },
                )?)
            }
            "binary_expression"
                if self.text(self.field(expr, "operator")?) == ">"
                    && scalar(self.field(expr, "left")?)? == "int"
                    && scalar(self.field(expr, "right")?)? == "int"
                    && method.result == "bool" =>
            {
                None
            }
            _ if scalar(expr)? == method.result => None,
            _ => return Err(self.error(expr, "incompatible return type")),
        };
        Ok(Declaration {
            method,
            namespace: ns.to_owned(),
            site,
        })
    }

    fn scalar(
        self,
        node: Node<'_>,
        parameter: Option<&'static str>,
        variable: Option<&str>,
    ) -> Result<&'static str> {
        match node.kind() {
            "integer_literal" if self.text(node).parse::<i32>().is_ok() => Ok("int"),
            "boolean_literal" => Ok("bool"),
            "identifier" if variable == Some(self.id(node)?.as_str()) => {
                parameter.ok_or_else(|| self.error(node, "unbound parameter"))
            }
            _ => Err(self.error(node, "unsupported expression")),
        }
    }

    fn site(self, node: Node<'_>, variable: Option<&str>, usage: Use) -> Result<Site> {
        let (receiver, name) = match node.kind() {
            "member_access_expression"
                if node.children(&mut node.walk()).any(|n| n.kind() == ".") =>
            {
                let ty = self.id(self.field(node, "expression")?)?;
                (Some(ty), self.name(node)?)
            }
            "identifier" => (None, self.id(node)?),
            _ => return Err(self.error(node, "unsupported method reference")),
        };
        if variable == Some(receiver.as_ref().unwrap_or(&name).as_str()) {
            return Err(self.error(node, "shadowed reference"));
        }
        Ok(Site {
            offset: node.start_byte(),
            receiver,
            name,
            usage,
        })
    }
}
