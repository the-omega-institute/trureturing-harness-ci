//! Resolve imports outside-in, after every source declaration is known.
//! A using target cannot depend on its siblings. A failed qualification
//! cannot retry a less local first component.
use super::*;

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

impl<'a> Compilation<'a> {
    fn get(&self, key: &str) -> Option<&Symbol> {
        self.index.get(key).map(|&i| &self.symbols[i])
    }

    fn alias(&self, scope: usize, head: &str) -> Option<&Symbol> {
        self.scopes[scope].aliases.get(head).or_else(|| {
            (self.scopes[scope].parent == Some(0))
                .then(|| self.scopes[0].aliases.get(head))
                .flatten()
        })
    }

    fn lookup(
        &self,
        mut scope: usize,
        mut owner: Option<usize>,
        head: &str,
        using: bool,
    ) -> Result<Symbol, String> {
        while let Some(id) = owner {
            let t = &self.output.types[id];
            if t.parameters.iter().any(|p| p == head) {
                return Err(format!("type parameter shadows {head}"));
            }
            if let Some(found) = self.get(&qualify(&self.keys[id], head)) {
                return Ok(found.clone());
            }
            // A class implementing only source interfaces has no user
            // base class from which to inherit a shadowing nested type.
            // Bind each simple base in the declaring part's own scope.
            if let Some(bases) = self.bases.get(&id) {
                if t.enclosing.is_some() || t.kind != "class_declaration" {
                    return Err(format!("inherited lookup required for {head}"));
                }
                for Base { scope, name: base } in bases {
                    let base = base
                        .as_ref()
                        .map_err(|e| format!("unsupported base for {head} ({e})"))?;
                    let bound = self.lookup(*scope, None, base, false)?;
                    if !matches!(bound.target,Target::Source(i) if self.output.types[i as usize].kind=="interface_declaration")
                    {
                        return Err(format!(
                            "inherited lookup required for {head} through {base}"
                        ));
                    }
                }
            }
            owner = t.enclosing.map(|i| i as usize);
        }
        let mut siblings = using;
        loop {
            let here = &self.scopes[scope];
            let direct = self.get(&qualify(&here.prefix, head));
            if !siblings {
                if let Some(alias) = self.alias(scope, head) {
                    if direct.is_some() {
                        return Err(format!("alias conflicts with {head}"));
                    }
                    return Ok(alias.clone());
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
                for prefix in imports {
                    if let Some(&i) = self.index.get(&qualify(prefix, head))
                        && !matches!(self.symbols[i].target, Target::Namespace(_))
                    {
                        candidates.push(i);
                    }
                }
                if !candidates.is_empty() {
                    return policy::one_symbol(&candidates)
                        .map(|i| self.symbols[i].clone())
                        .ok_or_else(|| format!("ambiguous imported type {head}"));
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
                if let Some(found) = self.get(&qualify(p, head)) {
                    return Ok(found.clone());
                }
                ns = p;
            }
            scope = parent;
            siblings = false;
        }
        Err(format!("unresolved name {head}"))
    }

    fn resolve(
        &self,
        n: &Name,
        scope: usize,
        owner: Option<usize>,
        using: bool,
    ) -> Result<Symbol, String> {
        let mut parts = n.parts.clone();
        let last = parts.last_mut().ok_or("empty name")?;
        *last = key(last, n.arguments.len());
        let mut s = if n.predefined {
            let k = SPECIAL
                .iter()
                .find(|(word, _)| *word == parts[0])
                .ok_or_else(|| format!("unsupported keyword {}", parts[0]))?
                .1;
            if !self.references.contains(k) {
                return Err(format!("missing predefined type {k}"));
            }
            Symbol {
                key: k.into(),
                display: parts[0].clone(),
                target: Target::Metadata(k.into()),
            }
        } else {
            let mut base = match n.root.as_deref() {
                Some("global") => self
                    .get(&parts[0])
                    .cloned()
                    .ok_or_else(|| format!("unresolved global name {}", parts[0]))?,
                Some(alias) => {
                    let mut current = if using {
                        self.scopes[scope].parent.filter(|&p| p != 0)
                    } else {
                        Some(scope)
                    };
                    let mut target = None;
                    while let Some(i) = current {
                        if let Some(found) = self.alias(i, alias) {
                            target = Some(found);
                            break;
                        }
                        current = self.scopes[i].parent;
                    }
                    let prefix = target.ok_or_else(|| format!("unknown alias {alias}"))?;
                    if !matches!(prefix.target, Target::Namespace(_)) {
                        return Err(format!("expected namespace alias {alias}"));
                    }
                    self.get(&qualify(&prefix.key, &parts[0]))
                        .cloned()
                        .ok_or_else(|| format!("unresolved {alias}::{}", parts[0]))?
                }
                None => self.lookup(scope, owner, &parts[0], using)?,
            };
            for part in parts.iter().skip(1) {
                let next = qualify(&base.key, part);
                base = self
                    .get(&next)
                    .ok_or_else(|| format!("unresolved name {next}"))?
                    .clone();
            }
            base
        };
        if let Target::Source(id) = s.target {
            let mut current = Some(id as usize);
            while let Some(i) = current {
                if self.restricted.contains(&i) {
                    return Err(format!("restricted nested type {}", s.key));
                }
                current = self.output.types[i].enclosing.map(|i| i as usize);
            }
        }
        if !n.arguments.is_empty() {
            let arguments = n
                .arguments
                .iter()
                .map(|t| self.ty(t, scope, owner, using).map(|a| a.display))
                .collect::<Result<Vec<_>, _>>()?;
            s.display = display(
                s.display
                    .rsplit_once('<')
                    .map_or(s.display.as_str(), |(p, _)| p),
                &arguments,
            );
        }
        if let Some((word, _)) = SPECIAL.iter().find(|(_, k)| metadata(&s, k)) {
            s.display = (*word).into();
        }
        s.display.push_str(&n.ranks);
        Ok(s)
    }

    fn ty(
        &self,
        n: &Name,
        scope: usize,
        owner: Option<usize>,
        using: bool,
    ) -> Result<Symbol, String> {
        let s = self.resolve(n, scope, owner, using)?;
        if matches!(s.target, Target::Namespace(_)) {
            return Err(format!("expected type, found namespace {}", s.key));
        }
        Ok(s)
    }

    fn import(&mut self, d: Directive<'a>) -> Result<(), String> {
        let symbol = self.resolve(&d.name, d.scope, None, true)?;
        let ns = matches!(symbol.target, Target::Namespace(_));
        if !policy::import_target(d.alias.is_some(), d.is_static, ns) {
            return Err(format!("invalid using target {}", symbol.key));
        }
        let destination = if d.global { 0 } else { d.scope };
        if let Some(alias) = &d.alias {
            if let Some(prior) = self.alias(destination, alias)
                && (prior.target != symbol.target || prior.display != symbol.display)
            {
                return Err(format!("conflicting alias {alias}"));
            }
            self.scopes[destination]
                .aliases
                .insert(alias.clone(), symbol.clone());
        } else {
            let opens = &mut self.scopes[destination].opens;
            if !opens.contains(&symbol.key) {
                opens.push(symbol.key)
            }
        }
        if d.site.path != "ImplicitUsings.g.cs" {
            self.output.imports.push(Import {
                site: d.site,
                global: d.global,
                is_static: d.is_static,
                alias: d.alias,
                target: symbol.target,
            });
        }
        Ok(())
    }

    fn main_method(&self, m: Method<'a>) -> Result<Main<'a>, String> {
        let bind = |t: &Name| self.ty(t, m.scope, Some(m.owner), false);
        let result = bind(&m.result);
        let arguments: Vec<_> = m.parameters.iter().map(bind).collect();
        let errors: Vec<_> = std::iter::once(&result)
            .chain(&arguments)
            .filter_map(|r| r.as_ref().err().map(String::as_str))
            .collect();
        if !errors.is_empty() {
            return Err(errors.join(", "));
        }
        let result = result?;
        let parameters = arguments.into_iter().collect::<Result<Vec<_>, _>>()?;
        let first_is_string_array = parameters.first().is_some_and(|p| {
            policy::string_array(
                metadata(p, "System.String"),
                m.parameters[0].ranks.matches('[').count(),
            )
        });
        let displays: Vec<_> = parameters.iter().map(|p| p.display.as_str()).collect();
        let (owner, qualified_name) = match m.extension {
            None => {
                let t = &self.output.types[m.owner];
                (t.id, &t.qualified_name)
            }
            Some(index) => {
                let id = (self.output.types.len() + index) as u64;
                let group = self
                    .output
                    .extensions
                    .get(index)
                    .filter(|g| g.id == id)
                    .ok_or("unbound extension owner")?;
                (group.id, &group.qualified_name)
            }
        };
        let return_name = if m.result.ranks.is_empty() {
            result
                .key
                .rsplit('.')
                .next()
                .unwrap()
                .split('`')
                .next()
                .unwrap()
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
            first_is_string_array,
        })
    }

    pub(super) fn bind(&mut self) {
        let mut directives = std::mem::take(&mut self.directives);
        directives.sort_by_key(|d| !d.global);
        for d in directives {
            let site = d.site;
            if let Err(detail) = self.import(d) {
                self.error(site, detail)
            }
        }
        for (index, (site, scope, outer, ty)) in
            std::mem::take(&mut self.receivers).into_iter().enumerate()
        {
            match self.ty(&ty, scope, Some(outer), false) {
                Ok(s) => self.output.extensions.push(Extension {
                    id: (self.output.types.len() + index) as u64,
                    qualified_name: format!(
                        "{}.extension({})",
                        self.output.types[outer].qualified_name, s.display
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
            match self.main_method(m) {
                Ok(method) => self.output.mains.push(method),
                Err(detail) => self.error(site, detail),
            }
        }
    }
}
