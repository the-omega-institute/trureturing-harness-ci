//! Keep only declaration facts between files. Never retain a syntax tree
//! for the whole selection.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
use tree_sitter::{Node, Parser};

pub(super) fn children(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..node.named_child_count())
        .filter_map(move |i| node.named_child(i as _))
        .filter(|c| !matches!(c.kind(), "comment" | "documentation_comment"))
}

pub(super) fn token(node: Node<'_>, kind: &str) -> bool {
    node.children(&mut node.walk()).any(|n| n.kind() == kind)
}

pub(super) fn field<'t>(node: Node<'t>, key: &str) -> Result<Node<'t>, String> {
    node.child_by_field_name(key)
        .ok_or_else(|| format!("missing {key} on {}", node.kind()))
}

pub(super) fn id(s: Source<'_>, n: Node<'_>) -> Result<String, String> {
    // Decode escapes first. Identifier comparison ignores Unicode format
    // characters but retains combining marks and case.
    static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A[_\p{L}\p{Nl}][\p{L}\p{Nl}\p{Nd}\p{Pc}\p{Mn}\p{Mc}\p{Cf}]*\z")
            .expect("valid Unicode identifier pattern")
    });
    static FORMAT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\p{Cf}").expect("valid Unicode identifier pattern"));
    let invalid = || format!("unsupported identifier {}", s.text(n));
    let mut value = s.decoded_identifier(n).map_err(|_| invalid())?;
    if !IDENTIFIER.is_match(&value) {
        return Err(invalid());
    }
    if !value.is_ascii() {
        value = FORMAT.replace_all(&value, "").into_owned();
    }
    Ok(value)
}

pub(super) fn name(s: Source<'_>, n: Node<'_>) -> Result<Name, String> {
    let mut out = Name::default();
    match n.kind() {
        "identifier" | "predefined_type" | "generic_name" => {
            let part = if n.kind() == "generic_name" {
                let mut cs = children(n);
                let ident = id(s, cs.next().ok_or("missing generic type")?)?;
                let args = cs.next().ok_or("missing type arguments")?;
                let arguments: Vec<_> = children(args)
                    .map(|t| name(s, t))
                    .collect::<Result<_, _>>()?;
                let commas = args
                    .children(&mut args.walk())
                    .filter(|c| c.kind() == ",")
                    .count();
                if arguments.len() != commas + 1 {
                    return Err("open generic type".into());
                }
                Part { ident, arguments }
            } else {
                out.predefined = n.kind() == "predefined_type";
                let ident = if out.predefined {
                    s.text(n).into()
                } else {
                    id(s, n)?
                };
                Part {
                    ident,
                    arguments: Vec::new(),
                }
            };
            out.parts.push(part);
        }
        "qualified_name" => {
            out = name(s, field(n, "qualifier")?)?;
            let right = name(s, field(n, "name")?)?;
            out.parts.extend(right.parts);
        }
        "alias_qualified_name" => {
            out = name(s, field(n, "name")?)?;
            let alias = field(n, "alias")?;
            out.root = Some(if policy::global_root(s.text(alias).as_bytes()) {
                Root::Global
            } else {
                Root::Alias(id(s, alias)?)
            });
        }
        "array_type" => {
            out = name(s, field(n, "type")?)?;
            let rank = field(n, "rank")?;
            if children(rank).next().is_some() {
                return Err("nonliteral array rank".into());
            }
            out.ranks.push(
                1 + rank
                    .children(&mut rank.walk())
                    .filter(|n| n.kind() == ",")
                    .count(),
            );
        }
        _ => return Err(format!("unsupported signature type {}", s.text(n))),
    }
    Ok(out)
}

/// Only the selected identifier can supply the witness. In particular,
/// a receiver does not establish the identity of its invoked method.
pub(super) enum TypeUse {
    Field,
    Parameter,
    Construction(String),
    Pattern(String),
    Receiver(String),
}

