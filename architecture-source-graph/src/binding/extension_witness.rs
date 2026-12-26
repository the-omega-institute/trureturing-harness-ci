//! Positive extension witnesses for the production reference assertion.
//! Bind the caller's syntax, then apply the existing single-tier lookup.
//! A failed query is never evidence that a type has no production uses.
use super::parse::{children, field, id, name, token};
use super::*;
use crate::policy::extension_witness as decide;
use tree_sitter::Node;

/// Relations from the same authenticated selection as the declaration graph.
/// Each true bit requires the actual public, unambiguous framework contract.
/// No site, source type, inferred argument or owner is supplied by the caller.
#[derive(Debug, Default, Clone, Copy)]
pub struct ExtensionFacts {
    /// System.StringComparison.Ordinal is a public enum constant.
    pub string_comparison_ordinal: bool,
    /// The complete public String.StartsWith overload family has only the
    /// standard string/char forms. No two-argument form accepts string[].
    pub string_starts_with: bool,
    /// ImmutableArray<T> can box to IEnumerable<T>, preserving T.
    pub immutable_enumerable: bool,
    /// HashSet<T> has an implicit reference conversion to IReadOnlySet<T>.
    pub hash_set_read_only: bool,
    /// StringComparer.Ordinal has the string equality comparer contract.
    pub string_comparer_ordinal: bool,
    /// Enumerable.Select(IEnumerable<T>, Func<T,U>) returns IEnumerable<U>.
    pub enumerable_select: bool,
    /// ImmutableArrayExtensions.Select(ImmutableArray<T>, Func<T,U>) returns IEnumerable<U>.
    pub immutable_select: bool,
    /// ImmutableArray.ToImmutableArray(IEnumerable<T>) returns ImmutableArray<T>.
    pub to_immutable_array: bool,
    /// Enumerable.ToHashSet(IEnumerable<T>, IEqualityComparer<T>) returns HashSet<T>.
    pub to_hash_set: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionOwner {
    Reduced(u64),
    Extension(u64),
    /// Synthesized ID. Resolve its outer type and exclude internal calls
    /// using the caller's entire lexical chain before crediting a use.
    Group(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtensionWitness<'a> {
    pub method: Site<'a>,
    pub owner: ExtensionOwner,
}

const STRING: &str = "System.String";
const COMPARISON: &str = "System.StringComparison";
const ENUMERABLE: &str = "System.Collections.Generic.IEnumerable`1";
const ARRAY: &str = "System.Collections.Immutable.ImmutableArray`1";
const SET: &str = "System.Collections.Generic.HashSet`1";
const READ_ONLY: &str = "System.Collections.Generic.IReadOnlySet`1";

type ResultOf<T> = Result<T, String>;

fn require(ok: bool, reason: &str) -> ResultOf<()> {
    if ok { Ok(()) } else { Err(reason.into()) }
}

fn metadata(key: &str) -> Target {
    Target::Metadata(key.into())
}

fn applied(key: &str, element: Target) -> Target {
    Target::Constructed {
        definition: Box::new(metadata(key)),
        containing: None,
        arguments: vec![element],
    }
}

fn element<'b>(target: &'b Target, key: &str) -> Option<&'b Target> {
    if let Target::Constructed {
        definition,
        containing: None,
        arguments,
    } = target
        && matches!(definition.as_ref(), Target::Metadata(t) if t == key)
        && let [arg] = arguments.as_slice()
    {
        Some(arg)
    } else {
        None
    }
}

fn member<'t>(s: Source<'_>, n: Node<'t>) -> ResultOf<(Node<'t>, String)> {
    let label = field(n, "name")?;
    require(
        n.kind() == "member_access_expression" && token(n, ".") && label.kind() == "identifier",
        "expected ordinary member access",
    )?;
    Ok((field(n, "expression")?, id(s, label)?))
}

