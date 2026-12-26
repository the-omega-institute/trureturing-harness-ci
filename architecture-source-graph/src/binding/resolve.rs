//! Resolve imports outside-in, after every source declaration is known.
//! A using target cannot depend on its siblings. A failed qualification
//! cannot retry a less local first component.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lookup {
    Ordinary,
    Import,
    Site { primary: bool, explicit: bool },
}

// In a block, conditional directives can be siblings of the statement.
// Pair them in source order even across syntax scopes. The grammar only
// exposes syntax for the first arm and keeps alternatives as opaque text.
fn excluded_regions(
    source: Source<'_>,
    root: tree_sitter::Node<'_>,
) -> Option<Vec<(usize, usize)>> {
    let mut excluded = Vec::new();
    if !source.text.contains('#') {
        return Some(excluded);
    }
    let mut guards = Vec::new();
    let mut cursor = root.walk();
    loop {
        let n = cursor.node();
        match n.kind() {
            "preproc_if" => {
                let known_true = n.child_by_field_name("unexpected").is_none()
                    && n.child_by_field_name("condition").is_some_and(|c| {
                        c.kind() == "boolean_literal"
                            && source.text.get(c.byte_range()) == Some("true")
                    });
                guards.push((!known_true).then_some(n.start_byte()));
            }
            "preproc_else" | "preproc_elif" => {
                guards.last_mut()?.get_or_insert(n.start_byte());
            }
            "preproc_endif" => {
                if n.child_by_field_name("unexpected").is_some() {
                    return None;
                }
                if let Some(start) = guards.pop()? {
                    excluded.push((start, n.end_byte()));
                }
            }
            "preproc_invalid" => return None,
            _ => {}
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return guards.is_empty().then_some(excluded);
            }
        }
    }
}

const SPECIAL: &[(&str, &str)] = &[
    ("string", "System.String"),
    ("int", "System.Int32"),
    ("void", "System.Void"),
    ("bool", "System.Boolean"),
    ("char", "System.Char"),
    ("object", "System.Object"),
    ("long", "System.Int64"),
    ("short", "System.Int16"),
    ("double", "System.Double"),
    ("float", "System.Single"),
    ("decimal", "System.Decimal"),
    ("uint", "System.UInt32"),
    ("ulong", "System.UInt64"),
    ("ushort", "System.UInt16"),
    ("byte", "System.Byte"),
    ("sbyte", "System.SByte"),
];

fn metadata(s: &Symbol, key: &str) -> bool {
    matches!(&s.target, Target::Metadata(k) if k == key)
}

impl Symbol {
    fn require_type(self) -> Result<Self, String> {
        if matches!(self.target, Target::Namespace(_)) {
            return Err(format!("expected type, found namespace {}", self.key));
        }
        Ok(self)
    }

    // Construct each segment before looking up the next member. The index
    // key stays on the definition, while the target carries substitutions.
    fn apply(
        mut self,
        inputs: impl Iterator<Item = Result<Symbol, String>>,
    ) -> Result<Self, String> {
        let mut types = Vec::new();
        let mut names = Vec::new();
        let mut errors = Vec::new();
        for input in inputs {
            match input {
                Ok(t) if metadata(&t, "System.Void") => errors.push("void type argument".into()),
                Ok(t) => {
                    types.push(t.target);
                    names.push(t.display);
                }
                Err(e) => errors.push(e),
            }
        }
        if !errors.is_empty() {
            return Err(errors.join(", "));
        }
        let base = match self.target.original_definition() {
            Target::Source(_) => {
                self.display
                    .rsplit_once('<')
                    .ok_or("missing generic parameters")?
                    .0
            }
            Target::Metadata(_) => self.display.as_str(),
            _ => return Err(format!("expected generic type {}", self.key)),
        };
        self.display = display(base, &names);
        match &mut self.target {
            Target::Constructed { arguments, .. } => *arguments = types,
            _ => {
                self.target = Target::Constructed {
                    definition: Box::new(self.target),
                    containing: None,
                    arguments: types,
                }
            }
        }
        Ok(self)
    }
}

