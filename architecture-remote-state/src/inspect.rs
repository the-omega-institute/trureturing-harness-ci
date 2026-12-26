use crate::{
    policy::{self, Git},
    syntax::*,
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fmt,
};
use tree_sitter::Node;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub operation: String,
    pub message: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}: early-feedback shape match, not a remote-unreachability proof: {}",
            self.path, self.line, self.operation, self.message
        )
    }
}

fn method(mut n: Node<'_>) -> Option<Node<'_>> {
    while let Some(parent) = n.parent() {
        match parent.kind() {
            "method_declaration"
            | "constructor_declaration"
            | "destructor_declaration"
            | "operator_declaration"
            | "conversion_operator_declaration" => return Some(parent),
            _ => n = parent,
        }
    }
    None
}

fn call_name<'a>(source: &'a str, n: Node<'_>) -> Cow<'a, str> {
    n.child_by_field_name("function")
        .map_or("".into(), |f| invocation_name(source, f))
}

fn creates(source: &str, n: Node<'_>, wanted: &str) -> bool {
    n.kind() == "object_creation_expression"
        && n.child_by_field_name("type")
            .is_some_and(|t| name(source, t) == wanted)
}

fn tool(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, file)| file)
}

fn repository_url(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    policy::repository_url(
        host == "api.github.com",
        host == "gitlab.com",
        host.ends_with(".github.com"),
        url.path().starts_with("/api/"),
    )
}

// Scope is syntactic, not flow-sensitive. A later declaration can supply an
// initializer, and a local function shares the enclosing method's scope.
#[derive(Default)]
struct Scope<'s, 't> {
    variables: HashMap<Cow<'s, str>, Vec<Node<'t>>>,
    calls: Vec<Node<'t>>,
}

impl<'s, 't> Scope<'s, 't> {
    fn collect(source: &'s str, root: Node<'t>) -> Self {
        let mut scope = Self::default();
        walk(root, |node| match node.kind() {
            "variable_declarator" => scope
                .variables
                .entry(name(source, node))
                .or_default()
                .push(node),
            "invocation_expression" => scope.calls.push(node),
            _ => {}
        });
        scope
    }

    fn variables(&self, id: &str) -> impl Iterator<Item = Node<'t>> {
        self.variables.get(id).into_iter().flatten().copied()
    }

    fn follows(&self, source: &str, first: Node<'t>, gateway: bool) -> bool {
        let mut stack = vec![first];
        let mut seen = HashSet::new();
        while let Some(mut node) = stack.pop() {
            if gateway {
                while node.kind() == "parenthesized_expression" {
                    let Some(inner) = expression(node) else { break };
                    node = inner;
                }
                if creates(source, node, "GitRepositoryGateway")
                    && arguments(node)
                        .first()
                        .is_some_and(|arg| self.follows(source, *arg, false))
                {
                    return true;
                }
            } else {
                let mut found = false;
                walk(node, |n| {
                    if n.kind() == "invocation_expression"
                        && call_name(source, n) == "FindRoot"
                        && receiver(n)
                            .is_some_and(|r| name(source, r).ends_with("RepositoryLayout"))
                    {
                        found = true
                    }
                });
                if found {
                    return true;
                }
            }
            if node.kind() == "identifier" {
                let id = name(source, node);
                if seen.insert(id.clone()) {
                    stack.extend(self.variables(&id).filter_map(initializer));
                }
            }
        }
        false
    }

    fn client(&self, source: &str, node: Node<'_>) -> bool {
        creates(source, node, "HttpClient")
            || (node.kind() == "identifier"
                && self.variables(&name(source, node)).any(|v| {
                    v.parent().is_some_and(|decl| {
                        decl.kind() == "variable_declaration"
                            && (decl
                                .child_by_field_name("type")
                                .is_some_and(|t| name(source, t) == "HttpClient")
                                || initializer(v)
                                    .is_some_and(|init| creates(source, init, "HttpClient")))
                    })
                }))
    }
}

struct Inspection<'a> {
    path: &'a str,
    source: &'a str,
    findings: Vec<Finding>,
}

