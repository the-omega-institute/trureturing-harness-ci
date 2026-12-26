//! Own source traversal and lexical attribution. Resolve sites in the
//! selected graph or obtain their semantic answers from a provider.
use crate::policy::Role;
use crate::{
    BoundFile, Declaration, DeclarationKind, File, Invocation, Main, Method, Name, Observation,
    Source, policy,
};
use architecture_source_graph::{
    Source as Input,
    binding::{
        self, Argument, Declarations, ExtensionBinding, Import, NameBinding, StaticBinding, Target,
    },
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
    fn input(self) -> Input<'a> {
        Input {
            relative_path: self.path,
            text: self.source,
        }
    }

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

// Ordinary static dispatch never credits an extension container. Its
// receiver is a separate name query, even on an exact overload collision.
struct Graph;

impl Bindings for Graph {
    fn name(&mut self, v: Visit<'_>) -> Result<Name, String> {
        let bound = v.declarations.simple_name(v.input(), v.node)?;
        let alias = matches!(bound, NameBinding::Alias(_));
        let source = match bound {
            NameBinding::Type(t) | NameBinding::Alias(t) => match t.original_definition() {
                Target::Source(id) => Some(*id),
                Target::Metadata(_) | Target::Parameter { .. } | Target::Array { .. } => None,
                Target::Namespace(_) | Target::Constructed { .. } => {
                    return Err("invalid original type".into());
                }
            },
            NameBinding::Declaration
            | NameBinding::Namespace(_)
            | NameBinding::Method(StaticBinding::Bound(_) | StaticBinding::Ambiguous(_)) => None,
        };
        Ok(policy::graph_name(alias, source))
    }

    fn invocation(&mut self, v: Visit<'_>) -> Result<Call, String> {
        match v.declarations.invocation(v.input(), v.node)? {
            StaticBinding::Bound(_) | StaticBinding::Ambiguous(_) => Ok(Call::Other),
        }
    }
}