impl Declarations<'_> {
    /// Positive evidence for an individual type name in a selected file.
    /// Supply a node from this exact source buffer. An error provides no
    /// evidence either way. Path eligibility belongs to the census.
    pub fn type_witness(
        &self,
        source: Source<'_>,
        node: tree_sitter::Node<'_>,
    ) -> Result<u64, String> {
        use parse::TypeUse::*;
        let file = self
            .files
            .get(source.relative_path)
            .filter(|f| std::ptr::eq(f.text, source.text))
            .ok_or("unknown or replaced witness source")?;
        if self.misplaced.is_some()
            || node.kind() != "identifier"
            || source.text.get(node.byte_range()).is_none()
        {
            return Err("invalid witness site".into());
        }
        let (head, position) = parse::type_use(source, node)?;
        let expression = matches!(position, Receiver(_) | Pattern(_));
        let mut routine = false;
        let mut root = node;
        let mut part = None;
        while let Some(parent) = root.parent() {
            root = parent;
            match root.kind() {
                "class_declaration" | "record_declaration" if part.is_none() => {
                    part = Some(
                        *file
                            .parts
                            .get(&root.start_byte())
                            .ok_or("unknown type part")?,
                    );
                }
                "method_declaration" | "constructor_declaration" if part.is_none() => {
                    if root.child_by_field_name("type_parameters").is_some()
                        || root.child_by_field_name("body").is_none()
                    {
                        return Err("unsupported routine".into());
                    }
                    routine = true;
                }
                "struct_declaration"
                | "interface_declaration"
                | "extension_declaration"
                | "enum_declaration"
                | "delegate_declaration"
                | "local_function_statement"
                | "lambda_expression"
                | "anonymous_method_expression"
                | "query_expression"
                | "attribute"
                | "preproc_if"
                | "preproc_elif"
                | "preproc_else" => return Err("unsupported witness scope".into()),
                _ => {}
            }
        }
        if root.kind() != "compilation_unit"
            || root.has_error()
            || root.end_byte() != source.text.len()
        {
            return Err("invalid witness tree".into());
        }
        let (scope, owner) = part.ok_or("expected a declaring type")?;
        if !matches!(position, Field) && !routine {
            return Err("expected a method or constructor".into());
        }
        let locals = file
            .locals
            .get_or_init(|| parse::local_names(source, root))
            .as_ref()
            .map_err(Clone::clone)?;
        let outer = self.types[owner].enclosing;
        self.witness_scope(owner, &head, expression, matches!(position, Field))?;
        // Bound the search to the immediate namespace. In particular,
        // an outer using static is never used as proof of a missing value.
        let here = &self.scopes[scope];
        if here.prefix.is_empty()
            || self.alias(scope, &head).is_some()
            || matches!(
                head.as_str(),
                "var" | "dynamic" | "nint" | "nuint" | "field" | "_" | "unmanaged" | "notnull"
            )
        {
            return Err("expected a direct namespace type or self field".into());
        }
        let target = if matches!(position, Field) {
            let parent = outer.ok_or("expected nested field owner")?;
            self.nested_type(parent, &head)
        } else {
            self.get(scope, &qualify(&here.prefix, &head))
        };
        let Some(Symbol {
            target: Target::Source(id),
            ..
        }) = target
        else {
            return Err("missing source type".into());
        };
        let def = &self.types[*id as usize];
        let (target, exact) = match position {
            Field => (*id, *id == owner as u64),
            Parameter => (*id, def.kind == "interface_declaration"),
            Receiver(name) => (
                *id,
                def.members.iter().any(|m| {
                    m.name == name
                        && matches!(
                            m.kind.as_str(),
                            "enum_member_declaration" | "method_declaration"
                        )
                }),
            ),
            Construction(name) | Pattern(name) => {
                let Some(Symbol {
                    target: Target::Source(child),
                    ..
                }) = self.nested_type(*id, &name)
                else {
                    return Err("unresolved nested type".into());
                };
                let unique = def.members.iter().filter(|m| m.name == name).count() == 1;
                (
                    *child,
                    unique && !self.restricted.contains(&(*child as usize)) && !def.has_bases,
                )
            }
        };
        policy::witness_target(target, exact, expression, locals.contains(&head))
            .ok_or_else(|| "uncertain type reference".into())
    }

    fn witness_scope(
        &self,
        owner: usize,
        head: &str,
        expression: bool,
        self_field: bool,
    ) -> Result<(), String> {
        let outer = self.types[owner].enclosing;
        // Check every part. Only an implemented interface or the direct
        // enclosing record without further bases can be skipped here.
        let mut current = Some(owner as u64);
        while let Some(id) = current {
            let def = &self.types[id as usize];
            if !def.parameters.is_empty()
                || self.nested_type(id, head).is_some() && !(self_field && Some(id) == outer)
                || !matches!(
                    def.kind.as_str(),
                    "class_declaration" | "record_declaration"
                )
            {
                return Err("unsupported containing or nested type".into());
            }
            if expression
                && (def
                    .members
                    .iter()
                    .any(|m| m.name == head || m.kind == "extension_declaration")
                    || self
                        .primary
                        .get(&(id as usize))
                        .is_some_and(|p| p.as_ref().is_none_or(|names| names.contains(head))))
            {
                return Err("value or member shadows witness".into());
            }
            if let Some(bases) = self.bases.get(&(id as usize)) {
                for base in bases {
                    let syntax = base.syntax.as_ref().ok_or("unsupported base syntax")?;
                    let symbol =
                        self.ty(syntax, base.scope, def.enclosing.map(|e| e as usize), false)?;
                    let interface = match symbol.target.original_definition() {
                        Target::Metadata(k) => self
                            .references
                            .get(k)
                            .is_some_and(|slot| self.interfaces.contains(slot)),
                        Target::Source(i) => {
                            self.types[*i as usize].kind == "interface_declaration"
                        }
                        _ => false,
                    };
                    let base_record = match symbol.target {
                        Target::Source(i)
                            if self.types[i as usize].kind == "record_declaration"
                                && !self.types[i as usize].has_bases =>
                        {
                            Some(i)
                        }
                        _ => None,
                    };
                    if !policy::witness_base(
                        interface,
                        def.kind == "record_declaration",
                        base_record,
                        def.enclosing,
                    ) {
                        return Err("unresolved inherited scope".into());
                    }
                }
            }
            current = def.enclosing;
        }
        Ok(())
    }
}

