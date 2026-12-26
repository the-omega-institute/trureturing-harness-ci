//! Three independent engineering registration, Compile and topology facts.
//! Every method reopens the files used by its original assertion.
mod compile;
mod schema;
mod topology;
use crate::{
    Check, FailureKind, File, Observation, diagnostic, fail, observe, policy, projects, read,
};
use schema::{Project, Registry};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

const MANIFEST: &str = "Meta/engineering-projects.json";
const SCRIPT: &str = "tools/tests/StrataLint.ScriptTests/StrataLint.ScriptTests.csproj";
const PROOF: [&str; 2] = [
    "tools/tests/BannedApiCompileFailProof/BannedApiCompileFailProof.csproj",
    "tools/tests/CompileFailProof/CompileFailProof.csproj",
];

/// Supply the complete ordered Enumerate result, including issued entries
/// when selected, and the authenticated RegisteredSources dictionary in its
/// original order. The caller owns enumeration and repository path safety.
#[derive(Clone, Copy, Debug)]
pub struct Inputs<'a> {
    pub checkout: &'a Path,
    pub files: &'a [File<'a>],
    pub registered_sources: &'a [File<'a>],
}

#[derive(Clone, Copy)]
pub struct Method {
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    pub(crate) query: crate::dispatch::Query,
    check: fn(Inputs<'_>) -> Check,
}
impl Method {
    #[must_use]
    pub fn execute(&self, inputs: Inputs<'_>) -> Observation {
        observe(
            self.class_name,
            self.method_name,
            self.test_id,
            (self.check)(inputs),
        )
    }
}

pub const METHODS: [Method; 3] = [
    method!(
        "DependencyDirectionTests",
        "RegisteredProgramCompileInputsExcludeBlueprintDefinitions",
        "13c72fc9-998a-ff41-3611-4a66c5939242",
        compile_inputs,
        crate::dispatch::Query::Current
    ),
    method!(
        "EngineeringProjectRegistrationTests",
        "RepositoryRegistrationKeepsScriptCiExclusionAndBothProofProjects",
        "32dca3ad-29ce-953b-d5e3-331113ef3054",
        registrations,
        crate::dispatch::Query::Tracked
    ),
    method!(
        "TestProjectTopologyPolicyTests",
        "CurrentRepositoryTopologyContainsKnownDebtAndOwnedPairs",
        "03df5c62-d98c-e5f7-d4c6-b72a72040aff",
        |i| topology::evaluate(&tracked(i)?.0),
        crate::dispatch::Query::Tracked
    ),
];

#[must_use]
pub fn evaluate(inputs: Inputs<'_>) -> [Observation; 3] {
    METHODS.map(|m| m.execute(inputs))
}

type ResultOf<T> = Result<T, (FailureKind, String)>;
fn registry(manifests: &[String], paths: &HashSet<&str>) -> ResultOf<Registry> {
    // SingleOrDefault runs after materializing the entire source selection.
    let text = match manifests {
        [] => {
            return Err((
                FailureKind::UnsupportedSyntax,
                format!("missing engineering project registration: {MANIFEST}"),
            ));
        }
        [only] => only,
        _ => {
            return Err((
                FailureKind::InvalidOperation,
                "Sequence contains more than one matching element".into(),
            ));
        }
    };
    Registry::parse(text, paths).map_err(|e| (FailureKind::UnsupportedSyntax, e))
}

fn tracked(i: Inputs<'_>) -> ResultOf<(Registry, HashMap<&str, String>)> {
    let present: HashSet<_> = i.files.iter().map(|f| f.relative_path).collect();
    let additional = i
        .registered_sources
        .iter()
        .filter(|f| !present.contains(f.relative_path));
    let mut manifests = Vec::new();
    let mut projects = HashMap::new();
    let mut names = HashSet::new();
    let mut duplicate = None;
    for f in i.files.iter().chain(additional) {
        let p = f.relative_path;
        if p == MANIFEST || p.ends_with(".csproj") || p.ends_with(".cs") {
            let content = read(f.full_path)?;
            if !names.insert(p) {
                duplicate.get_or_insert(p);
            }
            if p == MANIFEST {
                manifests.push(content);
            } else if p.ends_with(".csproj") {
                projects.insert(p, content);
            }
        }
    }
    let r = registry(&manifests, &names)?;
    if let Some(path) = duplicate {
        return Err((
            FailureKind::InvalidOperation,
            format!("duplicate registered source: {path}"),
        ));
    }
    Ok((r, projects))
}

fn registrations(i: Inputs<'_>) -> Check {
    let (r, content) = tracked(i)?;
    let scripts: Vec<_> = r
        .projects
        .iter()
        .map(|p| policy::equal(p.path.as_bytes(), SCRIPT.as_bytes()))
        .collect();
    let policy::Cardinality::One(index) = policy::single(&scripts) else {
        let items = diagnostic::list(r.projects.iter().map(|p| {
            format!(
                "TestProjectTopologyProject {{ Path = {}, Content = {}, Registration = {} }}",
                p.path,
                content[p.path.as_str()],
                registration_text(p)
            )
        }));
        return fail(format!(
            "Assert.Single() Failure: The collection did not contain any matching items\nExpected:   (predicate expression)\nCollection: {items}"
        ));
    };
    let role = &r.projects[index].role;
    const EXPECTED: &str = "cross-cutting-test";
    if !policy::equal(role.as_bytes(), EXPECTED.as_bytes()) {
        let pos = role
            .bytes()
            .zip(EXPECTED.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let pad = " ".repeat(11 + pos);
        return fail(format!(
            "Assert.Equal() Failure: Strings differ\n{pad}↓ (pos {pos})\nExpected: \"{EXPECTED}\"\nActual:   \"{role}\"\n{pad}↑ (pos {pos})"
        ));
    }
    let proofs: Vec<_> = r
        .projects
        .iter()
        .filter(|p| policy::equal(p.role.as_bytes(), b"compile-fail-proof"))
        .map(|p| p.path.as_str())
        .collect();
    diagnostic::ordered_labels(
        &PROOF,
        &proofs,
        "string[]",
        "ArrayWhereSelectIterator<TestProjectTopologyProject, string>",
    )
}

fn registration_text(p: &Project) -> String {
    let owner = p
        .owner()
        .map(|o| {
            format!(
                "EngineeringProjectOwner {{ Path = {}, Assembly = {} }}",
                o.path, o.assembly
            )
        })
        .unwrap_or_default();
    format!(
        "EngineeringProjectRegistration {{ Path = {}, Assembly = {}, Role = {}, References = System.String[], Owner = {owner}, OwnedTestAssembly = {}, TestPartition = {}, Include = System.String[], Exclude = System.String[], RootNamespace = {}, NamespaceExclude = System.String[], GlobalNamespaceExceptions = System.String[] }}",
        p.path,
        p.assembly,
        p.role,
        p.owned_test_assembly.as_deref().unwrap_or_default(),
        p.test_partition.as_deref().unwrap_or_default(),
        p.root_namespace
    )
}

fn forbidden(items: &[String], index: usize) -> String {
    let start = index.saturating_sub(2).min(items.len().saturating_sub(5));
    let mut text = String::from("Collection: [");
    if start > 0 {
        text.push_str("···, ")
    }
    let mut column = 0;
    for (n, value) in items.iter().enumerate().skip(start).take(5) {
        if n > start {
            text.push_str(", ")
        }
        if n == index {
            column = text.encode_utf16().count();
        }
        text.push_str(value);
    }
    if items.len() > start + 5 {
        text.push_str(", ···")
    }
    format!(
        "Assert.DoesNotContain() Failure: Filter matched in collection\n{}↓ (pos {index})\n{text}]",
        " ".repeat(column)
    )
}

fn compile_inputs(i: Inputs<'_>) -> Check {
    let names: HashSet<_> = i.files.iter().map(|f| f.relative_path).collect();
    let manifests = i
        .files
        .iter()
        .filter(|f| f.relative_path == MANIFEST)
        .map(|_| read(&i.checkout.join(MANIFEST)))
        .collect::<ResultOf<Vec<_>>>()?;
    let r = registry(&manifests, &names)?;
    let mut failures = Vec::new();
    for (n, p) in r.projects.iter().enumerate() {
        if let Some(pos) = p
            .include
            .iter()
            .position(|s| policy::blueprint_pattern(s.as_bytes(), b"Blueprint/"))
        {
            let items: Vec<_> = p.include.iter().map(|s| diagnostic::quoted(s)).collect();
            failures.push((n, registration_text(p), forbidden(&items, pos)));
        }
    }
    if let Some((last, ..)) = failures.last() {
        let width = last.to_string().len() + 4;
        let mut msg = format!(
            "Assert.All() Failure: {} out of {} items in the collection did not pass.",
            failures.len(),
            r.projects.len()
        );
        for (index, item, error) in failures {
            let label = format!("[{index}]:");
            msg.push_str(&format!(
                "\n{label:width$}Item:  {item}\n{}Error: {}",
                " ".repeat(width),
                error.replace('\n', &format!("\n{}", " ".repeat(width + 7)))
            ));
        }
        return fail(msg);
    }
    for p in &r.projects {
        let fallback = i.checkout.join(&p.path);
        let path = i
            .registered_sources
            .iter()
            .find(|f| f.relative_path == p.path)
            .map_or(fallback.as_path(), |f| f.full_path);
        projects::document(path, compile::check)?;
    }
    Ok(())
}
