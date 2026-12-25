//! Declaration sites with explicit owners and built-in parameter types.
//! Never infer an alias target, resolve a call or select an overload here.
use crate::{
    policy,
    projects::{Result, Source},
};
use architecture_policy::FailureKind;
use regex::Regex;
use std::sync::LazyLock;
use tree_sitter::{Node, Parser};

static FORMAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Cf}").unwrap());

pub(super) enum Site {
    Global,
    Method(String),
}

fn parser() -> Result<Parser> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .map_err(|e| (FailureKind::UnsupportedSyntax, e.to_string()))?;
    Ok(parser)
}

impl Source<'_> {
    fn unsupported(&self, node: Node<'_>, reason: &str) -> (FailureKind, String) {
        (
            FailureKind::UnsupportedSyntax,
            format!(
                "{}: byte {}: {reason} ({})",
                self.path,
                node.start_byte(),
                node.kind()
            ),
        )
    }

    fn text(&self, node: Node<'_>) -> &str {
        &self.text[node.byte_range()]
    }

    fn field<'t>(&self, node: Node<'t>, name: &str) -> Result<Node<'t>> {
        node.child_by_field_name(name)
            .ok_or_else(|| self.unsupported(node, name))
    }

    fn identifier(&self, id: Node<'_>) -> Result<String> {
        let bad = || self.unsupported(id, "unsupported identifier");
        if id.kind() != "identifier" {
            return Err(bad());
        }
        let raw = self.text(id);
        let mut chars = raw.strip_prefix('@').unwrap_or(raw).chars();
        let mut value = String::new();
        while let Some(c) = chars.next() {
            let c = if c == '\\' {
                let n = match chars.next() {
                    Some('u') => 4,
                    Some('U') => 8,
                    _ => return Err(bad()),
                };
                let digits = chars.by_ref().take(n).collect::<String>();
                if digits.len() != n {
                    return Err(bad());
                }
                u32::from_str_radix(&digits, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(bad)?
            } else {
                c
            };
            value.push(c);
        }
        Ok(FORMAT.replace_all(&value, "").into_owned())
    }

    fn owner(&self, method: Node<'_>) -> Result<String> {
        let mut parent = method.parent();
        let mut names = Vec::new();
        while let Some(node) = parent {
            match node.kind() {
                "class_declaration"
                | "struct_declaration"
                | "interface_declaration"
                | "record_declaration" => {
                    if children(node).any(|n| n.kind() == "type_parameter_list") {
                        return Err(self.unsupported(node, "generic owner requires semantic facts"));
                    }
                    names.push(self.identifier(self.field(node, "name")?)?);
                }
                "namespace_declaration" | "file_scoped_namespace_declaration" => {
                    let mut name = self.field(node, "name")?;
                    while name.kind() == "qualified_name" {
                        names.push(self.identifier(self.field(name, "name")?)?);
                        name = self.field(name, "qualifier")?;
                    }
                    names.push(self.identifier(name)?);
                }
                _ => {}
            }
            parent = node.parent();
        }
        if names.is_empty() {
            return Err(self.unsupported(method, "missing declaring type"));
        }
        names.reverse();
        Ok(names.join("."))
    }

    fn parameter(&self, param: Node<'_>) -> Result<String> {
        if param.kind() != "parameter" || children(param).any(|n| n.kind() == "modifier") {
            return Err(self.unsupported(param, "parameter requires semantic facts"));
        }
        let mut ty = self.field(param, "type")?;
        let mut suffix = String::new();
        while ty.kind() == "array_type" {
            let rank = self.field(ty, "rank")?;
            if children(rank).next().is_some() {
                return Err(self.unsupported(rank, "unsupported array rank"));
            }
            suffix.push('[');
            suffix.extend(
                rank.children(&mut rank.walk())
                    .filter(|n| n.kind() == ",")
                    .map(|_| ','),
            );
            suffix.push(']');
            ty = self.field(ty, "type")?;
        }
        if ty.kind() != "predefined_type" {
            return Err(self.unsupported(ty, "named type requires semantic facts"));
        }
        Ok(format!("{}{suffix}", self.text(ty)))
    }

    fn method(&self, node: Node<'_>) -> Result<Option<String>> {
        let is_static = children(node).any(|n| n.kind() == "modifier" && self.text(n) == "static");
        let ordinary = !children(node).any(|n| n.kind() == "explicit_interface_specifier");
        let name = self.identifier(self.field(node, "name")?)?;
        if !policy::entry(name.as_bytes(), is_static, ordinary) {
            return Ok(None);
        }
        if node.child_by_field_name("type_parameters").is_some() {
            return Err(self.unsupported(node, "generic method requires semantic facts"));
        }
        let parameters = children(self.field(node, "parameters")?)
            .map(|p| self.parameter(p))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(format!(
            "{}.{name}({})",
            self.owner(node)?,
            parameters.join(", ")
        )))
    }
}