impl Target {
    fn is_string_array(&self) -> bool {
        let mut current = self;
        let mut layers = 0;
        while let Target::Array { element, .. } = current {
            layers += 1;
            current = element;
        }
        policy::string_array(
            matches!(current, Target::Metadata(k) if k == "System.String"),
            layers,
        )
    }
}

impl<'a> Declarations<'a> {
    // Alias declarations still participate in conflicts even when the
    // target is hidden from an ordinary lookup in a different source.
    fn alias(&self, scope: usize, head: &str) -> Option<&Alias> {
        self.scopes[scope].aliases.get(head).or_else(|| {
            (self.scopes[scope].parent == Some(0))
                .then(|| self.scopes[0].aliases.get(head))
                .flatten()
        })
    }

    fn alias_visible(&self, scope: usize, alias: &Alias) -> bool {
        // The named definition determines lookup. A file-local argument
        // of an ordinary type remains bound to its original symbol.
        let local = matches!(alias.symbol.target.original_definition(),
            Target::Source(id) if self.types[*id as usize].file_scope.is_some());
        policy::alias_visible(local, alias.source, self.scopes[scope].source)
    }

    // A simple class base is resolved in the part that declares it, even
    // when every type in the signature is a predefined keyword.
    fn check_bases(&self, id: usize, lookup: Option<&str>) -> Result<(), String> {
        if let Some(errors) = self.entry_base_errors.get(&id) {
            return Err(errors.join(", "));
        }
        let Some(bases) = self.bases.get(&id) else {
            return Ok(());
        };
        let t = &self.types[id];
        if t.enclosing.is_some() || t.kind != "class_declaration" {
            return Err(format!("unsupported bases of {}", t.qualified_name));
        }
        for Base { scope, name, .. } in bases {
            let name = name
                .as_ref()
                .map_err(|e| format!("unsupported base of {} ({e})", t.qualified_name))?;
            let bound = self.lookup(*scope, None, name, Lookup::Ordinary)?;
            if matches!(bound.target, Target::Namespace(_)) || bound.target == Target::Source(t.id)
            {
                return Err(format!("invalid base {name} of {}", t.qualified_name));
            }
            // Interfaces implemented by a class do not supply inherited
            // nested types. Other bases require an inheritance query.
            if let Some(head) = lookup
                && !matches!(bound.target, Target::Source(i) if self.types[i as usize].kind == "interface_declaration")
            {
                return Err(format!(
                    "inherited lookup required for {head} through {name}"
                ));
            }
        }
        Ok(())
    }