impl Method {
    /// Ask the graph about each site in the same compilation. A public
    /// type list alone never authorizes an absent name.
    #[must_use]
    pub fn execute_graph(
        &self,
        files: &[File<'_>],
        references: &impl binding::CensusReferences,
    ) -> Observation {
        self.execute(files, |sources, implicit| {
            bind_graph(sources, implicit, references, Coverage::Complete)
        })
    }

    /// Acquire both views together, only after all selected source reads succeed.
    #[must_use]
    pub fn execute_graph_with<R: binding::CensusReferences>(
        &self,
        files: &[File<'_>],
        acquire: impl FnOnce() -> Result<R, String>,
    ) -> Observation {
        self.execute(files, |sources, implicit| {
            let references = acquire()?;
            bind_graph(sources, implicit, &references, Coverage::Complete)
        })
    }

    /// Return only the assertion outcome. Once every production type has
    /// a qualifying use or an exemption, unresolved uses cannot change it.
    /// Call execute_graph_with instead when the findings are needed.
    #[must_use]
    pub fn decide_graph_with<R: binding::CensusReferences>(
        &self,
        files: &[File<'_>],
        acquire: impl FnOnce() -> Result<R, String>,
    ) -> crate::Outcome {
        let sources = match crate::read_sources(files) {
            Ok(sources) => sources,
            Err(failure) => return failure,
        };
        let mut first = None;
        let result = acquire()
            .and_then(|references| {
                bind_graph(
                    &sources,
                    crate::IMPLICIT_USINGS,
                    &references,
                    Coverage::Assertion(&mut first),
                )
            })
            .and_then(|bound| crate::census::inspect(&sources, bound, first));
        match result {
            Ok((outcome, _)) => outcome,
            Err(message) => crate::Outcome::Error { message },
        }
    }

    /// Read and bind the selected compilation once. The binding provider
    /// supplies per-site answers, never the census rows or their file coverage.
    #[must_use]
    pub fn execute_bound(
        &self,
        files: &[File<'_>],
        references: &[&str],
        bindings: &mut impl Bindings,
    ) -> Observation {
        self.execute_sites(files, references, bindings, Imports::None)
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
        self.execute_sites(files, references, bindings, Imports::Source)
    }

    fn execute_sites(
        &self,
        files: &[File<'_>],
        references: &[&str],
        bindings: &mut impl Bindings,
        imports: Imports<'_>,
    ) -> Observation {
        self.execute(files, |sources, implicit| {
            let d = binding::declarations(&inputs(sources), implicit, references)
                .map_err(|e| e.to_string())?;
            traverse(sources, &d, bindings, imports, Coverage::Complete)
        })
    }
}

fn bind_graph(
    sources: &[Source<'_>],
    implicit: &str,
    references: &impl binding::CensusReferences,
    coverage: Coverage<'_>,
) -> Result<Vec<BoundFile>, String> {
    let index = binding::census_declarations(&inputs(sources), implicit, references)
        .map_err(|e| e.to_string())?;
    traverse(
        sources,
        index.declarations(),
        &mut Graph,
        Imports::Census(&index),
        coverage,
    )
}

fn inputs<'a>(sources: &'a [Source<'_>]) -> Vec<Input<'a>> {
    sources
        .iter()
        .map(|s| Input {
            relative_path: s.path,
            text: &s.text,
        })
        .collect()
}

enum Imports<'a> {
    None,
    Source,
    Census(&'a binding::CensusDeclarations<'a>),
}

// Only a missing semantic answer about a use may be deferred. Invalid
// declarations, imports, graph IDs and syntax always invalidate the run.
enum Coverage<'a> {
    Complete,
    Assertion(&'a mut Option<String>),
}

impl Coverage<'_> {
    fn answer<T>(
        &mut self,
        site: Visit<'_>,
        result: Result<T, String>,
    ) -> Result<Option<T>, String> {
        match (self, result) {
            (_, Ok(value)) => Ok(Some(value)),
            (Self::Complete, Err(message)) => Err(message),
            (Self::Assertion(first), Err(message)) => {
                first.get_or_insert_with(|| {
                    format!("{}: byte {}: {message}", site.path, site.node.start_byte())
                });
                Ok(None)
            }
        }
    }
}

fn traverse(
    sources: &[Source<'_>],
    d: &Declarations<'_>,
    bindings: &mut impl Bindings,
    mode: Imports<'_>,
    mut coverage: Coverage<'_>,
) -> Result<Vec<BoundFile>, String> {
    // Both streams follow the selected file order, then the original byte.
    let mut imports = (!matches!(mode, Imports::None)).then(|| d.imports.iter());
    let graph = match mode {
        Imports::Census(index) => Some(index),
        _ => None,
    };
    let mut missing = graph.map_or(&[][..], |g| g.no_symbols());
    let mut parts = HashMap::new();
    for ty in &d.types {
        for site in &ty.parts {
            if parts.insert((site.path, site.byte), ty.id).is_some() {
                return Err("duplicate source declaration site".into());
            }
        }
    }
    for group in &d.extensions {
        if parts
            .insert((group.site.path, group.site.byte), group.id)
            .is_some()
        {
            return Err("duplicate extension declaration site".into());
        }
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
        let mut unbound = None;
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
                if node.kind() != "extension_declaration" {
                    // The graph distinguishes record structs within the
                    // grammar's shared record declaration node.
                    let kind = if node.kind() == "record_declaration"
                        && node
                            .children(&mut node.walk())
                            .any(|n| n.kind() == "struct")
                    {
                        "record_struct"
                    } else {
                        node.kind()
                    };
                    let ty = d
                        .types
                        .get(id as usize)
                        .filter(|ty| ty.id == id && ty.kind == kind)
                        .ok_or_else(|| {
                            format!("{path}: byte {}: inconsistent declaration", key.1)
                        })?;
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
                if missing
                    .first()
                    .is_some_and(|s| (s.directive.path, s.directive.byte) == key)
                {
                    unbound = Some(node);
                    check_placement(node)
                } else {
                    imports
                        .next()
                        .filter(|i| (i.site.path, i.site.byte) == key)
                        .ok_or_else(|| "missing bound import".to_owned())
                        .and_then(|i| import_terminal(node, i, graph.is_some()))
                        .map(|target| terminal = target)
                }
            } else if let (Some(directive), Some(index)) = (unbound, graph)
                && name_site(v)
            {
                consume_segment(index, v, directive, &mut missing)
            } else {
                visit(v, role, bindings, &mut row, &mut terminal, &mut coverage)
            };
            if let Err(message) = result {
                failure.get_or_insert_with(|| format!("{path}: byte {}: {message}", key.1));
            }
            if cursor.goto_first_child() {
                parents.push(role);
                continue;
            }
            loop {
                if unbound == Some(cursor.node()) {
                    unbound = None;
                }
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
            failure.get_or_insert_with(|| format!("{path}: unvisited import target"));
        }
        rows.push(row);
    }
    if let Some(message) = failure {
        return Err(message);
    }
    if !missing.is_empty() {
        return Err("unvisited unbound import segment".into());
    }
    if imports.is_some_and(|mut i| i.next().is_some()) {
        return Err("unvisited bound import".into());
    }
    if !parts.is_empty() {
        return Err("unvisited declaration site".into());
    }
    Ok(rows)
}

fn consume_segment(
    index: &binding::CensusDeclarations<'_>,
    v: Visit<'_>,
    directive: Node<'_>,
    pending: &mut &[binding::NoSymbol<'_>],
) -> Result<(), String> {
    let answer = index
        .no_symbol(v.input(), v.node)?
        .ok_or("missing segment evidence")?;
    let (expected, rest) = pending.split_first().ok_or("unexpected unbound segment")?;
    if v.node.kind() != "identifier"
        || !matches!(answer.reason, binding::NoSymbolReason::MissingRoot)
        || !policy::same_segment(
            expected == &answer,
            v.path == answer.site.path && v.path == answer.directive.path,
            (
                directive.start_byte(),
                v.node.start_byte(),
                v.node.end_byte(),
            ),
            (answer.directive.byte, answer.site.byte, answer.end_byte),
        )
    {
        return Err("mismatched unbound import segment".into());
    }
    *pending = rest;
    Ok(())
}

fn check_placement(directive: Node<'_>) -> Result<(), String> {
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
    Ok(())
}

// Match the terminal syntax node itself. A qualifier or a type argument
// can denote a different original definition, even under the same spelling.
fn import_terminal<'t>(
    directive: Node<'t>,
    import: &Import<'_>,
    graph: bool,
) -> Result<Option<(Node<'t>, Name)>, String> {
    check_placement(directive)?;
    let original = match import.target.original_definition() {
        Target::Source(id) => Some(*id),
        _ => None,
    };
    let name = match policy::import_reference(import.is_static, import.alias.is_some(), original) {
        Some(name) => name,
        None if graph
            && (import.is_static || import.alias.is_some())
            && matches!(
                import.target.original_definition(),
                Target::Namespace(_) | Target::Metadata(_)
            ) =>
        {
            Name::Other
        }
        None => return Ok(None),
    };
    let rhs = directive
        .named_children(&mut directive.walk())
        .filter(|n| !matches!(n.kind(), "comment" | "documentation_comment"))
        .last()
        .ok_or("missing using target")?;
    let terminal = match rhs.kind() {
        "qualified_name" | "alias_qualified_name" => rhs.child_by_field_name("name"),
        // A predefined keyword has no ordinary simple-name visit.
        // Contextual nint/nuint still go to the graph independently.
        "predefined_type" if graph && name == Name::Other => return Ok(None),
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
    coverage: &mut Coverage<'_>,
) -> Result<(), String> {
    match v.node.kind() {
        "preproc_if" | "preproc_else" | "preproc_elif" | "preproc_define" | "preproc_undef" => {
            return Err("unsupported conditional reference scope".into());
        }
        _ if name_site(v) => {
            let name = match *terminal {
                Some((target, name)) if target == v.node => {
                    *terminal = None;
                    Some(name)
                }
                _ => coverage.answer(v, bindings.name(v))?.or_else(|| {
                    // Only assertion mode can defer a site. A positive query
                    // may credit the original source type, never claim absence.
                    if v.node.kind() != "identifier" || policy::test_path(v.path.as_bytes()) {
                        return None;
                    }
                    v.declarations
                        .type_witness(v.input(), v.node)
                        .ok()
                        .map(Name::NamedType)
                }),
            };
            if let Some(name) = name
                && let Some(id) = policy::referenced_type(name)
            {
                v.check_type(id)?;
                row.names.push(name);
            }
        }
        _ if matches!(role, Role::Call) => {
            let call = coverage.answer(v, bindings.invocation(v))?.or_else(|| {
                if policy::test_path(v.path.as_bytes()) {
                    return None;
                }
                let hit = v.declarations.extension_witness(v.input(), v.node).ok()?;
                Some(match hit.owner {
                    binding::ExtensionOwner::Reduced(id) => Call::Reduced(id),
                    binding::ExtensionOwner::Extension(id) => Call::Extension(id),
                    binding::ExtensionOwner::Group(id) => Call::Group(id),
                })
            });
            if let Some(call) = call
                && !matches!(call, Call::Other)
            {
                row.invocations.push(v.attribute(call)?);
            }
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
