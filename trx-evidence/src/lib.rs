//! Validation of successful test runs. File order is significant for diagnostics.
//! The proof boundary is the executable policy module, after XML decoding.

mod defaults;
mod policy;
mod xml;

use policy::{Counts, Identity, Verdict};
use roxmltree::Node;
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;

fn path_error(error: io::Error, path: &Path, directory: bool) -> String {
    let path = path.display();
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory if directory => {
            format!("Could not find a part of the path '{path}'.")
        }
        io::ErrorKind::NotFound => format!("Could not find file '{path}'."),
        io::ErrorKind::PermissionDenied => format!("Access to the path '{path}' is denied."),
        _ if error.raw_os_error() == Some(libc::ENAMETOOLONG) => format!(
            "The path '{path}' is too long, or a component of the specified path is too long."
        ),
        _ if error.raw_os_error() == Some(libc::ELOOP) => {
            format!("Too many levels of symbolic links : '{path}'")
        }
        _ => format!("{error} : '{path}'"),
    }
}

// Like GetFullPath, resolve dot components lexically, without following links.
fn files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut root = PathBuf::new();
    for component in std::env::current_dir()
        .map_err(|e| e.to_string())?
        .join(directory)
        .components()
    {
        match component {
            Component::ParentDir => {
                root.pop();
            }
            _ => root.push(component),
        }
    }
    let failed = |e| path_error(e, &root, true);
    let mut files = Vec::new();
    for entry in fs::read_dir(&root).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        if entry.file_name().as_encoded_bytes().ends_with(b".trx") && !entry.path().is_dir() {
            files.push(entry.path());
        }
    }
    if files.is_empty() {
        return Err("dotnet test produced no TRX evidence".into());
    }
    Ok(files)
}

fn single<'a>(mut nodes: impl Iterator<Item = Node<'a, 'a>>) -> Result<Node<'a, 'a>> {
    optional(&mut nodes)?.ok_or_else(|| "Sequence contains no matching element".into())
}

fn optional<'a>(mut nodes: impl Iterator<Item = Node<'a, 'a>>) -> Result<Option<Node<'a, 'a>>> {
    let first = nodes.next();
    if nodes.next().is_some() {
        return Err("Sequence contains more than one matching element".into());
    }
    Ok(first)
}

fn named(name: &str) -> impl Fn(&Node<'_, '_>) -> bool + Copy {
    move |node| node.is_element() && node.tag_name().name() == name
}

// TRX elements are selected by local name. Attributes must be unqualified.
fn attribute<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.namespace().is_none() && a.name() == name)
        .map(|a| a.value())
}

fn number(s: &str) -> Option<i32> {
    s.trim_matches(|c| matches!(c, '\t'..='\r' | ' '))
        .parse()
        .ok()
}

// OrdinalIgnoreCase compares single characters without expansions or normalization.
// The invariant ordinal casing table excludes dotless i and long s.
fn ordinal_upper(c: char) -> char {
    if matches!(c, 'ı' | 'ſ') {
        return c;
    }
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) => one,
        // Greek vowels with iota subscript have a one-scalar title form
        // even when their full uppercase mappings expand.
        _ => match unicode_case_mapping::to_titlecase(c) {
            [first, 0, 0] if first != 0 => char::from_u32(first).unwrap_or(c),
            _ => c,
        },
    }
}

// Interning supplies equality alone. The policy decides uniqueness,
// matching, selection and counting over the resulting exact keys.
fn intern<K: std::hash::Hash + Eq>(index: &mut HashMap<K, usize>, key: K) -> usize {
    let next = index.len();
    *index.entry(key).or_insert(next)
}

fn fold(value: &str) -> String {
    value.chars().map(ordinal_upper).collect()
}

#[derive(Default)]
struct Evidence {
    executions: Vec<i32>,
    methods: HashMap<(String, String), usize>,
    owners: HashMap<String, usize>,
    observed: Vec<(usize, usize)>,
    unresolved: Vec<String>,
}