    fn lookup(
        &self,
        mut scope: usize,
        declaring: Option<usize>,
        head: &str,
        context: Lookup,
    ) -> Result<Symbol, String> {
        let mut owner = declaring;
        while let Some(id) = owner {
            let t = &self.types[id];
            if let Some(ordinal) = t.parameters.iter().position(|p| p == head) {
                return Ok(Symbol {
                    via_alias: false,
                    key: head.into(),
                    display: escaped(head),
                    target: Target::Parameter {
                        owner: t.id,
                        ordinal,
                    },
                });
            }
            // A primary parameter sees its type parameters, then the
            // containing scope. Its own members and bases are not in scope.
            if policy::skip_body(
                matches!(context, Lookup::Site { primary: true, .. }),
                declaring,
                id,
            ) {
                owner = t.enclosing.map(|i| i as usize);
                continue;
            }
            if let Some(found) = self.nested_type(id as u64, head) {
                // A bare nested type inside a generic owner would need
                // the enclosing type arguments from the declaration scope.
                let mut parent = Some(id);
                while let Some(i) = parent {
                    let owner = &self.types[i];
                    if !owner.parameters.is_empty() {
                        return Err(format!("implicit generic owner of {head}"));
                    }
                    parent = owner.enclosing.map(|i| i as usize);
                }
                return Ok(found.clone());
            }
            self.check_bases(id, Some(head))?;
            // A class does not inherit nested types from its interfaces.
            let mut parent = id;
            while let Some(&base) = self.superclasses.get(&parent) {
                if let Some(found) = self.nested_type(base as u64, head) {
                    return Ok(found.clone());
                }
                parent = base;
            }
            owner = t.enclosing.map(|i| i as usize);
        }
        let mut siblings = context == Lookup::Import;
        loop {
            let here = &self.scopes[scope];
            let direct = self.get(scope, &qualify(&here.prefix, head));
            if !siblings {
                if let Some(alias) = self.alias(scope, head) {
                    if direct.is_some() {
                        return Err(format!("alias conflicts with {head}"));
                    }
                    if self.alias_visible(scope, alias) {
                        return Ok(Symbol {
                            via_alias: true,
                            ..alias.symbol.clone()
                        });
                    }
                }
                if let Some(found) = direct {
                    return Ok(found.clone());
                }
                let mut candidates = Vec::new();
                let global = &self.scopes[0].opens;
                let imports = here
                    .opens
                    .iter()
                    .chain(global.iter().filter(|_| here.parent == Some(0)));
                // The same member name is sought on every import. Repeated
                // occurrences of one complete owner are the same candidate.
                for &id in imports {
                    if let Some(found) = self.child(scope, &self.opens[id], head)
                        && !matches!(found.target, Target::Namespace(_))
                    {
                        candidates.push(id);
                    }
                }
                if !candidates.is_empty() {
                    let id = policy::one_symbol(&candidates)
                        .ok_or_else(|| format!("ambiguous imported type {head}"))?;
                    return self.member(scope, &self.opens[id], head);
                }
            } else if let Some(found) = direct {
                return Ok(found.clone());
            }
            let Some(parent) = here.parent.filter(|&p| p != 0) else {
                break;
            };
            // A dotted namespace declaration introduces intermediate
            // namespace levels but no extra using scopes.
            let mut ns = here.prefix.as_str();
            while let Some((p, _)) = ns.rsplit_once('.') {
                if p == self.scopes[parent].prefix {
                    break;
                }
                if let Some(found) = self.get(scope, &qualify(p, head)) {
                    return Ok(found.clone());
                }
                ns = p;
            }
            scope = parent;
            siblings = false;
        }
        Err(format!("unresolved name {head}"))
    }

    fn member(&self, scope: usize, parent: &Symbol, key: &str) -> Result<Symbol, String> {
        if matches!(
            parent.target,
            Target::Parameter { .. } | Target::Array { .. }
        ) {
            return Err(format!("unsupported qualifier {}", parent.display));
        }
        let path = qualify(&parent.key, key);
        let mut next = self
            .child(scope, parent, key)
            .ok_or_else(|| format!("unresolved name {path}"))?
            .clone();
        if matches!(parent.target, Target::Constructed { .. }) {
            let Target::Source(id) = next.target else {
                return Err(format!("unknown nested type {path}"));
            };
            let definition = &self.types[id as usize];
            let local = definition
                .qualified_name
                .rsplit('.')
                .next()
                .ok_or("missing nested name")?;
            next.display = qualify(&parent.display, local);
            next.target = Target::Constructed {
                definition: Box::new(next.target),
                containing: Some(Box::new(parent.target.clone())),
                arguments: vec![],
            };
        }
        Ok(next)
    }