impl Inspection<'_> {
    fn add(&mut self, n: Node<'_>, op: &str, msg: &str) {
        self.findings.push(Finding {
            path: self.path.to_owned(),
            line: n.start_position().row + 1,
            operation: op.to_owned(),
            message: msg.to_owned(),
        });
    }

    fn git(&mut self, n: Node<'_>, args: &[Option<String>]) {
        let command = args.first().and_then(Option::as_deref);
        let tail = args
            .iter()
            .skip(1)
            .map(|a| a.as_deref().map(str::as_bytes))
            .collect::<Vec<_>>();
        match policy::git(command.map(str::as_bytes), &tail) {
            Git::Unknown => self.add(
                n,
                "git command",
                "real checkout git command is not statically known",
            ),
            Git::Contact => self.add(
                n,
                &format!("git {}", command.unwrap_or_default()),
                "real checkout command contacts a repository remote",
            ),
            Git::Revision => self.add(
                n,
                "disallowed revision",
                &format!(
                    "git {} resolves a revision that is not head or base (HEAD or HEAD^1)",
                    command.unwrap_or_default()
                ),
            ),
            Git::Ignore => {}
        }
    }

    fn call<'t>(&mut self, n: Node<'t>, scope: &Scope<'_, 't>) {
        let s = self.source;
        let method = call_name(s, n);
        let recv = receiver(n);
        let args = arguments(n);
        let first = || args.first().and_then(|&a| literal(s, a));
        use policy::{Call, Process};
        match policy::classify(method.as_bytes(), args.len()) {
            Call::Read => {
                if policy::gateway_read(
                    recv.is_some_and(|r| scope.follows(s, r, true)),
                    first().as_deref().map(str::as_bytes),
                ) {
                    self.add(
                        n,
                        "disallowed revision",
                        "real checkout revision is not head or base (HEAD or HEAD^1)",
                    );
                }
            }
            Call::Topology if recv.is_some_and(|r| scope.follows(s, r, true)) => {
                self.add(
                    n,
                    "remote API",
                    "real checkout topology inspection calls git ls-remote",
                );
            }
            Call::RunGit if scope.follows(s, args[0], false) => {
                self.git(
                    n,
                    &args[1..].iter().map(|&a| literal(s, a)).collect::<Vec<_>>(),
                );
            }
            Call::Run if recv.is_some_and(|r| name(s, r) == "BoundedProcessRunner") => {
                let Some(exe) = first() else { return };
                let list = strings(s, args[1]);
                let values = list.as_deref().unwrap_or_default();
                let cli = policy::github_cli(
                    list.is_some(),
                    values.is_empty(),
                    values.first().and_then(Option::as_deref).map(str::as_bytes),
                );
                let checkout = args.get(2).is_some_and(|&r| scope.follows(s, r, false));
                let api = values.iter().flatten().any(|u| repository_url(u));
                match policy::process(tool(&exe).as_bytes(), checkout, cli, api) {
                    Process::Git => self.git(n, values),
                    Process::Gh => self.add(
                        n,
                        "remote API",
                        "test invokes GitHub CLI against live repository state",
                    ),
                    Process::Download => self.add(
                        n,
                        "remote API",
                        "test process queries a live repository API",
                    ),
                    Process::Ignore => {}
                }
            }
            Call::Http => {
                let target = first();
                if policy::query(
                    method.as_bytes(),
                    recv.is_some_and(|r| scope.client(s, r)),
                    target.is_some(),
                    target.as_deref().is_some_and(repository_url),
                ) {
                    self.add(
                        n,
                        "remote API",
                        "test HTTP query is not proven independent of live repository state",
                    );
                }
            }
            _ => {}
        }
    }

    fn start_info<'t>(&mut self, var: Node<'t>, creation: Node<'t>, scope: &Scope<'_, 't>) {
        let s = self.source;
        let ctor = arguments(creation);
        if !ctor
            .first()
            .and_then(|&n| literal(s, n))
            .is_some_and(|exe| tool(&exe) == "git")
        {
            return;
        }
        let Some(init) = creation.child_by_field_name("initializer") else {
            return;
        };
        if !children(init).into_iter().any(|item| {
            item.kind() == "assignment_expression"
                && item
                    .child_by_field_name("left")
                    .is_some_and(|l| l.kind() == "identifier" && name(s, l) == "WorkingDirectory")
                && item
                    .child_by_field_name("right")
                    .is_some_and(|r| scope.follows(s, r, false))
        }) {
            return;
        }
        let id = name(s, var);
        let mut args = ctor
            .into_iter()
            .skip(1)
            .map(|a| literal(s, a))
            .collect::<Vec<_>>();
        for &call in &scope.calls {
            if call_name(s, call) == "Add"
                && let Some(access) = receiver(call)
                && access.kind() == "member_access_expression"
                && name(s, access) == "ArgumentList"
                && access
                    .child_by_field_name("expression")
                    .is_some_and(|e| e.kind() == "identifier" && name(s, e) == id)
            {
                args.extend(arguments(call).into_iter().map(|a| literal(s, a)));
            }
        }
        self.git(creation, &args);
    }
}