pub(super) fn type_use(s: Source<'_>, n: Node<'_>) -> Result<(String, TypeUse), String> {
    let ident = |v: Node<'_>| {
        if v.kind() != "identifier" {
            return Err("expected a plain identifier".into());
        }
        recovery::check_identifier(s, v)?;
        id(s, v)
    };
    let parent = n.parent().ok_or("missing type context")?;
    let above = parent.parent().ok_or("missing declaration context")?;
    match parent.kind() {
        "variable_declaration"
            if field(parent, "type")? == n && above.kind() == "field_declaration" =>
        {
            Ok((ident(n)?, TypeUse::Field))
        }
        "nullable_type"
            if field(parent, "type")? == n
                && above.kind() == "parameter"
                && field(above, "type")? == parent =>
        {
            Ok((ident(n)?, TypeUse::Parameter))
        }
        "qualified_name"
            if field(parent, "name")? == n
                && above.kind() == "object_creation_expression"
                && field(above, "type")? == parent =>
        {
            Ok((
                ident(field(parent, "qualifier")?)?,
                TypeUse::Construction(ident(n)?),
            ))
        }
        "member_access_expression" if token(parent, ".") => {
            let head = field(parent, "expression")?;
            let member = field(parent, "name")?;
            let position = if head == n
                && (above.kind() == "invocation_expression" && field(above, "function")? == parent
                    || above.kind() == "switch_expression_arm"
                        && children(above).last() == Some(parent))
            {
                TypeUse::Receiver(ident(member)?)
            } else if member == n
                && above.kind() == "constant_pattern"
                && above
                    .parent()
                    .is_some_and(|arm| arm.kind() == "switch_expression_arm")
            {
                TypeUse::Pattern(ident(member)?)
            } else {
                return Err("unsupported member witness".into());
            };
            Ok((ident(head)?, position))
        }
        _ => Err("unsupported type witness position".into()),
    }
}

struct Input<'a, 's> {
    path: &'a str,
    source: Source<'s>,
    synthetic: bool,
    entries_only: bool,
}

impl<'a> Input<'a, '_> {
    fn site(&self, n: Node<'_>) -> Site<'a> {
        Site {
            path: self.path,
            byte: n.start_byte(),
        }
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

    // The grammar keeps modifiers inside inactive regions. Only interpret
    // complete literal guards within the modifier list. In particular an
    // alternative branch may have been swallowed by a single syntax node.
    fn active_modifiers(&self, n: Node<'_>, subject: &str) -> Result<Vec<&str>, String> {
        let mut active = Vec::new();
        let mut guards = Vec::new();
        // In a struct header the grammar emits an anonymous ref token.
        // Process it in order under the same guards as named modifiers.
        for item in n.children(&mut n.walk()).filter(|item| {
            (item.is_named() && !matches!(item.kind(), "comment" | "documentation_comment"))
                || (n.kind() == "struct_declaration" && item.kind() == "ref")
        }) {
            match item.kind() {
                "preproc_if" => {
                    let condition = field(item, "condition")?;
                    if condition.kind() != "boolean_literal" {
                        return Err(format!("nonliteral {subject} modifier condition"));
                    }
                    guards.push(self.source.text(condition) == "true");
                }
                "preproc_endif" => {
                    guards
                        .pop()
                        .ok_or_else(|| format!("unmatched {subject} modifier guard"))?;
                }
                "modifier" | "ref" => {
                    if policy::active_modifier(&guards) {
                        active.push(self.source.text(item));
                    }
                }
                kind if kind.starts_with("preproc_") || !guards.is_empty() => {
                    return Err(format!("unsupported conditional {subject} syntax ({kind})"));
                }
                _ => {}
            }
        }
        if !guards.is_empty() {
            return Err(format!("unmatched {subject} modifier guard"));
        }
        Ok(active)
    }

    fn parameter_prefix(&self, p: Node<'_>, first_ordinary: bool) -> Result<String, String> {
        let mut modes: Vec<_> = children(p)
            .filter(|n| n.kind() == "modifier")
            .map(|n| self.source.text(n))
            .collect();
        // A traditional receiver occupies the first parameter. Preserve
        // passing-mode tokens in order on either side of the keyword.
        let count = modes.iter().filter(|&&m| m == "this").count();
        if count != 0 {
            if !policy::entry_receiver(
                self.entries_only,
                first_ordinary,
                count,
                modes.contains(&"out"),
            ) {
                return Err("unsupported Main parameter modifier".into());
            }
            modes.retain(|&m| m != "this");
        }
        match modes.as_slice() {
            [] => Ok(String::new()),
            [mode @ ("ref" | "in")] => Ok(format!("{mode} ")),
            ["out"] if p.kind() == "parameter" => Ok("out ".into()),
            ["scoped", "ref" | "in"] | ["ref", "readonly"] | ["scoped", "ref", "readonly"]
                if self.entries_only =>
            {
                Ok(format!("{} ", modes.join(" ")))
            }
            _ => Err("unsupported Main parameter modifier".into()),
        }
    }

    fn parameter(&self, p: Node<'_>, first_ordinary: bool) -> Result<(String, Name), String> {
        let prefix = if self.entries_only || p.kind() == "parameter" {
            self.parameter_prefix(p, first_ordinary)?
        } else {
            String::new()
        };
        let ty = field(p, "type")?;
        // The grammar wraps a scoped value's type. A scoped reference
        // instead carries both tokens in the parameter modifier list.
        if policy::scoped_value(
            self.entries_only,
            ty.kind() == "scoped_type",
            !prefix.is_empty(),
        ) {
            return Ok(("scoped ".into(), name(self.source, field(ty, "type")?)?));
        }
        Ok((prefix, name(self.source, ty)?))
    }

    fn receiver(&self, n: Node<'_>) -> Result<Receiver, String> {
        let receiver = children(n)
            .find(|c| c.kind() == "receiver_parameter")
            .ok_or("missing extension receiver")?;
        let (prefix, ty) = self.parameter(receiver, false)?;
        if children(n).any(|c| c.kind() == "type_parameter_list") {
            return Err("generic extension receiver".into());
        }
        Ok(Receiver { prefix, ty })
    }

    fn method(
        &self,
        n: Node<'_>,
        scope: usize,
        owner: usize,
        interface: bool,
        extension: Option<usize>,
    ) -> Result<Option<Method<'a>>, String> {
        if children(n).any(|x| x.kind() == "explicit_interface_specifier")
            || id(self.source, field(n, "name")?)? != "Main"
        {
            return Ok(None);
        }
        let modifiers = self.active_modifiers(n, "Main")?;
        if !policy::collect_main(self.entries_only, modifiers.contains(&"static")) {
            return Ok(None);
        }
        if n.child_by_field_name("type_parameters").is_some() || modifiers.contains(&"partial") {
            return Err("generic or partial Main requires method normalization".into());
        }
        let parameters = children(field(n, "parameters")?)
            .enumerate()
            .map(|(position, p)| {
                if p.kind() != "parameter" {
                    return Err("unsupported Main parameter".into());
                }
                self.parameter(p, position == 0 && extension.is_none())
            })
            .collect::<Result<_, String>>()?;
        Ok(Some(Method {
            site: self.site(n),
            scope,
            owner,
            extension,
            is_static: modifiers.contains(&"static"),
            is_public: modifiers.contains(&"public")
                || (interface
                    && !modifiers
                        .iter()
                        .any(|m| matches!(*m, "private" | "protected" | "internal"))),
            result: name(self.source, field(n, "returns")?)?,
            parameters,
        }))
    }
}