    fn first(
        &self,
        n: &Name,
        scope: usize,
        owner: Option<usize>,
        context: Lookup,
    ) -> Result<Symbol, String> {
        let head = n.parts.first().ok_or("empty name")?.key();
        if n.predefined {
            let k = SPECIAL
                .iter()
                .find(|(word, _)| *word == head)
                .ok_or_else(|| format!("unsupported keyword {head}"))?
                .1;
            if !self.references.contains_key(k) {
                return Err(format!("missing predefined type {k}"));
            }
            return Ok(Symbol {
                via_alias: false,
                key: k.into(),
                display: head,
                target: Target::Metadata(k.into()),
            });
        }
        match &n.root {
            Some(Root::Global) => self
                .get(scope, &head)
                .cloned()
                .ok_or_else(|| format!("unresolved global name {head}")),
            Some(Root::Alias(alias)) => {
                let mut current = if context == Lookup::Import {
                    self.scopes[scope].parent.filter(|&p| p != 0)
                } else {
                    Some(scope)
                };
                while let Some(i) = current {
                    if let Some(prefix) = self.alias(i, alias)
                        && self.alias_visible(scope, prefix)
                    {
                        if !matches!(prefix.symbol.target, Target::Namespace(_)) {
                            return Err(format!("expected namespace alias {alias}"));
                        }
                        return self.member(scope, &prefix.symbol, &head);
                    }
                    current = self.scopes[i].parent;
                }
                Err(format!("unknown alias {alias}"))
            }
            None => self.lookup(scope, owner, &head, context),
        }
    }

    // Only a simple identifier in a type position can introduce this
    // evidence. Imports, receivers and signatures have independent rules.
    fn nested_access(&self, id: usize, owner: Option<usize>, context: Lookup) -> bool {
        let Lookup::Site { primary, explicit } = context else {
            return false;
        };
        let mut scopes = Vec::new();
        let mut current = owner;
        while let Some(index) = current {
            let ty = &self.types[index];
            if !ty.parameters.is_empty() {
                return false;
            }
            scopes.push(ty.id);
            current = ty.enclosing.map(|outer| outer as usize);
        }
        policy::nested_type_use(explicit, primary, self.types[id].enclosing, &scopes)
    }

    fn resolve(
        &self,
        n: &Name,
        scope: usize,
        owner: Option<usize>,
        context: Lookup,
        mut observe: Option<&mut dyn FnMut(&Target)>,
    ) -> Result<Symbol, String> {
        let mut s = self.first(n, scope, owner, context)?;
        for (index, part) in n.parts.iter().enumerate() {
            if index > 0 {
                s = self.member(scope, &s, &part.key())?;
            }
            if let Target::Source(id) = s.target.original_definition() {
                let mut current = Some(*id as usize);
                while let Some(i) = current {
                    if self.restricted.contains(&i) && !self.nested_access(i, owner, context) {
                        return Err(format!("restricted nested type {}", s.key));
                    }
                    current = self.types[i].enclosing.map(|i| i as usize);
                }
            }
            // Report each resolved component before application. If one
            // argument fails, its siblings still have declaration scopes.
            if let Some(report) = &mut observe {
                report(&s.target);
            }
            if !part.arguments.is_empty() {
                let arguments = part.arguments.iter().map(|arg| {
                    match &mut observe {
                        Some(report) => self.resolve(arg, scope, owner, context, Some(*report)),
                        None => self.resolve(arg, scope, owner, context, None),
                    }
                    .and_then(Symbol::require_type)
                });
                s = s.apply(arguments)?;
            }
        }
        if let Some((word, _)) = SPECIAL.iter().find(|(_, k)| metadata(&s, k)) {
            s.display = (*word).into();
        }
        if !n.ranks.is_empty() && matches!(s.target, Target::Namespace(_)) {
            return Err(format!("expected element type, found namespace {}", s.key));
        }
        if !n.ranks.is_empty() && metadata(&s, "System.Void") {
            return Err("void array element".into());
        }
        for &rank in &n.ranks {
            if rank > 32 {
                return Err("unsupported array rank".into());
            }
            s.display.push('[');
            if rank > 1 {
                s.display.push_str(&vec!["*"; rank].join(","));
            }
            s.display.push(']');
        }
        for &rank in n.ranks.iter().rev() {
            s.target = Target::Array {
                element: Box::new(s.target),
                rank,
            };
        }
        Ok(s)
    }