fn args(n: Node<'_>) -> ResultOf<Vec<Node<'_>>> {
    children(field(n, "arguments")?)
        .map(|a| {
            require(
                a.kind() == "argument" && !token(a, "ref") && !token(a, "in"),
                "unsupported argument mode",
            )?;
            Ok(a)
        })
        .collect()
}

fn expr(a: Node<'_>) -> ResultOf<Node<'_>> {
    require(
        a.child_by_field_name("name").is_none() && !token(a, "out"),
        "expected positional value",
    )?;
    children(a).next().ok_or("missing argument".into())
}

fn literal(s: Source<'_>, n: Node<'_>) -> bool {
    matches!(
        n.kind(),
        "string_literal" | "verbatim_string_literal" | "raw_string_literal"
    ) && !s.text(n).to_ascii_lowercase().ends_with("u8")
}

// Modifier nodes can survive in inactive branches. Accept only complete
// literal guards around modifiers, never a conditional signature or an
// unevaluated branch. An unknown list cannot stand for an empty list.
fn modifiers<'a>(s: Source<'a>, n: Node<'_>) -> ResultOf<Vec<&'a str>> {
    let mut active = Vec::new();
    let mut guards = Vec::new();
    for item in children(n) {
        match item.kind() {
            "preproc_if" => {
                let condition = field(item, "condition")?;
                require(
                    condition.kind() == "boolean_literal" && children(item).count() == 1,
                    "unsupported modifier condition",
                )?;
                guards.push(s.text(condition) == "true");
            }
            "preproc_endif" => {
                guards.pop().ok_or("unmatched modifier guard")?;
            }
            "modifier" => {
                if policy::active_modifier(&guards) {
                    active.push(s.text(item));
                }
            }
            kind if kind.starts_with("preproc_") || !guards.is_empty() => {
                return Err("unsupported conditional signature".into());
            }
            _ => {}
        }
    }
    require(guards.is_empty(), "unterminated modifier guard")?;
    Ok(active)
}

fn public_static(s: Source<'_>, n: Node<'_>) -> ResultOf<bool> {
    let mods = modifiers(s, n)?;
    Ok(mods.contains(&"static")
        && (mods.contains(&"public") || mods.contains(&"internal"))
        && mods
            .iter()
            .all(|m| matches!(*m, "public" | "internal" | "static"))
        && !children(n).any(|c| {
            matches!(
                c.kind(),
                "attribute_list" | "type_parameter_list" | "explicit_interface_specifier"
            )
        }))
}

impl<'a> Declarations<'a> {
    /// Query an invocation in this compilation's original source tree.
    /// Only the innermost namespace's complete source tier is supported.
    /// An error leaves the call unclassified, including on ordinary dispatch.
    pub fn extension_witness(
        &self,
        source: Source<'_>,
        node: Node<'_>,
    ) -> ResultOf<ExtensionWitness<'a>> {
        require(
            node.kind() == "invocation_expression"
                && source.text.get(node.byte_range()).is_some()
                && self.misplaced.is_none()
                && self
                    .files
                    .get(source.relative_path)
                    .is_some_and(|f| std::ptr::eq(f.text, source.text) || f.text == source.text),
            "expected invocation in original source",
        )?;
        let (receiver, method) = member(source, field(node, "function")?)?;
        require(
            receiver.kind() == "identifier",
            "unsupported extension qualifier",
        )?;
        let arguments = args(node)?;
        let classic = method == "StartsWith";
        if classic {
            let array = match arguments.as_slice() {
                [a, _] | [_, a, _] => expr(*a)?,
                _ => return Err("unsupported string call".into()),
            };
            require(
                array.kind() == "implicit_array_creation_expression",
                "not an array argument",
            )?;
        } else {
            require(
                self.extensions
                    .iter()
                    .any(|g| matches!(g.receiver, Target::Source(_)))
                    && arguments.iter().all(|a| {
                        a.child_by_field_name("name").is_none()
                            && children(*a)
                                .next()
                                .is_some_and(|v| v.kind() == "identifier")
                    }),
                "unsupported static arguments",
            )?;
        }
        let ctx = Context::at(self, source, node)?;
        if classic {
            ctx.classic(receiver, &arguments)
        } else {
            ctx.group(receiver, &method, &arguments)
        }
    }

    // Query only the selected declaration's tree. Bind its types in its own
    // part's import scope, even when the caller lives in a different file.
    fn inspect<T>(
        &self,
        site: Site<'a>,
        f: impl FnOnce(Source<'a>, Node<'_>, usize, usize) -> ResultOf<T>,
    ) -> ResultOf<T> {
        let file = self
            .files
            .get(site.path)
            .ok_or("missing declaration file")?;
        let source = Source {
            relative_path: site.path,
            text: file.text,
        };
        let tree = syntax::parser()
            .map_err(|e| e.message)?
            .parse(source.text, None)
            .ok_or("parser stopped")?;
        let root = tree.root_node();
        require(!root.has_error(), "invalid declaration file")?;
        let mut n = root
            .named_descendant_for_byte_range(site.byte, site.byte + 1)
            .ok_or("missing declaration")?;
        while let Some(parent) = n.parent() {
            if parent.start_byte() != site.byte || parent.kind() == "compilation_unit" {
                break;
            }
            n = parent;
        }
        let mut parent = n;
        loop {
            if let Some(&(scope, owner)) = file.parts.get(&parent.start_byte()) {
                return f(source, n, scope, owner);
            }
            parent = parent.parent().ok_or("missing declaration scope")?;
        }
    }

    fn declared(&self, s: Source<'_>, n: Node<'_>, scope: usize, owner: usize) -> ResultOf<Target> {
        let ty = if n.kind() == "nullable_type" {
            field(n, "type")?
        } else {
            n
        };
        let ty = self.ty(&name(s, ty)?, scope, Some(owner), false)?.target;
        if n.kind() == "nullable_type" {
            require(
                matches!(ty,Target::Source(i) if self.types[i as usize].kind=="class_declaration")
                    || ty == metadata(STRING),
                "unsupported nullable value type",
            )?;
        }
        Ok(ty)
    }
}

struct Context<'g, 'a, 't> {
    graph: &'g Declarations<'a>,
    source: Source<'t>,
    method: Node<'t>,
    scope: usize,
    owner: usize,
}