impl<'a> Declarations<'a> {
    pub(super) fn parse(
        &mut self,
        parser: &mut Parser,
        path: &'a str,
        text: &str,
        synthetic: bool,
        census: bool,
    ) {
        let input = Input {
            path,
            source: Source {
                relative_path: path,
                text,
            },
            synthetic,
            entries_only: self.entry_plan.is_some(),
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
        if census {
            // A split declaration or alias can occupy an otherwise absent root
            // in another file. Only the first name of a namespace is a root.
            for item in children(root) {
                let Some(mut name) = item.child_by_field_name("name") else {
                    continue;
                };
                while let Some(first) = name.child_by_field_name("qualifier") {
                    name = first;
                }
                if let Err(detail) = recovery::check_identifier(input.source, name) {
                    self.error(input.site(name), detail);
                }
            }
        }
        let scope = self.scopes.len();
        self.scopes.push(Scope {
            source: scope,
            parent: Some(0),
            ..Default::default()
        });
        self.visit(&input, root, scope, None);
    }

    fn visit(&mut self, input: &Input<'a, '_>, body: Node<'_>, scope: usize, owner: Option<usize>) {
        let mut past_imports = false;
        for n in children(body) {
            if body.child_by_field_name("name") == Some(n) {
                continue;
            }
            if owner.is_none() && self.entry_plan.is_none() {
                if n.kind() == "using_directive" {
                    if past_imports {
                        self.misplaced.get_or_insert(input.site(n));
                    }
                    if let Some(file) = self.files.get_mut(input.path) {
                        file.directives.insert(n.start_byte(), scope);
                    }
                } else if !n.kind().starts_with("preproc_") {
                    past_imports = true;
                }
            }
            if self.entry_plan.is_none()
                && let Some(id) = owner
                && !n.kind().starts_with("preproc_")
                && let Err(detail) = self.record_member(input.path, input.source, id, scope, n)
            {
                self.error(input.site(n), detail);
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
                if let Some(plan) = &mut self.entry_plan
                    && policy::defer_import(input.synthetic, token(n, "global"))
                {
                    let local = input
                        .directive(scope, n)
                        .map_err(|detail| Diagnostic { site, detail });
                    plan.locals.entry(scope).or_default().push(local);
                    return Ok(());
                }
                let d = input.directive(scope, n)?;
                if d.global && self.scopes[scope].parent != Some(0) {
                    return Err("global using inside namespace".into());
                }
                self.directives.push(d);
            }
            "namespace_declaration" | "file_scoped_namespace_declaration" => {
                let ns = name(s, field(n, "name")?)?;
                if ns.root.is_some() || ns.parts.iter().any(|part| !part.arguments.is_empty()) {
                    return Err("unsupported namespace".into());
                }
                let prefix = qualify(
                    &self.scopes[scope].prefix,
                    &ns.parts
                        .iter()
                        .map(|part| part.ident.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                );
                self.namespace(site, &prefix);
                let child = self.scopes.len();
                self.scopes.push(Scope {
                    prefix,
                    source: self.scopes[scope].source,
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
                let modifiers = input.active_modifiers(n, "type")?;
                let partial = modifiers.iter().position(|&m| m == "partial");
                let file = modifiers.iter().rposition(|&m| m == "file");
                if !policy::supported_file_order(partial, file) {
                    return Err("unsupported file modifier after partial".into());
                }
                let file_scope = if file.is_some() {
                    if owner.is_some() {
                        return Err("nested file-local declaration".into());
                    }
                    Some(input.path)
                } else {
                    owner.and_then(|i| self.types[i].file_scope)
                };
                let simple = id(s, field(n, "name")?)?;
                let mut parameters = Vec::new();
                if let Some(list) = children(n).find(|c| c.kind() == "type_parameter_list") {
                    for t in children(list) {
                        let parameter = id(s, field(t, "name")?)?;
                        if parameters.contains(&parameter) {
                            return Err(format!("duplicate type parameter {parameter}"));
                        }
                        parameters.push(parameter);
                    }
                }
                let parent = owner.map_or_else(
                    || display_path(&self.scopes[scope].prefix),
                    |id| self.types[id].qualified_name.clone(),
                );
                let parameter_names = parameters.iter().map(|p| escaped(p)).collect::<Vec<_>>();
                let qualified_name =
                    qualify(&parent, &display(&escaped(&simple), &parameter_names));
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
                        partial: partial.is_some(),
                        file_scope,
                        members: Vec::new(),
                        has_bases: false,
                        ref_like: modifiers.contains(&"ref"),
                        parts: vec![site],
                    },
                )?;
                if let Some(plan) = &mut self.entry_plan {
                    plan.parts.entry(index).or_default().push(scope);
                } else if let Some(file) = self.files.get_mut(input.path) {
                    file.parts.insert(n.start_byte(), (scope, index));
                    if let Some(list) = children(n).find(|c| c.kind() == "parameter_list") {
                        let names = self
                            .primary
                            .entry(index)
                            .or_insert_with(|| Some(HashSet::new()));
                        match local_names(s, list) {
                            Ok(found) => {
                                if let Some(set) = names {
                                    set.extend(found);
                                }
                            }
                            Err(_) => *names = None,
                        }
                    }
                }
                if let Some(list) = children(n).find(|c| c.kind() == "base_list") {
                    self.types[index].has_bases = true;
                    for base in children(list) {
                        if let Some(plan) = &mut self.entry_plan {
                            plan.bases.entry(index).or_default().push(entries::Parent {
                                scope,
                                site: input.site(base),
                                name: name(s, base),
                            });
                        } else {
                            self.bases.entry(index).or_default().push(Base {
                                scope,
                                syntax: name(s, base).ok(),
                                name: id(s, base),
                            });
                        }
                    }
                }
                if let Some(outer) = owner {
                    let public = modifiers.contains(&"public");
                    let internal = modifiers.contains(&"internal");
                    let private = modifiers.contains(&"private");
                    if let Some(plan) = &mut self.entry_plan {
                        let access = plan.access.entry(index).or_default();
                        access.interface_owner = self.types[outer].kind == "interface_declaration";
                        access.parts = policy::add_access(
                            access.parts,
                            public,
                            internal,
                            modifiers.contains(&"protected"),
                            private,
                        );
                    } else if !public && (!internal || private) {
                        self.restricted.insert(index);
                    }
                }
                if let Some(body) = n.child_by_field_name("body") {
                    self.visit(input, body, scope, Some(index));
                }
            }
            "method_declaration" => {
                let owner = owner.ok_or("missing method owner")?;
                let interface = self.types[owner].kind == "interface_declaration";
                if let Some(method) = input.method(n, scope, owner, interface, None)? {
                    self.methods.push(method);
                }
            }
            "extension_declaration" => {
                let outer = owner.ok_or("extension without a container")?;
                let strict_receiver = (!input.entries_only)
                    .then(|| input.receiver(n))
                    .transpose()?;
                let first_method = self.methods.len();
                let group = self.receivers.len();
                let body = children(n)
                    .find(|c| c.kind() == "extension_body")
                    .ok_or("missing extension body")?;
                // Groupings are synthesized, never source type candidates.
                for member in children(body) {
                    match member.kind() {
                        "method_declaration" => {
                            match input.method(member, scope, outer, false, Some(group)) {
                                Ok(Some(method)) => self.methods.push(method),
                                Ok(None) => {}
                                Err(detail) => self.error(input.site(member), detail),
                            }
                        }
                        "property_declaration" | "operator_declaration" => {}
                        kind => self.error(
                            input.site(member),
                            format!("unsupported extension member ({kind})"),
                        ),
                    }
                }
                if let Some(ty) = strict_receiver {
                    self.receivers.push((site, scope, outer, ty));
                } else if self.methods.len() != first_method {
                    let receiver = input.receiver(n);
                    if receiver.is_err() {
                        self.methods.truncate(first_method);
                    }
                    self.receivers.push((site, scope, outer, receiver?));
                }
            }
            "global_statement" => {
                self.globals.push(site);
                if let Some(plan) = &mut self.entry_plan {
                    plan.statements.push(scope);
                }
            }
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

/// Keep value declarations separate from type lookup. A possible local
/// shadow anywhere in this file makes the expression query conservative.
/// A parameter list is also scanned separately for cross-part shadows.
pub(super) fn local_names(s: Source<'_>, root: Node<'_>) -> Result<HashSet<String>, String> {
    let mut names = HashSet::new();
    let mut cursor = root.walk();
    loop {
        let n = cursor.node();
        match n.kind() {
            "implicit_parameter" => {
                // This token is not an identifier node in the C# grammar.
                let raw = s.text(n).trim_start_matches('@');
                if !raw.is_ascii() || raw.contains('\\') {
                    return Err("unsupported implicit lambda parameter".into());
                }
                names.insert(raw.to_owned());
            }
            "foreach_statement" | "query_expression" | "parenthesized_variable_designation" => {
                // Some range and deconstruction variables do not have a
                // dedicated name field. Treat each direct identifier as local.
                for label in children(n).filter(|c| c.kind() == "identifier") {
                    names.insert(id(s, label)?);
                }
            }
            "parameter"
            | "parameter_list"
            | "bracketed_parameter_list"
            | "variable_declarator"
            | "local_function_statement"
            | "catch_declaration"
            | "declaration_expression"
            | "declaration_pattern"
            | "list_pattern"
            | "var_pattern"
            | "recursive_pattern"
            | "from_clause"
            | "join_clause"
            | "join_into_clause"
            | "let_clause"
            | "receiver_parameter" => {
                if let Some(label) = n.child_by_field_name("name") {
                    names.insert(id(s, label)?);
                }
            }
            "accessor_declaration" => {
                names.insert("value".into());
            }
            "preproc_if" | "preproc_define" | "preproc_undef" => {
                return Err("conditional local scope".into());
            }
            _ => {}
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(names);
            }
        }
    }
}

fn is_receiver(n: Node<'_>) -> bool {
    n.parent().is_some_and(|p| {
        p.kind() == "member_access_expression"
            && token(p, ".")
            && p.child_by_field_name("expression") == Some(n)
    })
}

/// In an expression a dotted chain can cross from namespaces into values.
/// Only namespace prefixes are eligible for the type-only lookup below.
pub(super) fn receiver_name(
    s: Source<'_>,
    mut n: Node<'_>,
    property_expression: bool,
) -> Result<Name, String> {
    let mut tail = Vec::new();
    while n.kind() == "member_access_expression" {
        if !token(n, ".") {
            return Err("unsupported qualifier operator".into());
        }
        let part = field(n, "name")?;
        if part.kind() != "identifier" {
            return Err("unsupported qualified type arguments".into());
        }
        tail.push(Part {
            ident: id(s, part)?,
            arguments: vec![],
        });
        n = field(n, "expression")?;
    }
    if !matches!(n.kind(), "identifier" | "alias_qualified_name") {
        return Err("unsupported receiver expression".into());
    }
    // Check the raw head before identifier decoding. An escaped identifier
    // or the alias in field::Api does not name a property backing field.
    if policy::backing_field(property_expression, s.text(n).as_bytes()) {
        return Err("unsupported property backing field receiver".into());
    }
    let mut out = name(s, n)?;
    out.parts.extend(tail.into_iter().rev());
    Ok(out)
}

pub(super) enum Use<'t> {
    Declaration,
    Import(Node<'t>, usize),
    Type(Node<'t>),

    Receiver(Node<'t>),
    Method(Node<'t>),
}

/// Classify the requested segment, not the last name of the entire chain.
/// For N.Box<A>.Item the three type queries keep distinct syntax extents.
pub(super) fn use_kind(n: Node<'_>) -> Result<Use<'_>, String> {
    if !matches!(n.kind(), "identifier" | "generic_name") {
        return Err(format!("unsupported simple name ({})", n.kind()));
    }
    let parent = n.parent().ok_or("missing name context")?;
    let named = parent.child_by_field_name("name") == Some(n);
    if named
        && matches!(
            parent.kind(),
            "class_declaration"
                | "struct_declaration"
                | "interface_declaration"
                | "enum_declaration"
                | "record_declaration"
                | "delegate_declaration"
                | "method_declaration"
                | "property_declaration"
                | "constructor_declaration"
                | "local_function_statement"
                | "parameter"
                | "type_parameter"
                | "variable_declarator"
                | "using_directive"
                | "event_declaration"
                | "enum_member_declaration"
                | "tuple_element"
        )
    {
        return Ok(Use::Declaration);
    }
    if parent.kind() == "member_access_expression" {
        if !token(parent, ".") {
            return Err("unsupported member access operator".into());
        }
        if parent.child_by_field_name("expression") == Some(n) {
            return Ok(Use::Receiver(n));
        }
        if named
            && let Some(call) = parent.parent()
            && call.kind() == "invocation_expression"
            && call.child_by_field_name("function") == Some(parent)
        {
            return Ok(Use::Method(call));
        }
        if named && is_receiver(parent) {
            return Ok(Use::Receiver(parent));
        }
        return Err("unbound member name".into());
    }
    let segment = if named && matches!(parent.kind(), "qualified_name" | "alias_qualified_name") {
        parent
    } else {
        n
    };
    if segment.kind() == "alias_qualified_name" && is_receiver(segment) {
        return Ok(Use::Receiver(segment));
    }
    let mut current = segment;
    while let Some(p) = current.parent() {
        match p.kind() {
            "qualified_name" if p.child_by_field_name("qualifier") == Some(current) => {}
            "namespace_declaration" | "file_scoped_namespace_declaration"
                if p.child_by_field_name("name") == Some(current) =>
            {
                return Ok(Use::Declaration);
            }
            // The census consumes a static or alias directive's terminal
            // symbol from imports. Other segments need their own lookups.
            "using_directive"
                if segment != current
                    || (p.child_by_field_name("name").is_none() && !token(p, "static")) =>
            {
                return Ok(Use::Import(segment, p.start_byte()));
            }
            "base_list" => return Ok(Use::Type(segment)),
            "type_argument_list" => return Ok(Use::Type(segment)),
            "array_type" | "nullable_type" | "pointer_type" | "ref_type" | "scoped_type"
                if p.child_by_field_name("type") == Some(current) => {}
            _ if p.child_by_field_name("type") == Some(current)
                || p.child_by_field_name("returns") == Some(current) =>
            {
                return Ok(Use::Type(segment));
            }
            _ => break,
        }
        current = p;
    }
    Err(format!("unbound name in {}", parent.kind()))
}