    pub(super) fn ty(
        &self,
        n: &Name,
        scope: usize,
        owner: Option<usize>,
        using: bool,
    ) -> Result<Symbol, String> {
        let context = if using {
            Lookup::Import
        } else {
            Lookup::Ordinary
        };
        self.resolve(n, scope, owner, context, None)
            .and_then(Symbol::require_type)
    }

    pub(super) fn signature_type(
        &self,
        n: &Name,
        scope: usize,
        owner: Option<usize>,
        observe: &mut dyn FnMut(&Target),
    ) -> Result<Symbol, String> {
        self.resolve(n, scope, owner, Lookup::Ordinary, Some(observe))
            .and_then(Symbol::require_type)
    }

    pub(super) fn import(
        &mut self,
        d: Directive<'a>,
        pending: Option<&mut Vec<usize>>,
    ) -> Result<(), String> {
        // Successful imports contribute dependencies when used. On failure
        // the constructed symbol is unavailable, so retain its resolved parts.
        let symbol = if let Some(queue) = pending {
            let start = queue.len();
            let resolved = self.resolve(
                &d.name,
                d.scope,
                None,
                Lookup::Import,
                Some(&mut |target| entries::dependencies(target, queue)),
            )?;
            queue.truncate(start);
            resolved
        } else {
            self.resolve(&d.name, d.scope, None, Lookup::Import, None)?
        };
        if d.global
            && policy::reject_global_import(d.alias.is_some(), self.contains_local(&symbol.target))
        {
            return Err("file-local type in global import".into());
        }
        let ns = matches!(symbol.target, Target::Namespace(_));
        if !policy::import_target(d.alias.is_some(), d.is_static, ns) {
            return Err(format!("invalid using target {}", symbol.key));
        }
        let destination = if d.global { 0 } else { d.scope };
        if let Some(alias) = &d.alias {
            if !self.scopes[d.scope].declared_aliases.insert(alias.clone()) {
                return Err(format!("duplicate alias {alias}"));
            }
            if let Some(prior) = self.alias(destination, alias)
                && prior.symbol.target != symbol.target
            {
                return Err(format!("conflicting alias {alias}"));
            }
            let source = self.scopes[d.scope].source;
            self.scopes[destination].aliases.insert(
                alias.clone(),
                Alias {
                    source,
                    symbol: symbol.clone(),
                },
            );
        } else {
            let id = *self
                .open_ids
                .entry(symbol.target.clone())
                .or_insert_with(|| {
                    self.opens.push(symbol.clone());
                    self.opens.len() - 1
                });
            let opens = &mut self.scopes[destination].opens;
            if !opens.contains(&id) {
                opens.push(id);
            }
        }
        if d.site.path != "ImplicitUsings.g.cs" {
            self.imports.push(Import {
                site: d.site,
                global: d.global,
                is_static: d.is_static,
                alias: d.alias,
                target: symbol.target,
            });
        }
        Ok(())
    }