impl<'g, 'a, 't> Context<'g, 'a, 't> {
    fn at(graph: &'g Declarations<'a>, source: Source<'t>, call: Node<'t>) -> ResultOf<Self> {
        let mut root = call;
        let mut method = None;
        let mut part = None;
        while let Some(parent) = root.parent() {
            root = parent;
            match root.kind() {
                "method_declaration" if method.is_none() => method = Some(root),
                "class_declaration" | "record_declaration" | "struct_declaration"
                    if part.is_none() =>
                {
                    part = graph.files[source.relative_path]
                        .parts
                        .get(&root.start_byte())
                        .copied();
                }
                "local_function_statement"
                | "lambda_expression"
                | "anonymous_method_expression"
                | "extension_declaration" => return Err("unsupported call scope".into()),
                k if k.starts_with("preproc_") => return Err("conditional call scope".into()),
                _ => {}
            }
        }
        let method = method.ok_or("missing method")?;
        let (scope, owner) = part.ok_or("missing caller")?;
        require(
            !root.has_error()
                && root.end_byte() == source.text.len()
                && !children(method).any(|n| n.kind() == "type_parameter_list"),
            "invalid or generic call scope",
        )?;
        Ok(Self {
            graph,
            source,
            method,
            scope,
            owner,
        })
    }

    fn namespace(&self, t: &Definition<'_>) -> bool {
        t.enclosing.is_none()
            && t.file_scope.is_none_or(|p| p == self.source.relative_path)
            && self.graph.keys[t.id as usize]
                .rsplit_once('.')
                .map_or("", |(ns, _)| ns)
                == self.graph.scopes[self.scope].prefix
    }

    fn parameter(&self, n: Node<'_>, out: bool) -> ResultOf<Target> {
        let key = id(self.source, n)?;
        let mut found = None;
        for p in children(field(self.method, "parameters")?) {
            if id(self.source, field(p, "name")?)? == key {
                require(
                    found.is_none()
                        && modifiers(self.source, p)? == if out { vec!["out"] } else { vec![] },
                    "unsupported parameter mode",
                )?;
                found = Some(self.graph.declared(
                    self.source,
                    field(p, "type")?,
                    self.scope,
                    self.owner,
                )?);
            }
        }
        found.ok_or_else(|| format!("no parameter {key}"))
    }

    fn qualifier(&self, n: Node<'_>) -> ResultOf<Target> {
        match self.graph.simple_name(self.source, n)? {
            NameBinding::Type(t) | NameBinding::Alias(t) => Ok(t),
            _ => Err("unbound type qualifier".into()),
        }
    }

    fn ordinal(&self, n: Node<'_>, kind: &str) -> ResultOf<bool> {
        let (r, k) = member(self.source, n)?;
        Ok(k == "Ordinal" && r.kind() == "identifier" && self.qualifier(r)? == metadata(kind))
    }

