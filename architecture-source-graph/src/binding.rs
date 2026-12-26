//! Compilation-wide declaration binding and individual use-site queries.
//! Traversal and the completeness of a census belong to the caller.
mod entries;
mod members;
mod parse;
mod recovery;
mod resolve;
mod static_extensions;

pub use entries::{EntryMethod, EntrySites, entry_sites};
pub use members::{Member, StaticBinding};
pub use static_extensions::{Argument, ExtensionBinding, ExtensionSite};

use crate::{Source, policy, syntax};
use std::collections::{HashMap, HashSet};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site<'a> {
    pub path: &'a str,
    pub byte: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Diagnostic<'a> {
    pub site: Site<'a>,
    pub detail: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Diagnostics<'a>(pub Vec<Diagnostic<'a>>);

impl fmt::Display for Diagnostics<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, d) in self.0.iter().enumerate() {
            if i != 0 {
                writeln!(f)?;
            }
            write!(f, "{}: byte {}: {}", d.site.path, d.site.byte, d.detail)?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostics<'_> {}

impl From<Diagnostics<'_>> for crate::Failure {
    fn from(errors: Diagnostics<'_>) -> Self {
        Self {
            kind: crate::FailureKind::UnsupportedSyntax,
            message: errors.to_string(),
        }
    }
}

/// Equality includes the constructed owner, applied arguments and array shape.
/// Use original_definition only for a projection that erases instantiations.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Namespace(String),
    /// Index in Declarations.types, shared by every part.
    Source(u64),
    /// Fully qualified metadata name including generic arity.
    Metadata(String),
    Parameter {
        owner: u64,
        ordinal: usize,
    },
    Constructed {
        definition: Box<Target>,
        containing: Option<Box<Target>>,
        arguments: Vec<Target>,
    },
    Array {
        element: Box<Target>,
        rank: usize,
    },
}

impl Target {
    pub fn original_definition(&self) -> &Self {
        match self {
            Self::Constructed { definition, .. } => definition,
            other => other,
        }
    }
}

#[derive(Debug)]
pub struct Import<'a> {
    pub site: Site<'a>,
    pub global: bool,
    pub is_static: bool,
    pub alias: Option<String>,
    pub target: Target,
}

#[derive(Debug)]
pub struct Definition<'a> {
    pub id: u64,
    pub enclosing: Option<u64>,
    pub name: String,
    pub qualified_name: String,
    pub kind: String,
    pub parameters: Vec<String>,
    /// True if every part has an explicit partial modifier.
    pub partial: bool,
    /// File-local visibility, inherited by nested definitions.
    pub file_scope: Option<&'a str>,
    /// Explicit source members, including separate duplicate occurrences.
    pub members: Vec<Member<'a>>,
    has_bases: bool,
    ref_like: bool,
    pub parts: Vec<Site<'a>>,
}

#[derive(Debug)]
pub struct Main<'a> {
    pub site: Site<'a>,
    /// A definition ID or the ID of a synthesized extension grouping.
    pub owner: u64,
    pub name: String,
    pub is_static: bool,
    pub is_public: bool,
    pub display: String,
    pub return_name: String,
    pub returns_void: bool,
    pub returns_int32: bool,
    pub parameter_count: usize,
    pub parameter_types: Vec<Target>,
    pub return_type: Target,
    pub first_is_string_array: bool,
}

#[derive(Default)]
struct Scope {
    source: usize,
    prefix: String,
    parent: Option<usize>,
    aliases: HashMap<String, Alias>,
    opens: Vec<usize>,
    declared_aliases: HashSet<String>,
}

struct Alias {
    source: usize,
    symbol: Symbol,
}

#[derive(Clone)]
struct Symbol {
    via_alias: bool,
    key: String,
    display: String,
    target: Target,
}

enum Root {
    Global,
    Alias(String),
}

struct Part {
    ident: String,
    arguments: Vec<Name>,
}

impl Part {
    fn key(&self) -> String {
        key(&self.ident, self.arguments.len())
    }
}

#[derive(Default)]
struct Name {
    parts: Vec<Part>,
    root: Option<Root>,
    predefined: bool,
    ranks: Vec<usize>,
}

struct Directive<'a> {
    site: Site<'a>,
    scope: usize,
    global: bool,
    is_static: bool,
    alias: Option<String>,
    name: Name,
}

struct Base {
    scope: usize,
    name: Result<String, String>,
}

struct Receiver {
    prefix: String,
    ty: Name,
}