    fn main_method(
        &self,
        m: Method<'a>,
        observe: &mut impl FnMut(&Target),
    ) -> Result<Main<'a>, String> {
        let mut bind = |t: &Name| self.signature_type(t, m.scope, Some(m.owner), observe);
        let bases = self.check_bases(m.owner, None);
        let result = bind(&m.result);
        let arguments: Vec<_> = m.parameters.iter().map(|(_, ty)| bind(ty)).collect();
        let mut errors = Vec::new();
        for error in bases.as_ref().err().into_iter().chain(
            std::iter::once(&result)
                .chain(&arguments)
                .filter_map(|r| r.as_ref().err()),
        ) {
            if !errors.contains(&error.as_str()) {
                errors.push(error.as_str());
            }
        }
        if !errors.is_empty() {
            return Err(errors.join(", "));
        }
        let result = result?;
        let parameters = arguments.into_iter().collect::<Result<Vec<_>, _>>()?;
        let first_is_string_array = parameters
            .first()
            .is_some_and(|p| p.target.is_string_array());
        let displays: Vec<_> = parameters
            .iter()
            .zip(&m.parameters)
            .map(|(p, (prefix, _))| format!("{prefix}{}", p.display))
            .collect();
        let (owner, qualified_name) = match m.extension {
            None => {
                let t = &self.types[m.owner];
                (t.id, &t.qualified_name)
            }
            Some(index) => {
                let id = (self.types.len() + index) as u64;
                let group = self
                    .extensions
                    .get(index)
                    .filter(|g| g.id == id)
                    .ok_or("unbound extension owner")?;
                (group.id, &group.qualified_name)
            }
        };
        let return_name = if m.result.ranks.is_empty() {
            let simple = result
                .key
                .rsplit_once('.')
                .map_or(result.key.as_str(), |(_, s)| s);
            simple.split_once('`').map_or(simple, |(s, _)| s)
        } else {
            ""
        };
        Ok(Main {
            owner,
            site: m.site,
            name: "Main".into(),
            is_static: m.is_static,
            is_public: m.is_public,
            display: format!("{qualified_name}.Main({})", displays.join(", ")),
            returns_void: metadata(&result, "System.Void") && m.result.ranks.is_empty(),
            returns_int32: metadata(&result, "System.Int32") && m.result.ranks.is_empty(),
            return_name: return_name.to_owned(),
            parameter_count: parameters.len(),
            parameter_types: parameters.into_iter().map(|p| p.target).collect(),
            return_type: result.target,
            first_is_string_array,
        })
    }

    pub(super) fn bind_imports(&mut self) -> Vec<usize> {
        let mut pending = Vec::new();
        let mut directives = std::mem::take(&mut self.directives);
        directives.sort_by_key(|d| !d.global);
        for d in directives {
            let site = d.site;
            let queue = self.entry_plan.is_some().then_some(&mut pending);
            if let Err(detail) = self.import(d, queue) {
                self.error(site, detail)
            }
        }
        pending
    }

    pub(super) fn bind_members(&mut self, mut observe: impl FnMut(&Target)) {
        for (index, (site, scope, outer, receiver)) in
            std::mem::take(&mut self.receivers).into_iter().enumerate()
        {
            match self.signature_type(&receiver.ty, scope, Some(outer), &mut observe) {
                Ok(s) => self.extensions.push(Extension {
                    id: (self.types.len() + index) as u64,
                    qualified_name: format!(
                        "{}.extension({}{})",
                        self.types[outer].qualified_name, receiver.prefix, s.display
                    ),
                    site,
                    container: outer as u64,
                    receiver: s.target,
                }),
                Err(detail) => self.error(site, detail),
            }
        }
        for m in std::mem::take(&mut self.methods) {
            let site = m.site;
            match self.main_method(m, &mut observe) {
                Ok(method) => self.mains.push(method),
                Err(detail) => self.error(site, detail),
            }
        }
    }
}