    fn classic(&self, r: Node<'_>, arguments: &[Node<'_>]) -> ResultOf<ExtensionWitness<'a>> {
        let d = self.graph;
        let s = self.source;
        let (direct, value, array, cmp) = match arguments {
            [a, c] => (None, r, expr(*a)?, expr(*c)?),
            [v, a, c] => {
                let Target::Source(i) = self.qualifier(r)? else {
                    return Err("expected extension class".into());
                };
                (Some(i), expr(*v)?, expr(*a)?, expr(*c)?)
            }
            _ => return Err("expected string arguments".into()),
        };
        require(
            value.kind() == "identifier" && self.parameter(value, false)? == metadata(STRING),
            "expected string parameter",
        )?;
        let init = children(array).next().ok_or("empty array")?;
        let array = init.kind() == "initializer_expression"
            && !token(array, ",")
            && children(init).next().is_some()
            && children(init).all(|v| literal(s, v));
        let cmp = d.extension_facts.string_comparison_ordinal && self.ordinal(cmp, COMPARISON)?;
        // In a reduced call the first tier consists of all accessible
        // extension containers in the current namespace. A direct call
        // selects a particular source class through ordinary type lookup.
        let mut sites = Vec::new();
        for t in d
            .types
            .iter()
            .filter(|t| self.namespace(t) && direct.is_none_or(|i| t.id == i))
        {
            for m in &t.members {
                if m.kind == "extension_declaration" {
                    return Err("competing extension block".into());
                }
                if m.name == "StartsWith" {
                    sites.push((t, m));
                }
            }
        }
        let &(t, m) = sites.first().ok_or("missing extension method")?;
        self.container(t)?;
        require(m.kind == "method_declaration", "expected extension method")?;
        let signature = d.inspect(m.site, |src, n, scope, owner| {
            if !public_static(src, n)? || owner as u64 != t.id {
                return Ok(false);
            }
            let list = field(n, "parameters")?;
            let mut params = Vec::new();
            for p in children(list) {
                let modes = modifiers(src, p)?;
                if p.kind() != "parameter"
                    || token(p, "=")
                    || children(p).any(|c| c.kind() == "attribute_list")
                    || (if params.is_empty() {
                        modes != ["this"]
                    } else {
                        !modes.is_empty()
                    })
                {
                    return Ok(false);
                }
                params.push(d.declared(src, field(p, "type")?, scope, owner)?);
            }
            Ok(params
                == [
                    metadata(STRING),
                    applied(ENUMERABLE, metadata(STRING)),
                    metadata(COMPARISON),
                ])
        })?;
        require(
            decide::classic(
                direct.is_some(),
                d.extension_facts.string_starts_with,
                array,
                cmp,
                sites.len(),
                signature,
            ),
            "no unique proven string extension",
        )?;
        Ok(ExtensionWitness {
            method: m.site,
            owner: if direct.is_some() {
                ExtensionOwner::Extension(t.id)
            } else {
                ExtensionOwner::Reduced(t.id)
            },
        })
    }

    fn container(&self, t: &Definition<'a>) -> ResultOf<()> {
        require(
            t.kind == "class_declaration"
                && t.parameters.is_empty()
                && t.parts.len() == 1
                && !t.has_bases
                && t.enclosing.is_none(),
            "unsupported container",
        )?;
        self.graph.inspect(t.parts[0], |s, n, _, _| {
            let mods = modifiers(s, n)?;
            require(
                mods.contains(&"static")
                    && mods
                        .iter()
                        .all(|m| matches!(*m, "static" | "public" | "internal" | "file")),
                "expected static container",
            )
        })
    }

    fn group(
        &self,
        r: Node<'_>,
        method: &str,
        args: &[Node<'_>],
    ) -> ResultOf<ExtensionWitness<'a>> {
        let d = self.graph;
        let s = self.source;
        let Target::Source(index) = self.qualifier(r)? else {
            return Err("expected source qualifier".into());
        };
        let receiver = &d.types[index as usize];
        require(
            d.extensions.iter().any(|g| {
                g.receiver == Target::Source(index)
                    && self.namespace(&d.types[g.container as usize])
            }),
            "no local extension receiver",
        )?;
        require(
            receiver.enclosing.is_none()
                && receiver.parts.len() == 1
                && receiver.parameters.is_empty()
                && matches!(
                    receiver.kind.as_str(),
                    "class_declaration" | "record_declaration"
                )
                && !matches!(
                    method,
                    "Equals"
                        | "ReferenceEquals"
                        | "ToString"
                        | "GetType"
                        | "GetHashCode"
                        | "Deconstruct"
                        | "PrintMembers"
                        | "Finalize"
                        | "MemberwiseClone"
                ),
            "unsupported receiver",
        )?;
        let mut containers = Vec::new();
        for g in &d.extensions {
            let t = &d.types[g.container as usize];
            if !self.namespace(t) {
                continue;
            }
            // Exclude competing local tiers that require nonidentity
            // receiver lookup or unsupported instance extension members.
            if g.receiver != Target::Source(index) {
                d.inspect(g.site, |src, n, _, _| {
                    let body = children(n)
                        .find(|c| c.kind() == "extension_body")
                        .ok_or("missing block")?;
                    for member in children(body) {
                        if let Some(label) = member.child_by_field_name("name") {
                            require(id(src, label)? != method, "competing receiver")?;
                        }
                    }
                    Ok(())
                })?;
            } else if !containers.contains(&g.container) {
                self.container(t)?;
                containers.push(g.container);
            }
        }
        require(
            decide::group(
                receiver.has_bases,
                receiver.members.iter().any(|m| m.name == method),
                d.primary
                    .get(&(index as usize))
                    .is_some_and(|ps| ps.as_ref().is_none_or(|p| p.contains(method))),
                containers.len(),
            ),
            "ordinary lookup not clear or no local group",
        )?;
        let locals = self.locals(r)?;
        // The static tier receives closed conversions only. In particular,
        // a source type with a framework spelling never inherits these facts.
        let mut values = Vec::new();
        for a in args {
            let n = children(*a).next().ok_or("missing argument")?;
            let key = id(s, n)?;
            let out = token(*a, "out");
            let ty = if let Some(ty) = locals.get(&key) {
                require(!out, "unsupported local argument mode")?;
                ty.clone()
            } else {
                self.parameter(n, out)?
            };
            let facts = d.extension_facts;
            let projection = decide::project(
                element(&ty, ARRAY).is_some(),
                element(&ty, SET).is_some(),
                facts.immutable_enumerable,
                facts.hash_set_read_only,
                out,
            );
            let interfaces = match projection {
                Some(true) => vec![applied(
                    ENUMERABLE,
                    element(&ty, ARRAY).ok_or("array type")?.clone(),
                )],
                Some(false) => vec![applied(
                    READ_ONLY,
                    element(&ty, SET).ok_or("set type")?.clone(),
                )],
                None => vec![],
            };
            values.push((ty, interfaces, out));
        }
        let supplied = values
            .iter()
            .map(|(ty, ifaces, out)| {
                if *out {
                    Argument::Out(ty)
                } else {
                    Argument::MetadataValue {
                        ty,
                        implicit_interfaces: ifaces,
                    }
                }
            })
            .collect::<Vec<_>>();
        match d.static_extension_call(
            s.relative_path,
            &containers,
            &Target::Source(index),
            method,
            &supplied,
        )? {
            ExtensionBinding::Bound(hit) => Ok(ExtensionWitness {
                method: hit.site,
                owner: ExtensionOwner::Group(hit.group),
            }),
            ExtensionBinding::Ambiguous(_) => Err("ambiguous extension group".into()),
        }
    }

    // Limit inference to straight-line local declarations before the call.
    // Nested blocks and unsupported declarations cannot silently fall back
    // to an identically spelled parameter.
    fn locals(&self, receiver: Node<'_>) -> ResultOf<HashMap<String, Target>> {
        let s = self.source;
        let body = field(self.method, "body")?;
        let mut locals = HashMap::new();
        if body.kind() == "arrow_expression_clause" {
            return Ok(locals);
        }
        require(body.kind() == "block", "unsupported call body")?;
        for stmt in children(body) {
            if stmt.end_byte() > receiver.start_byte() {
                require(
                    matches!(
                        stmt.kind(),
                        "local_declaration_statement" | "return_statement" | "expression_statement"
                    ),
                    "unsupported nested statement",
                )?;
                return Ok(locals);
            }
            if stmt.kind() == "expression_statement" && parse::local_names(s, stmt)?.is_empty() {
                continue;
            }
            require(
                stmt.kind() == "local_declaration_statement",
                "unsupported statement",
            )?;
            let decl = children(stmt)
                .next()
                .ok_or("missing variable declaration")?;
            let nodes = children(decl).collect::<Vec<_>>();
            let [ty, var] = nodes.as_slice() else {
                return Err("unsupported local declaration".into());
            };
            require(
                ty.kind() == "implicit_type" && var.kind() == "variable_declarator",
                "not a simple var declaration",
            )?;
            let key = id(s, field(*var, "name")?)?;
            let init = children(*var).nth(1).ok_or("missing initializer")?;
            if locals.is_empty() {
                self.linq_scope()?;
            }
            let target = self.initializer(init, &locals)?;
            require(locals.insert(key, target).is_none(), "duplicate local")?;
        }
        Err("missing call statement".into())
    }

    fn source_type(&self, t: &Target) -> ResultOf<&Definition<'a>> {
        let Target::Source(i) = t else {
            return Err("expected source type".into());
        };
        let def = &self.graph.types[*i as usize];
        require(
            def.parts.len() == 1
                && def.enclosing.is_none()
                && def.parameters.is_empty()
                && !def.has_bases
                && matches!(
                    def.kind.as_str(),
                    "class_declaration" | "record_declaration"
                ),
            "unsupported source member scope",
        )?;
        Ok(def)
    }

    fn property(&self, t: &Target, key: &str) -> ResultOf<Target> {
        let def = self.source_type(t)?;
        let mut members = def.members.iter().filter(|m| m.name == key);
        if let Some(m) = members.next() {
            require(
                members.next().is_none() && m.kind == "property_declaration",
                "expected unique property",
            )?;
            return self.graph.inspect(m.site, |s, n, scope, owner| {
                let mods = modifiers(s, n)?;
                require(
                    mods == ["public"]
                        && (children(n).any(|a| a.kind() == "arrow_expression_clause")
                            || children(n)
                                .filter(|a| a.kind() == "accessor_list")
                                .any(|a| {
                                    children(a).any(|c| {
                                        token(c, "get")
                                            && modifiers(s, c).is_ok_and(|m| m.is_empty())
                                    })
                                })),
                    "expected public getter",
                )?;
                self.graph.declared(s, field(n, "type")?, scope, owner)
            });
        }
        require(def.kind == "record_declaration", "missing property")?;
        self.graph.inspect(def.parts[0], |s, n, scope, owner| {
            let mut found = None;
            for p in children(record_parameters(n)?) {
                if id(s, field(p, "name")?)? == key {
                    require(found.is_none(), "duplicate primary parameter")?;
                    found = Some(self.graph.declared(s, field(p, "type")?, scope, owner)?);
                }
            }
            found.ok_or("no matching positional property".into())
        })
    }

    // Read a property chain rooted in the actual parameter, local or
    // single lambda parameter. No name-only lookup across source types.
    fn value(
        &self,
        n: Node<'_>,
        locals: &HashMap<String, Target>,
        lambda: Option<(&str, &Target)>,
    ) -> ResultOf<Target> {
        let mut cur = n;
        let mut keys = Vec::new();
        while cur.kind() == "member_access_expression" {
            let (r, key) = member(self.source, cur)?;
            keys.push(key);
            cur = r;
        }
        if literal(self.source, cur) && keys.is_empty() {
            return Ok(metadata(STRING));
        }
        require(cur.kind() == "identifier", "unsupported value")?;
        let head = id(self.source, cur)?;
        let mut t = if let Some((param, ty)) = lambda {
            require(head == param, "unsupported lambda capture")?;
            ty.clone()
        } else if let Some(ty) = locals.get(&head) {
            ty.clone()
        } else {
            self.parameter(cur, false)?
        };
        for key in keys.iter().rev() {
            t = self.property(&t, key)?;
        }
        Ok(t)
    }

    fn projection(
        &self,
        n: Node<'_>,
        locals: &HashMap<String, Target>,
        item: &Target,
    ) -> ResultOf<Target> {
        let s = self.source;
        require(
            n.kind() == "lambda_expression" && modifiers(s, n)?.iter().all(|m| *m == "static"),
            "unsupported selector",
        )?;
        let p = field(n, "parameters")?;
        require(
            p.kind() == "implicit_parameter",
            "expected one implicit lambda parameter",
        )?;
        let param = s.text(p).trim_start_matches('@');
        require(
            param.is_ascii() && !param.contains('\\'),
            "unsupported lambda parameter",
        )?;
        let body = field(n, "body")?;
        let value = |v| self.value(v, locals, Some((param, item)));
        if body.kind() != "object_creation_expression" {
            return value(body);
        }
        let ty = self
            .graph
            .declared(s, field(body, "type")?, self.scope, self.owner)?;
        let def = self.source_type(&ty)?;
        require(
            def.kind == "record_declaration"
                && !def
                    .members
                    .iter()
                    .any(|m| m.kind == "constructor_declaration")
                && !children(body).any(|v| v.kind() == "initializer_expression"),
            "unsupported constructor",
        )?;
        let fields = args(body)?
            .into_iter()
            .map(|a| value(expr(a)?))
            .collect::<ResultOf<Vec<_>>>()?;
        self.graph.inspect(def.parts[0], |src, n, scope, owner| {
            let ps = children(record_parameters(n)?)
                .map(|p| self.graph.declared(src, field(p, "type")?, scope, owner))
                .collect::<ResultOf<Vec<_>>>()?;
            require(ps == fields, "record constructor mismatch")
        })?;
        Ok(ty)
    }

    fn select(&self, n: Node<'_>, locals: &HashMap<String, Target>) -> ResultOf<Target> {
        let (r, key) = member(self.source, field(n, "function")?)?;
        require(
            key == "Select" && n.kind() == "invocation_expression",
            "expected projection",
        )?;
        let values = args(n)?;
        let [a] = values.as_slice() else {
            return Err("expected unary selector".into());
        };
        let ty = self.value(r, locals, None)?;
        let f = self.graph.extension_facts;
        let item = if let Some(t) = element(&ty, ARRAY) {
            require(
                f.immutable_select
                    && self
                        .graph
                        .references
                        .contains_key("System.Linq.ImmutableArrayExtensions"),
                "missing immutable Select",
            )?;
            t
        } else {
            require(
                f.enumerable_select && self.graph.references.contains_key("System.Linq.Enumerable"),
                "missing enumerable Select",
            )?;
            element(&ty, ENUMERABLE).ok_or("unproven Select receiver")?
        };
        Ok(applied(
            ENUMERABLE,
            self.projection(expr(*a)?, locals, item)?,
        ))
    }

    fn initializer(&self, n: Node<'_>, locals: &HashMap<String, Target>) -> ResultOf<Target> {
        let s = self.source;
        require(
            n.kind() == "invocation_expression",
            "unsupported initializer",
        )?;
        let (r, key) = member(s, field(n, "function")?)?;
        let values = args(n)?;
        let f = self.graph.extension_facts;
        match (key.as_str(), values.as_slice()) {
            ("ToImmutableArray", []) => {
                require(
                    f.to_immutable_array
                        && self.graph.references.contains_key(ARRAY)
                        && self
                            .graph
                            .references
                            .contains_key("System.Collections.Immutable.ImmutableArray"),
                    "missing immutable builder",
                )?;
                let selected = self.select(r, locals)?;
                Ok(applied(
                    ARRAY,
                    element(&selected, ENUMERABLE)
                        .ok_or("unproven sequence")?
                        .clone(),
                ))
            }
            ("ToHashSet", [cmp]) => {
                require(
                    f.to_hash_set
                        && f.string_comparer_ordinal
                        && self.graph.references.contains_key(SET)
                        && self.ordinal(expr(*cmp)?, "System.StringComparer")?
                        && self.select(r, locals)? == applied(ENUMERABLE, metadata(STRING)),
                    "unsupported set projection",
                )?;
                Ok(applied(SET, metadata(STRING)))
            }
            (_, [seq, catalog, flag]) => {
                let owner = self.qualifier(r)?;
                let def = self.source_type(&owner)?;
                self.container(def)?;
                let mut found = def.members.iter().filter(|m| m.name == key);
                let m = found.next().ok_or("missing factory")?;
                require(
                    found.next().is_none() && m.kind == "method_declaration",
                    "ambiguous factory",
                )?;
                let first = self.select(expr(*seq)?, locals)?;
                let second = self.value(expr(*catalog)?, locals, None)?;
                let label = id(s, field(*flag, "name")?)?;
                require(
                    children(*flag)
                        .last()
                        .is_some_and(|v| v.kind() == "boolean_literal"),
                    "unsupported named value",
                )?;
                self.graph.inspect(m.site, |src, n, scope, index| {
                    require(public_static(src, n)?, "inaccessible factory")?;
                    let params = children(field(n, "parameters")?).collect::<Vec<_>>();
                    let [a, b, c, e] = params.as_slice() else {
                        return Err("unexpected factory signature".into());
                    };
                    let ty = |p| self.graph.declared(src, field(p, "type")?, scope, index);
                    require(
                        params.iter().all(|p| {
                            p.kind() == "parameter"
                                && modifiers(src, *p).is_ok_and(|m| m.is_empty())
                        }) && ty(*a)? == first
                            && ty(*b)? == second
                            && ty(*c)? == metadata(STRING)
                            && token(*c, "=")
                            && ty(*e)? == metadata("System.Boolean")
                            && id(src, field(*e, "name")?)? == label,
                        "factory parameter mismatch",
                    )?;
                    let ret = self
                        .graph
                        .declared(src, field(n, "returns")?, scope, index)?;
                    self.source_type(&ret)?;
                    Ok(ret)
                })
            }
            _ => Err("unproven local return type".into()),
        }
    }

    fn linq_scope(&self) -> ResultOf<()> {
        let d = self.graph;
        // The contextual keyword must really denote inference. A visible
        // alias or named type can give the local an unrelated static type.
        require(
            !d.types
                .iter()
                .any(|t| t.name == "var" || t.parameters.iter().any(|k| k == "var"))
                && !d
                    .references
                    .keys()
                    .any(|k| k.rsplit('.').next() == Some("var")),
            "possible type named var",
        )?;
        let mut namespaces = HashSet::new();
        let mut scope = Some(self.scope);
        while let Some(i) = scope {
            let sc = &d.scopes[i];
            require(!sc.declared_aliases.contains("var"), "alias named var")?;
            let mut prefix = sc.prefix.as_str();
            while !prefix.is_empty() {
                namespaces.insert(prefix);
                prefix = prefix.rsplit_once('.').map_or("", |(parent, _)| parent);
            }
            namespaces.insert("");
            for &o in &sc.opens {
                match &d.opens[o].target {
                    Target::Namespace(ns) => {
                        namespaces.insert(ns.as_str());
                    }
                    _ => return Err("possible static import competition".into()),
                }
            }
            scope = sc.parent;
        }
        require(
            ["System.Linq", "System.Collections.Immutable"]
                .iter()
                .all(|ns| namespaces.contains(ns)),
            "missing query imports",
        )?;
        for t in d.types.iter().filter(|t| {
            t.enclosing.is_none()
                && t.file_scope.is_none_or(|p| p == self.source.relative_path)
                && namespaces.contains(
                    d.keys[t.id as usize]
                        .rsplit_once('.')
                        .map_or("", |(ns, _)| ns),
                )
        }) {
            // An ordinary static method with the same name does not take
            // part in extension lookup. Only a receiver parameter can.
            for m in t.members.iter().filter(|m| {
                m.kind == "method_declaration"
                    && matches!(m.name.as_str(), "Select" | "ToHashSet" | "ToImmutableArray")
            }) {
                d.inspect(m.site, |src, n, _, _| {
                    for p in children(field(n, "parameters")?) {
                        require(
                            p.kind() == "parameter" && !modifiers(src, p)?.contains(&"this"),
                            "competing extension method",
                        )?;
                    }
                    Ok(())
                })?;
            }
            for m in t
                .members
                .iter()
                .filter(|m| m.kind == "extension_declaration")
            {
                d.inspect(m.site, |src, n, _, _| {
                    let body = children(n)
                        .find(|c| c.kind() == "extension_body")
                        .ok_or("missing block")?;
                    for member in children(body) {
                        if let Some(label) = member.child_by_field_name("name") {
                            require(
                                !matches!(
                                    id(src, label)?.as_str(),
                                    "Select" | "ToHashSet" | "ToImmutableArray"
                                ),
                                "competing extension",
                            )?;
                        }
                    }
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
}

fn record_parameters(n: Node<'_>) -> ResultOf<Node<'_>> {
    children(n)
        .find(|c| c.kind() == "parameter_list")
        .ok_or("missing primary constructor".into())
}