fn children(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..node.named_child_count())
        .filter_map(move |i| node.named_child(i as _))
        .filter(|n| n.kind() != "comment")
}

/// Inspect declarations only. A method body cannot contain an ordinary method.
fn visit(parser: &mut Parser, source: &Source<'_>, mut emit: impl FnMut(Site)) -> Result<()> {
    let tree = parser.parse(&source.text, None).ok_or_else(|| {
        (
            FailureKind::UnsupportedSyntax,
            format!("{}: C# parser stopped", source.path),
        )
    })?;
    let root = tree.root_node();
    if root.has_error() {
        return Err(source.unsupported(root, "invalid or unsupported C# syntax"));
    }
    // A library-only declaration cannot contribute a description.
    if source.owners.is_empty() {
        return Ok(());
    }
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "global_statement" => emit(Site::Global),
            "method_declaration" => {
                if let Some(display) = source.method(node)? {
                    emit(Site::Method(display));
                }
            }
            "preproc_if" => {
                return Err(
                    source.unsupported(node, "conditional declaration requires active source")
                );
            }
            "compilation_unit"
            | "namespace_declaration"
            | "file_scoped_namespace_declaration"
            | "class_declaration"
            | "struct_declaration"
            | "interface_declaration"
            | "record_declaration"
            | "declaration_list" => {
                let start = pending.len();
                pending.extend(children(node));
                pending[start..].reverse();
            }
            _ => {}
        }
    }
    Ok(())
}

/// Consume one graph for the whole selection. Only the graph's closed
/// declaration subset is guaranteed to have no global statements.
/// Never mix methods from a partial graph with a second pass.
pub(super) fn discover<'a>(
    sources: &'a [Source<'_>],
    mut emit: impl FnMut(&'a Source<'_>, Site),
) -> Result<()> {
    use architecture_source_graph::{FailureKind as GraphFailure, Graph, Source as Input};
    use std::collections::BTreeMap;
    let inputs: Vec<_> = sources
        .iter()
        .map(|s| Input {
            relative_path: s.path,
            text: &s.text,
        })
        .collect();
    match Graph::from_sources(&inputs) {
        Ok(graph) => {
            let paths: BTreeMap<_, _> = sources.iter().map(|s| (s.path, s)).collect();
            for method in graph.methods() {
                // Graph::methods returns only ordinary static methods.
                if policy::entry(method.name.as_bytes(), true, true) {
                    let source = paths.get(method.path).ok_or_else(|| {
                        (
                            FailureKind::InvalidOperation,
                            format!("unselected method source: {}", method.path),
                        )
                    })?;
                    emit(source, Site::Method(method.display()));
                }
            }
        }
        Err(failure) => match failure.kind {
            // An entry census can use explicit declaration syntax even when
            // the reference graph cannot resolve bodies, arrays or globals.
            GraphFailure::UnsupportedSyntax => {
                let mut parser = parser()?;
                for source in sources {
                    visit(&mut parser, source, |site| emit(source, site))?;
                }
            }
            GraphFailure::Assertion => return Err((FailureKind::Assertion, failure.message)),
        },
    }
    Ok(())
}