impl<'a> Declarations<'a> {
    fn value_scope_clear(&self, mut scope: usize, mut owner: Option<usize>, key: &str) -> bool {
        while let Some(id) = owner {
            let ty = &self.types[id];
            if ty.members.iter().any(|m| m.name == key)
                || self
                    .primary
                    .get(&id)
                    .is_some_and(|names| names.as_ref().is_none_or(|set| set.contains(key)))
            {
                return false;
            }
            owner = ty.enclosing.map(|i| i as usize);
        }
        loop {
            for &open in &self.scopes[scope].opens {
                match self.opens[open].target.original_definition() {
                    Target::Namespace(_) => {}
                    Target::Source(i) => {
                        let ty = &self.types[*i as usize];
                        if ty.has_bases || ty.members.iter().any(|m| m.name == key) {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            let Some(parent) = self.scopes[scope].parent else {
                return true;
            };
            scope = parent;
        }
    }

    /// Query a node from the selected source's C# tree. As in the traversal,
    /// the caller supplies the parser node and its original UTF-8 buffer.
    /// Unsupported uses are errors even in a non-production source.
    pub fn simple_name(
        &self,
        source: Source<'_>,
        node: tree_sitter::Node<'_>,
    ) -> Result<NameBinding<'a>, String> {
        use parse::Use;
        let file = self
            .files
            .get(source.relative_path)
            .filter(|file| std::ptr::eq(file.text, source.text) || file.text == source.text)
            .ok_or("unknown or changed source")?;
        if source.text.get(node.byte_range()).is_none() {
            return Err("invalid source span".into());
        }
        if let Some(site) = self.misplaced {
            return Err(format!(
                "{}: byte {}: misplaced using directive",
                site.path, site.byte
            ));
        }
        let kind = parse::use_kind(node)?;
        let mut root = node;
        let mut part = None;
        let mut in_bases = false;
        let mut in_attribute = false;
        let mut primary = false;
        let mut property_expression = false;
        while let Some(parent) = root.parent() {
            if root.kind() == "parameter_list"
                && matches!(
                    parent.kind(),
                    "class_declaration" | "struct_declaration" | "record_declaration"
                )
            {
                primary = true;
            }
            if parent.kind() == "property_declaration"
                && matches!(root.kind(), "accessor_list" | "arrow_expression_clause")
            {
                property_expression = true;
            }
            root = parent;
            if root.kind() == "attribute_list" {
                in_attribute = true;
            }
            if root.kind() == "base_list" {
                in_bases = true;
            }
            if matches!(
                root.kind(),
                "preproc_if" | "preproc_else" | "preproc_elif" | "extension_declaration"
            ) {
                return Err(format!("unsupported name scope ({})", root.kind()));
            }
            if matches!(
                root.kind(),
                "method_declaration" | "local_function_statement"
            ) && root.child_by_field_name("type_parameters").is_some()
            {
                return Err("method type parameter scope".into());
            }
            if part.is_none()
                && matches!(
                    root.kind(),
                    "class_declaration"
                        | "struct_declaration"
                        | "record_declaration"
                        | "interface_declaration"
                        | "delegate_declaration"
                        | "enum_declaration"
                )
            {
                part = file.parts.get(&root.start_byte()).copied();
            }
        }
        if root.kind() != "compilation_unit"
            || root.has_error()
            || root.end_byte() != file.text.len()
        {
            return Err("invalid source tree".into());
        }
        let segment = match kind {
            Use::Declaration => return Ok(NameBinding::Declaration),
            Use::Method(call) => return self.invocation(source, call).map(NameBinding::Method),
            Use::Type(segment) | Use::Receiver(segment) | Use::Import(segment, _) => segment,
        };
        let receiver = matches!(kind, Use::Receiver(_));
        let context = match kind {
            Use::Import(_, _) => Lookup::Import,
            _ => Lookup::Site {
                primary,
                explicit: matches!(kind, Use::Type(_))
                    && segment.kind() == "identifier"
                    && !in_bases
                    && !in_attribute
                    && recovery::check_identifier(source, segment).is_ok()
                    && file
                        .excluded_regions
                        .get_or_init(|| excluded_regions(source, root))
                        .as_ref()
                        .is_some_and(|ranges| {
                            policy::active_type_site(segment.start_byte(), ranges)
                        }),
            },
        };
        let (scope, mut owner) = if let Use::Import(_, byte) = kind {
            (
                *file.directives.get(&byte).ok_or("missing using scope")?,
                None,
            )
        } else {
            let (scope, id) = part.ok_or("missing declaring scope")?;
            (scope, Some(id))
        };
        let name = if receiver {
            parse::receiver_name(source, segment, property_expression)?
        } else {
            parse::name(source, segment)?
        };
        // Type arguments inside a base list also precede the type body.
        if in_bases && let Some(id) = owner {
            if self.types[id].enclosing.is_some() || !self.types[id].parameters.is_empty() {
                return Err("unsupported base list scope".into());
            }
            owner = None;
        }
        if receiver && name.root.is_none() {
            let head = &name.parts.first().ok_or("missing receiver")?.ident;
            let locals = file
                .locals
                .get_or_init(|| parse::local_names(source, root))
                .as_ref()
                .map_err(Clone::clone)?;
            if !policy::receiver_clear(
                locals.contains(head),
                self.value_scope_clear(scope, owner, head),
            ) {
                return Err(format!("possible value shadows {head}"));
            }
        }
        // A source or metadata type in a non-final position would require
        // value-member lookup. Do not reinterpret its members as namespaces.
        if receiver && name.parts.len() > 1 {
            let mut prefix = self.first(&name, scope, owner, context)?;
            for part in name.parts.iter().skip(1) {
                if !matches!(prefix.target, Target::Namespace(_)) {
                    return Err(format!("unsupported value qualifier {}", prefix.key));
                }
                prefix = self.member(scope, &prefix, &part.key())?;
            }
        }
        let symbol = self.resolve(&name, scope, owner, context, None)?;
        Ok(match symbol.target {
            Target::Namespace(ns)
                if receiver
                    || context == Lookup::Import
                    || segment
                        .parent()
                        .is_some_and(|p| p.kind() == "qualified_name") =>
            {
                NameBinding::Namespace(ns)
            }
            Target::Namespace(ns) => return Err(format!("expected type, found namespace {ns}")),
            Target::Parameter { .. } if receiver => return Err("type parameter receiver".into()),
            ty if symbol.via_alias => NameBinding::Alias(ty),
            ty => NameBinding::Type(ty),
        })
    }
}