struct Method<'a> {
    site: Site<'a>,
    owner: usize,
    extension: Option<usize>,
    scope: usize,
    is_static: bool,
    is_public: bool,
    result: Name,
    parameters: Vec<(String, Name)>,
}

#[derive(Default)]
pub struct Declarations<'a> {
    pub types: Vec<Definition<'a>>,
    pub imports: Vec<Import<'a>>,
    /// All ordinary methods named Main in source order, including nonstatic ones.
    pub mains: Vec<Main<'a>>,
    pub globals: Vec<Site<'a>>,
    pub extensions: Vec<Extension<'a>>,
    files: HashMap<&'a str, FileScope<'a>>,
    misplaced: Option<Site<'a>>,
    // Primary constructor parameters can shadow a type in another part.
    // None means a parameter list could not be classified.
    primary: HashMap<usize, Option<HashSet<String>>>,
    entry_plan: Option<entries::Plan<'a>>,
    // Source class edges established by the entry projection.
    superclasses: HashMap<usize, usize>,
    entry_base_errors: HashMap<usize, Vec<String>>,
    errors: Diagnostics<'a>,
    scopes: Vec<Scope>,
    symbols: Vec<Symbol>,
    // Intern the complete import identity. The same original definition
    // can introduce different nested types through different constructions.
    open_ids: HashMap<Target, usize>,
    opens: Vec<Symbol>,
    references: HashMap<String, usize>,
    index: HashMap<String, usize>,
    keys: Vec<String>,
    local: HashMap<usize, HashMap<String, usize>>,
    nested: HashMap<u64, HashMap<String, usize>>,
    signatures: Vec<members::Pending>,
    extension_signatures: Vec<static_extensions::Pending>,
    bases: HashMap<usize, Vec<Base>>,
    restricted: HashSet<usize>,
    directives: Vec<Directive<'a>>,
    methods: Vec<Method<'a>>,
    receivers: Vec<(Site<'a>, usize, usize, Receiver)>,
}

impl fmt::Debug for Declarations<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Declarations")
            .field("types", &self.types)
            .field("imports", &self.imports)
            .field("mains", &self.mains)
            .field("globals", &self.globals)
            .field("extensions", &self.extensions)
            .finish_non_exhaustive()
    }
}

/// Each part keeps its own import scope, including parts with the same owner.
#[derive(Default)]
struct FileScope<'a> {
    text: &'a str,
    parts: HashMap<usize, (usize, usize)>,
    directives: HashMap<usize, usize>,
    locals: std::sync::OnceLock<Result<HashSet<String>, String>>,
}

fn qualify(parent: &str, child: &str) -> String {
    if parent.is_empty() {
        child.to_owned()
    } else {
        format!("{parent}.{child}")
    }
}

fn key(name: &str, arity: usize) -> String {
    if arity == 0 {
        name.to_owned()
    } else {
        format!("{name}`{arity}")
    }
}

fn escaped(name: &str) -> String {
    // Reserved words require verbatim spelling in CSharpErrorMessageFormat.
    if matches!(
        name,
        "abstract"
            | "as"
            | "base"
            | "bool"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "checked"
            | "class"
            | "const"
            | "continue"
            | "decimal"
            | "default"
            | "delegate"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "event"
            | "explicit"
            | "extern"
            | "false"
            | "finally"
            | "fixed"
            | "float"
            | "for"
            | "foreach"
            | "goto"
            | "if"
            | "implicit"
            | "in"
            | "int"
            | "interface"
            | "internal"
            | "is"
            | "lock"
            | "long"
            | "namespace"
            | "new"
            | "null"
            | "object"
            | "operator"
            | "out"
            | "override"
            | "params"
            | "private"
            | "protected"
            | "public"
            | "readonly"
            | "ref"
            | "return"
            | "sbyte"
            | "sealed"
            | "short"
            | "sizeof"
            | "stackalloc"
            | "static"
            | "string"
            | "struct"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "uint"
            | "ulong"
            | "unchecked"
            | "unsafe"
            | "ushort"
            | "using"
            | "virtual"
            | "void"
            | "volatile"
            | "while"
    ) {
        format!("@{name}")
    } else {
        name.to_owned()
    }
}

fn display_path(path: &str) -> String {
    path.split('.').map(escaped).collect::<Vec<_>>().join(".")
}

fn display(name: &str, parameters: &[String]) -> String {
    if parameters.is_empty() {
        name.to_owned()
    } else {
        format!("{name}<{}>", parameters.join(", "))
    }
}

impl<'a> Declarations<'a> {
    fn error(&mut self, site: Site<'a>, detail: impl Into<String>) {
        self.errors.0.push(Diagnostic {
            site,
            detail: detail.into(),
        });
    }

