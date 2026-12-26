//! Own source traversal and lexical attribution. Only the semantic answers
//! for an individual site come from the caller.
use crate::{
    BoundFile, Declaration, DeclarationKind, File, Invocation, Main, Method, Name, Observation,
    Source, policy,
};
use architecture_source_graph::{
    Source as Input,
    binding::{self, Argument, Declarations, ExtensionBinding, Target},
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
            traverse(sources, &d, bindings)
        })
    }
}

fn traverse(
    sources: &[Source<'_>],
    d: &Declarations<'_>,
    bindings: &mut impl Bindings,
) -> Result<Vec<BoundFile>, String> {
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
        // A cursor bounds memory by lexical depth, including nested calls.
        let mut cursor = root.walk();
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
            if let Err(message) = visit(v, bindings, &mut row) {
                failure.get_or_insert_with(|| format!("{path}: byte {}: {message}", key.1));
            }
            if cursor.goto_first_child() {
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
            }
        }
        rows.push(row);
    }
    if !parts.is_empty() {
        return Err("unvisited declaration site".into());
    }
    match failure {
        Some(message) => Err(message),
        None => Ok(rows),
    }
}

fn visit(v: Visit<'_>, bindings: &mut impl Bindings, row: &mut BoundFile) -> Result<(), String> {
    match v.node.kind() {
        "preproc_if" | "preproc_else" | "preproc_elif" | "preproc_define" | "preproc_undef" => {
            return Err("unsupported conditional reference scope".into());
        }
        _ if name_site(v) => {
            let name = bindings.name(v)?;
            if let Some(id) = policy::referenced_type(name) {
                v.check_type(id)?;
                row.names.push(name);
            }
        }
        "invocation_expression" if invocation_site(v) => {
            let call = bindings.invocation(v)?;
            row.invocations.push(v.attribute(call)?);
        }
        _ => {}
    }
    Ok(())
}

// The C# grammar aliases Name(args) directly under a constant pattern
// to an invocation. Only filter that node. Its descendants can still
// contain name references and real calls, including nameof expressions.
fn invocation_site(v: Visit<'_>) -> bool {
    let Some(function) = v.node.child_by_field_name("function") else {
        return true;
    };
    policy::invocation_site(
        v.node
            .parent()
            .is_some_and(|p| p.kind() == "constant_pattern"),
        matches!(
            function.kind(),
            "identifier" | "generic_name" | "qualified_name" | "alias_qualified_name"
        ),
        &v.source.as_bytes()[function.byte_range()],
    )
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