impl Evidence {
    fn read(&mut self, path: &Path) -> Result<()> {
        let raw = fs::read(path).map_err(|e| path_error(e, path, false))?;
        let decoded = xml::decode(&raw)?;
        let prepared = defaults::prepare(&decoded)?;
        let text = xml::prepare(&prepared)?;
        let original = xml::parse(&text)?;
        let augmented = defaults::apply(&prepared, &original)?;
        let projected;
        let doc = match &augmented {
            std::borrow::Cow::Borrowed(_) => original,
            std::borrow::Cow::Owned(xml) => {
                projected = xml::prepare(xml)?;
                xml::parse(&projected)?
            }
        };
        let separated = xml::separate_cdata(doc.input_text())?;
        let doc = match &separated {
            std::borrow::Cow::Borrowed(_) => doc,
            std::borrow::Cow::Owned(xml) => xml::parse(xml)?,
        };
        let file = path.display();
        if !named("TestRun")(&doc.root_element()) {
            return Err("invalid TRX root".into());
        }
        let summary = single(doc.descendants().filter(named("ResultSummary")))?;
        if !policy::summary_accepted(attribute(summary, "outcome").unwrap_or_default().as_bytes()) {
            return Err(format!("TRX run summary did not succeed: {file}"));
        }
        let counters = single(doc.descendants().filter(named("Counters")))?;
        let executed = attribute(counters, "executed")
            .and_then(number)
            .ok_or_else(|| format!("TRX has no executed count: {file}"))?;
        let mut symbols = HashMap::new();
        let ordered: Vec<_> = doc.descendants().filter(named("UnitTestResult")).collect();
        let ids: Vec<_> = ordered
            .iter()
            .map(|&node| attribute(node, "testId").map(|s| intern(&mut symbols, s)))
            .collect();
        let results =
            policy::index_results(&ids).map_err(|i| match attribute(ordered[i], "testId") {
                Some(id) => format!("An item with the same key has already been added. Key: {id}"),
                None => "TRX result has no test identity".to_owned(),
            })?;
        let rows: Vec<_> = ordered
            .iter()
            .map(|&node| policy::outcome(attribute(node, "outcome").unwrap_or_default().as_bytes()))
            .collect();
        match policy::validate_rows(&rows, executed) {
            Counts::UnknownOutcome => {
                return Err(format!(
                    "TRX contains a failed or unknown test outcome: {file}"
                ));
            }
            Counts::ExecutionMismatch => {
                return Err(format!(
                    "TRX executed count disagrees with successful results: {file}"
                ));
            }
            Counts::Accepted => (),
        }
        let names = ["passed", "failed", "error", "timeout", "aborted"];
        let counters = names.map(|name| attribute(counters, name).map(number));
        if let Some(name) = names.get(policy::first_bad_counter(&counters, executed)) {
            return Err(format!(
                "TRX {name} counter disagrees with successful results: {file}"
            ));
        }
        let definitions: Vec<_> = doc.descendants().filter(named("UnitTest")).collect();
        let defined: Vec<_> = definitions
            .iter()
            .map(|&n| attribute(n, "id").map(|s| intern(&mut symbols, s)))
            .collect();
        if !policy::all_defined(&ids, &defined) {
            return Err("TRX result has no matching definition".into());
        }
        let mut messages = Vec::new();
        let mut guards = Vec::new();
        for (&node, &outcome) in ordered.iter().zip(&rows) {
            let message = optional(node.descendants().filter(named("Message")))?
                .map(xml::message)
                .unwrap_or_default();
            let guarded =
                policy::has_prefix(message.as_bytes(), b"infrastructure-hang-guard expired");
            guards.push((outcome, guarded));
            messages.push(message);
        }
        for i in policy::pending_rows(&guards) {
            self.unresolved.push(format!(
                "{}: {}",
                attribute(ordered[i], "testName").unwrap_or_default(),
                messages[i]
            ));
        }
        for (test, key) in definitions.into_iter().zip(defined) {
            let result = policy::find_result(&results, key).map(|&i| rows[i]);
            if !policy::needs_method(result) {
                continue;
            }
            let method = single(test.children().filter(named("TestMethod")))?;
            let class = attribute(method, "className");
            let name = attribute(method, "name");
            let storage = attribute(test, "storage");
            match policy::identity(class.is_some(), name.is_some(), storage.is_some()) {
                Identity::Class => return Err("TRX test has no class identity".into()),
                Identity::Method => return Err("TRX test has no method identity".into()),
                Identity::Assembly => return Err("TRX test has no assembly identity".into()),
                Identity::Complete => (),
            }
            let base = storage.unwrap().rsplit('/').next().unwrap();
            let assembly = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
            let short = class.unwrap().rsplit('.').next().unwrap();
            let owner = intern(&mut self.owners, fold(assembly));
            let key = intern(
                &mut self.methods,
                (assembly.to_owned(), format!("{short}.{}", name.unwrap())),
            );
            self.observed.push((key, owner));
        }
        self.executions.push(executed);
        Ok(())
    }

