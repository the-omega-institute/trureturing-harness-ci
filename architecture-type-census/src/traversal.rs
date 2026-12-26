//! Own source traversal and lexical attribution. Only the semantic answers
//! for an individual site come from the caller.
use crate::policy::Role;
use crate::{
    BoundFile, Declaration, DeclarationKind, File, Invocation, Main, Method, Name, Observation,
    Source, policy,
};
use architecture_source_graph::{
    Source as Input,
    binding::{self, Argument, Declarations, ExtensionBinding, Import, Target},
};
use std::collections::HashMap;
use tree_sitter::{Node, Parser};

/// A syntax occurrence in the current compilation. The enclosing chain runs
/// from the innermost declaration outwards, including extension groupings.
#[derive(Clone, Copy)]
pub struct Visit<'a> {
    pub path: &'a str,
    pub source: &'a str,
    pub node: Node<'a>,
    pub declarations: &'a Declarations<'a>,
    pub enclosing: &'a [u64],
}

/// Bind each occurrence in its actual context. A known null symbol, a
/// non-reference token or a metadata-only result can supply Other.
/// Missing semantic capability must return Err, even for a non-candidate file.
/// Site errors retain the first diagnostic and invalidate the entire result.
/// Further visits allow observation of the remaining unsupported sites.
pub trait Bindings {
    fn name(&mut self, site: Visit<'_>) -> Result<Name, String>;
    fn invocation(&mut self, site: Visit<'_>) -> Result<Call, String>;
}

#[derive(Debug)]
pub enum Call {
    Other,
    /// Original source type containing ReducedFrom or an ordinary extension.
    Reduced(u64),
    Extension(u64),
    /// Bound C# 14 member. The declaration index supplies the outer owner.
    Group(u64),
}

impl<'a> Visit<'a> {
    pub fn text(self) -> &'a str {
        &self.source[self.node.byte_range()]
    }

    /// Use only after ordinary lookup, receiver binding and tier selection.
    /// Read the called identifier and check positional modes against this
    /// invocation. The provider supplies arguments in syntax order.
    pub fn static_extension(
        self,
        containers: &[u64],
        receiver: &Target,
        arguments: &[Argument<'_>],
    ) -> Result<Call, String> {
        let member = self
            .node
            .child_by_field_name("function")
            .filter(|n| n.kind() == "member_access_expression")
            .and_then(|n| n.child_by_field_name("name"))
            .filter(|n| n.kind() == "identifier")
            .ok_or("expected a simple static member invocation")?;
        let raw = &self.source[member.byte_range()];
        let name = raw.strip_prefix('@').unwrap_or(raw);
        if !name.is_ascii() || name.contains('\\') {
            return Err("unsupported static member identifier".into());
        }
        let params = self
            .node
            .child_by_field_name("arguments")
            .ok_or("missing argument list")?;
        let mut supplied = arguments.iter();
        for arg in params.named_children(&mut params.walk()) {
            if matches!(arg.kind(), "comment" | "documentation_comment") {
                continue;
            }
            let Some(actual) = supplied.next() else {
                return Err("missing bound argument".into());
            };
            let token = |kind| arg.children(&mut arg.walk()).any(|n| n.kind() == kind);
            if arg.kind() != "argument"
                || !policy::positional(
                    arg.child_by_field_name("name").is_some(),
                    token("in") || token("ref"),
                    token("out"),
                    matches!(actual, Argument::Out(_)),
                )
            {
                return Err("unsupported or inconsistent argument mode".into());
            }
        }
        if supplied.next().is_some() {
            return Err("extra bound argument".into());
        }
        match self
            .declarations
            .static_extension_call(self.path, containers, receiver, name, arguments)?
        {
            ExtensionBinding::Bound(site) => Ok(Call::Group(site.group)),
            ExtensionBinding::Ambiguous(_) => Ok(Call::Other),
        }
    }

    fn check_type(self, id: u64) -> Result<(), String> {
        if !policy::source_id(id, self.declarations.types.len()) {
            return Err(format!("unknown source type {id}"));
        }
        Ok(())
    }

    fn attribute(self, call: Call) -> Result<Invocation, String> {
        let mut result = Invocation::default();
        match call {
            Call::Other => {}
            Call::Reduced(id) => {
                self.check_type(id)?;
                result.reduced_from_owner = Some(id);
            }
            Call::Extension(id) => {
                self.check_type(id)?;
                result.is_extension_method = true;
                result.owner = Some(id);
            }
            Call::Group(id) => {
                let group = self
                    .declarations
                    .extensions
                    .iter()
                    .find(|g| g.id == id)
                    .ok_or_else(|| format!("unknown extension grouping {id}"))?;
                result.owner = Some(id);
                result.extension_outer = Some(group.container);
                result.enclosing_types = self.enclosing.to_vec();
            }
        }
        Ok(result)
    }
}

impl Method {
    /// Read and bind the selected compilation once. The binding provider
    /// supplies per-site answers, never the census rows or their file coverage.
    #[must_use]
    pub fn execute_bound(
        &self,
        files: &[File<'_>],
        references: &[&str],
        bindings: &mut impl Bindings,
    ) -> Observation {
        self.execute_sites(files, references, bindings, false)
    }

    /// Reuse the strict graph for terminal source names in static and alias
    /// imports. The provider still owns qualifiers, type arguments, alias
    /// uses, metadata, namespaces and all other names and invocations.
    #[must_use]
    pub fn execute_with_imports(
        &self,
        files: &[File<'_>],
        references: &[&str],
        bindings: &mut impl Bindings,
    ) -> Observation {
        self.execute_sites(files, references, bindings, true)
    }

    fn execute_sites(
        &self,
        files: &[File<'_>],
        references: &[&str],
        bindings: &mut impl Bindings,
        reuse_imports: bool,
    ) -> Observation {
        self.execute(files, |sources, implicit| {
            let inputs: Vec<_> = sources
                .iter()
                .map(|s| Input {
                    relative_path: s.path,
                    text: &s.text,
                })
                .collect();
            let d =
                binding::declarations(&inputs, implicit, references).map_err(|e| e.to_string())?;
            traverse(sources, &d, bindings, reuse_imports)
        })
    }
}

fn traverse(
    sources: &[Source<'_>],
    d: &Declarations<'_>,
    bindings: &mut impl Bindings,
    reuse_imports: bool,
) -> Result<Vec<BoundFile>, String> {
    // The strict graph sorts actual directives by input order and byte.
    let mut imports = reuse_imports.then(|| d.imports.iter());
    let mut parts = HashMap::new();
    for ty in &d.types {
        for site in &ty.parts {
            parts.insert((site.path, site.byte), ty.id);
        }
    }
    for group in &d.extensions {
        parts.insert((group.site.path, group.site.byte), group.id);
    }
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .map_err(|e| e.to_string())?;
    let mut rows = Vec::with_capacity(sources.len());
    let mut failure = None;
    for source in sources {
        let path = source.path;
        let tree = parser
            .parse(&source.text, None)
            .ok_or_else(|| format!("{path}: C# parser stopped"))?;
        let root = tree.root_node();
        if root.has_error() {
            return Err(format!("{path}: invalid C# syntax"));
        }
        let mut row = BoundFile {
            path: path.to_owned(),
            declarations: vec![],
            names: vec![],
            invocations: vec![],
        };
        let mut enclosing = Vec::new();
        let mut terminal = None;
        // A cursor bounds memory by lexical depth, including nested calls.
        let mut cursor = root.walk();
        let mut parents = Vec::new();
        'walk: loop {
            let node = cursor.node();
            let key = (path, node.start_byte());
            if is_type(node) {
                let id = parts
                    .remove(&key)
                    .ok_or_else(|| format!("{path}: byte {}: missing declaration", key.1))?;
                enclosing.insert(0, id);
                if let Some(ty) = d.types.get(id as usize) {
                    row.declarations.push(declaration(d, ty));
                }
            }
            let v = Visit {
                path,
                source: &source.text,
                node,
                declarations: d,
                enclosing: &enclosing,
            };
            let role = classify(v, parents.last().copied().unwrap_or(Role::Other));
            let result = if let Some(imports) = &mut imports
                && node.kind() == "using_directive"
            {
                imports
                    .next()
                    .filter(|i| (i.site.path, i.site.byte) == key)
                    .ok_or_else(|| "missing bound import".to_owned())
                    .and_then(|i| import_terminal(node, i))
                    .map(|target| terminal = target)
            } else {
                visit(v, role, bindings, &mut row, &mut terminal)
            };
            if let Err(message) = result {
                failure.get_or_insert_with(|| format!("{path}: byte {}: {message}", key.1));
            }
            if cursor.goto_first_child() {
                parents.push(role);
                continue;
            }
            loop {
                if is_type(cursor.node()) {
                    enclosing.remove(0);
                }
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    break 'walk;
                }
                parents.pop();
            }
        }
        if terminal.is_some() {
            return Err(format!("{path}: unvisited import target"));
        }
        rows.push(row);
    }
    if imports.is_some_and(|mut i| i.next().is_some()) {
        return Err("unvisited bound import".into());
    }
    if !parts.is_empty() {
        return Err("unvisited declaration site".into());
    }
    match failure {
        Some(message) => Err(message),
        None => Ok(rows),
    }
}

// Match the terminal syntax node itself. A qualifier or a type argument
// can denote a different original definition, even under the same spelling.
fn import_terminal<'t>(
    directive: Node<'t>,
    import: &Import<'_>,
) -> Result<Option<(Node<'t>, Name)>, String> {
    // Tree-sitter also accepts using directives after declarations.
    // Roslyn discards these during error recovery. Earlier directives
    // have already passed this check in traversal order.
    let namespace_name = directive
        .parent()
        .filter(|scope| scope.kind() == "file_scoped_namespace_declaration")
        .and_then(|scope| scope.child_by_field_name("name"));
    let mut previous = directive.prev_named_sibling();
    while let Some(prev) = previous {
        if Some(prev) == namespace_name || prev.kind() == "using_directive" {
            break;
        }
        match prev.kind() {
            "comment"
            | "documentation_comment"
            | "preproc_nullable"
            | "preproc_pragma"
            | "preproc_region"
            | "preproc_endregion" => previous = prev.prev_named_sibling(),
            _ => return Err("misplaced using directive".into()),
        }
    }
    let original = match import.target.original_definition() {
        Target::Source(id) => Some(*id),
        _ => None,
    };
    let Some(name) = policy::import_reference(import.is_static, import.alias.is_some(), original)
    else {
        return Ok(None);
    };
    let rhs = directive
        .named_children(&mut directive.walk())
        .filter(|n| !matches!(n.kind(), "comment" | "documentation_comment"))
        .last()
        .ok_or("missing using target")?;
    let terminal = match rhs.kind() {
        "qualified_name" | "alias_qualified_name" => rhs.child_by_field_name("name"),
        _ => Some(rhs),
    }
    .filter(|n| matches!(n.kind(), "identifier" | "generic_name"))
    .ok_or("unsupported source import target")?;
    Ok(Some((terminal, name)))
}

fn visit(
    v: Visit<'_>,
    role: Role,
    bindings: &mut impl Bindings,
    row: &mut BoundFile,
    terminal: &mut Option<(Node<'_>, Name)>,
) -> Result<(), String> {
    match v.node.kind() {
        "preproc_if" | "preproc_else" | "preproc_elif" | "preproc_define" | "preproc_undef" => {
            return Err("unsupported conditional reference scope".into());
        }
        _ if name_site(v) => {
            let name = match *terminal {
                Some((target, name)) if target == v.node => {
                    *terminal = None;
                    name
                }
                _ => bindings.name(v)?,
            };
            if let Some(id) = policy::referenced_type(name) {
                v.check_type(id)?;
                row.names.push(name);
            }
        }
        _ if matches!(role, Role::Call) => {
            let call = bindings.invocation(v)?;
            row.invocations.push(v.attribute(call)?);
        }
        _ => {}
    }
    Ok(())
}

// The grammar can encode B(P(_)) as two invocations. Follow positional
// slots through syntax wrappers. Never propagate a pattern into an
// ordinary expression, a call argument or an adjacent sibling.
fn classify(v: Visit<'_>, parent: Role) -> Role {
    let n = v.node;
    let in_pattern = matches!(parent, Role::Pattern);
    match n.kind() {
        "invocation_expression" => {
            let Some(f) = n.child_by_field_name("function") else {
                return Role::Call;
            };
            policy::invocation_role(
                in_pattern,
                type_name(f),
                &v.source.as_bytes()[f.byte_range()],
            )
        }
        // Conversely, nameof(_) can be parsed as a recursive pattern.
        "recursive_pattern" => {
            if let Some(t) = n.child_by_field_name("type")
                && n.named_children(&mut n.walk())
                    .any(|c| c.kind() == "positional_pattern_clause")
            {
                return policy::invocation_role(true, true, &v.source.as_bytes()[t.byte_range()]);
            }
            Role::Other
        }
        kind => policy::child_role(
            parent,
            kind == "constant_pattern",
            in_pattern && pattern_wrapper(n),
        ),
    }
}

fn type_name(mut node: Node<'_>) -> bool {
    while node.kind() == "member_access_expression" {
        let Some(base) = node.child_by_field_name("expression") else {
            return false;
        };
        node = base;
    }
    matches!(
        node.kind(),
        "identifier" | "generic_name" | "qualified_name" | "alias_qualified_name"
    )
}

fn pattern_wrapper(n: Node<'_>) -> bool {
    match n.kind() {
        "argument_list"
        | "argument"
        | "parenthesized_expression"
        | "tuple_expression"
        | "collection_expression"
        | "collection_element"
        | "expression_element"
        | "spread_element" => true,
        // A nested G<T>(...) in an argument can be parsed as (G < T) > (...).
        "binary_expression" => {
            let operator = |node: Node<'_>, op| {
                node.child_by_field_name("operator")
                    .is_some_and(|t| t.kind() == op)
            };
            operator(n, ">")
                && n.child_by_field_name("left").is_some_and(|left| {
                    operator(left, "<") && left.child_by_field_name("left").is_some_and(type_name)
                })
                && n.child_by_field_name("right").is_some_and(|right| {
                    matches!(
                        right.kind(),
                        "parenthesized_expression" | "tuple_expression"
                    )
                })
        }
        _ => false,
    }
}

// Tree-sitter token kinds do not determine what symbol Roslyn binds.
// Ask for an explicit answer even for context-sensitive keyword forms.
fn name_site(v: Visit<'_>) -> bool {
    match v.node.kind() {
        "identifier" => !v.node.parent().is_some_and(|p| p.kind() == "generic_name"),
        "generic_name" | "implicit_type" | "discard" => true,
        "predefined_type" => matches!(v.text(), "nint" | "nuint"),
        "notnull" | "unmanaged" => v
            .node
            .parent()
            .is_some_and(|p| p.kind() == "type_parameter_constraint"),
        _ => false,
    }
}

fn is_type(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "class_declaration"
            | "interface_declaration"
            | "record_declaration"
            | "struct_declaration"
            | "delegate_declaration"
            | "enum_declaration"
            | "extension_declaration"
    )
}

fn declaration(d: &Declarations<'_>, ty: &binding::Definition<'_>) -> Declaration {
    let id = ty.id;
    let main_members = d
        .mains
        .iter()
        .filter(|m| m.owner == id)
        .map(|m| {
            (
                Main {
                    is_static: m.is_static,
                    is_public: m.is_public,
                    returns_void: m.returns_void,
                    returns_int32: m.returns_int32,
                    parameter_count: m.parameter_count,
                    first_is_string_array: m.first_is_string_array,
                },
                m.return_name.clone(),
            )
        })
        .collect();
    Declaration {
        id,
        kind: if ty.kind == "delegate_declaration" {
            DeclarationKind::Delegate
        } else {
            DeclarationKind::BaseType
        },
        qualified_name: ty.qualified_name.clone(),
        type_name: ty.name.clone(),
        main_members,
    }
}