    fn insert(&mut self, symbol: Symbol) {
        self.index.insert(symbol.key.clone(), self.symbols.len());
        self.symbols.push(symbol);
    }

    fn namespace(&mut self, site: Site<'a>, mut path: &str) {
        while !path.is_empty() {
            if let Some(&i) = self.index.get(path) {
                if !matches!(self.symbols[i].target, Target::Namespace(_)) {
                    self.error(site, format!("namespace conflicts with type {path}"));
                }
                break;
            }
            self.insert(Symbol {
                via_alias: false,
                key: path.into(),
                display: display_path(path),
                target: Target::Namespace(path.into()),
            });
            path = path.rsplit_once('.').map_or("", |(p, _)| p);
        }
    }
}

/// Use the caller's ordered selection and implicit global import tree.
/// References are distinct visible top-level metadata type names with CLR
/// arity, e.g. System.String. The caller owns reference completeness.
/// No partial result escapes a failed declaration or signature binding.
pub fn declarations<'a>(
    sources: &[Source<'a>],
    implicit_usings: &str,
    references: &[&str],
) -> Result<Declarations<'a>, Diagnostics<'a>> {
    query(sources, implicit_usings, references, None)
}

fn query<'a>(
    sources: &[Source<'a>],
    implicit_usings: &str,
    references: &[&str],
    entry_plan: Option<entries::Plan<'a>>,
) -> Result<Declarations<'a>, Diagnostics<'a>> {
    let mut c = Declarations {
        entry_plan,
        ..Declarations::default()
    };
    let mut paths = HashMap::new();
    let meta = Site {
        path: "<references>",
        byte: 0,
    };
    for &name in references {
        if name.is_empty() || c.index.contains_key(name) {
            c.error(meta, format!("invalid or duplicate metadata type {name}"));
            continue;
        }
        if let Some((ns, _)) = name.rsplit_once('.') {
            c.namespace(meta, ns);
        }
        c.references.insert(name.to_owned(), c.symbols.len());
        c.insert(Symbol {
            via_alias: false,
            key: name.into(),
            display: display_path(name.split_once('`').map_or(name, |(p, _)| p)),
            target: Target::Metadata(name.into()),
        });
    }
    c.scopes.push(Scope::default());
    let mut parser = syntax::parser().map_err(|e| {
        Diagnostics(vec![Diagnostic {
            site: meta,
            detail: e.message,
        }])
    })?;
    for (i, source) in sources.iter().enumerate() {
        if paths.insert(source.relative_path, i).is_some()
            || source.relative_path.is_empty()
            || source.relative_path == "ImplicitUsings.g.cs"
        {
            c.error(
                Site {
                    path: source.relative_path,
                    byte: 0,
                },
                "duplicate, reserved or empty source path",
            );
        }
        if c.entry_plan.is_none() {
            c.files.insert(
                source.relative_path,
                FileScope {
                    text: source.text,
                    ..Default::default()
                },
            );
        }
        c.parse(&mut parser, source.relative_path, source.text, false);
    }
    c.parse(&mut parser, "ImplicitUsings.g.cs", implicit_usings, true);
    c.finish_visibility();
    if let Some(plan) = &c.entry_plan {
        plan.finish_access(&mut c.restricted);
    }
    let pending = c.bind_imports();
    if let Some(plan) = c.entry_plan.take() {
        plan.bind(&mut c, pending);
    } else {
        c.bind_members(|_| {});
        c.bind_member_signatures();
    }
    if c.errors.0.is_empty() {
        c.imports.sort_by_key(|i| (paths[i.site.path], i.site.byte));
        Ok(c)
    } else {
        c.errors.0.sort_by_key(|d| {
            (
                paths.get(d.site.path).copied().unwrap_or(usize::MAX),
                d.site.byte,
            )
        });
        Err(c.errors)
    }
}

#[derive(Debug)]
pub struct Extension<'a> {
    /// Grouping IDs occupy a separate range after the source definitions.
    pub id: u64,
    pub qualified_name: String,
    pub site: Site<'a>,
    pub container: u64,
    pub receiver: Target,
}

/// An individual name query. Only a source target (possibly constructed)
/// contributes an original definition to the census. A method and its
/// qualifier are separate queries, including on an ambiguous invocation.
#[derive(Debug, PartialEq, Eq)]
pub enum NameBinding<'a> {
    Declaration,
    Namespace(String),
    Type(Target),
    Alias(Target),
    Method(StaticBinding<'a>),
}