    fn count(&mut self, expected: &str) -> usize {
        let owner = intern(&mut self.owners, fold(expected));
        policy::method_count(&self.observed, owner)
    }
}

/// Read only the given invocation. A later missing assembly preserves earlier output.
pub fn verify(directory: &Path, required: &[&str], output: &mut dyn Write) -> Result<()> {
    let mut evidence = Evidence::default();
    for path in files(directory)? {
        evidence.read(&path)?;
    }
    let (executed, verdict) = policy::aggregate(&evidence.executions, evidence.unresolved.len());
    match verdict {
        Verdict::Unresolved => {
            return Err(format!(
                "INFRASTRUCTURE_UNRESOLVED count={} tests={}",
                evidence.unresolved.len(),
                evidence.unresolved.join(" | ")
            ));
        }
        Verdict::Empty => return Err("dotnet test executed zero tests".into()),
        Verdict::Accept => (),
    }
    let counts: Vec<_> = required.iter().map(|name| evidence.count(name)).collect();
    let accepted = policy::first_missing(&counts);
    for (assembly, count) in required.iter().zip(counts).take(accepted) {
        writeln!(
            output,
            "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={assembly} evidence=trx executed={count}"
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(assembly) = required.get(accepted) {
        return Err(format!(
            "TRX has no executed identity from required assembly {assembly}"
        ));
    }
    if required.is_empty() {
        writeln!(
            output,
            "TEST_EVIDENCE_ACCEPTED evidence=trx executed={executed}"
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn options(args: &[String], output: &mut dyn Write) -> Result<()> {
    let mut directory = None;
    let mut required = Vec::new();
    for pair in args.chunks(2) {
        let [name, value] = pair else {
            return Err("verify-trx options must be --name value pairs".into());
        };
        match name.as_str() {
            "--results-directory" if directory.is_none() => directory = Some(value),
            "--required-assembly" if !value.trim().is_empty() => required.push(value.as_str()),
            _ => return Err(format!("unknown verify-trx option: {name}")),
        }
    }
    let root = directory
        .filter(|d| !d.trim().is_empty())
        .ok_or("--results-directory is required")?;
    verify(Path::new(root), &required, output)
}

/// The independent command exposes only the verify-trx operation.
pub fn run(args: &[String], output: &mut dyn Write, error: &mut dyn Write) -> u8 {
    if args.first().map(String::as_str) != Some("verify-trx") {
        let _ = writeln!(
            error,
            "ENGINEERING_TEST_PLAN_FAILED expected verify-trx or list-test-owner-assemblies"
        );
        return 2;
    }
    exit_code(options(&args[1..], output), error)
}

/// Validate evidence after the caller has checked its test process status.
/// Both installed operators use this path, with no separate verifier process.
pub fn report(directory: &Path, required: &[&str]) -> i32 {
    exit_code(
        verify(directory, required, &mut io::stdout().lock()),
        &mut io::stderr().lock(),
    )
    .into()
}

fn exit_code(result: Result<()>, error: &mut dyn Write) -> u8 {
    match result {
        Ok(()) => 0,
        Err(message) => {
            let _ = writeln!(error, "TEST_EVIDENCE_FAILED {message}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::policy::{Verdict, aggregate};
    #[test]
    fn int32_sum_and_deferred_priority_follow_unchecked_execution_counts() {
        let counts = [i32::MAX, 1, i32::MAX, 1];
        assert_eq!(aggregate(&counts[..2], 0), (i32::MIN, Verdict::Accept));
        assert_eq!(aggregate(&counts, 0), (0, Verdict::Empty));
        assert_eq!(aggregate(&counts, 2), (0, Verdict::Unresolved));
    }
}