/// Inspect inert C# syntax. Return diagnostics first, then invocation findings,
/// then ProcessStartInfo findings. No executable or URL is ever invoked.
pub fn inspect(path: &str, source: &str) -> Vec<Finding> {
    let source = source
        .replace("\r\n", "\n")
        .replace(['\r', '\u{85}', '\u{2028}', '\u{2029}'], "\n");
    let tree = match parse(&source) {
        Ok(tree) => tree,
        Err((line, message)) => {
            return vec![Finding {
                path: path.into(),
                line,
                operation: "unrecognized C#".into(),
                message,
            }];
        }
    };
    let root = tree.root_node();
    let mut out = Inspection {
        source: &source,
        path,
        findings: vec![],
    };
    let mut calls = Vec::new();
    let mut starts = Vec::new();
    let mut regions = 0;
    let first = first_token(root);
    walk(root, |n| {
        if matches!(
            n.kind(),
            "raw_string_literal" | "interpolated_string_expression"
        ) && let Err((line, message)) = raw_lines(&source, n, |_| {})
        {
            out.findings.push(Finding {
                path: path.to_owned(),
                line,
                operation: "unrecognized C#".into(),
                message: message.into(),
            });
        }
        if matches!(n.kind(), "preproc_define" | "preproc_undef")
            && !policy::symbol_position(n.start_byte(), first)
        {
            out.add(
                n,
                "unrecognized C#",
                "CS1032: Cannot define or undefine preprocessor symbols after first token in file",
            );
        }
        if matches!(n.kind(), "preproc_region" | "preproc_endregion") {
            match region(regions, 0, n.kind() == "preproc_region") {
                Ok(next) => regions = next,
                Err(message) => out.add(n, "unrecognized C#", message),
            }
        }
        if n.is_error()
            || n.is_missing()
            || matches!(
                n.kind(),
                "preproc_error"
                    | "preproc_if"
                    | "preproc_else"
                    | "preproc_endif"
                    | "preproc_invalid"
            )
        {
            out.add(
                n,
                "unrecognized C#",
                &format!("C# syntax error at {}", n.kind()),
            );
        }
        if n.kind() == "invocation_expression" {
            calls.push(n)
        }
        if n.kind() == "variable_declarator"
            && let Some(value) = initializer(n)
            && creates(&source, value, "ProcessStartInfo")
            && let Some(m) = method(n)
        {
            starts.push((n, value, m));
        }
    });
    if regions != 0 {
        out.findings.push(Finding {
            path: path.to_owned(),
            line: source.lines().count().max(1),
            operation: "unrecognized C#".into(),
            message: UNCLOSED.into(),
        });
    }
    let mut scopes = HashMap::new();
    for call in calls {
        let m = method(call).unwrap_or(root);
        let scope = scopes
            .entry(m.id())
            .or_insert_with(|| Scope::collect(&source, m));
        out.call(call, scope);
    }
    for (var, value, m) in starts {
        let scope = scopes
            .entry(m.id())
            .or_insert_with(|| Scope::collect(&source, m));
        out.start_info(var, value, scope);
    }
    out.findings
}
