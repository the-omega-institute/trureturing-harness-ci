//! Native project execution. Resolve the whole plan before starting a case.
pub use crate::policy::CaseResult;
use crate::{
    execution::{Identity, Outcome, Plan, Summary},
    policy::{self, Counts},
};
use architecture_checkout as checkout;
use architecture_cold_build as cold;
use architecture_copy_policy as copy;
use architecture_policy::dispatch::{self, Cardinality};
use rustix::io::Errno;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use trx_writer::{FailureKind, Outcome as Export};

/// Resolved by the caller. Git must be a trusted absolute executable.
/// The issued Lean assembly is read only as authenticated metadata.
pub use cold::Inputs;

#[derive(Debug)]
pub struct Run {
    pub summary: Summary,
    /// Same order as the verified plan, with unmodified producer diagnostics.
    pub results: Vec<CaseResult>,
    pub directory: Option<PathBuf>,
}

/// The caller authenticates assemblies and supplies its ordered registered
/// source map. These are distinct from Git's freshly enumerated files.
#[derive(Clone, Copy)]
pub struct ProjectInputs<'a> {
    pub commands: Inputs<'a>,
    pub assemblies: &'a Path,
    pub registered: &'a [checkout::File],
}

impl ProjectInputs<'_> {
    fn invoke(self, method: dispatch::Producer) -> Row {
        if !policy::can_query(method.uses_inventory(), self.commands.git.is_absolute()) {
            return Row::project(
                method,
                CaseResult::Error("expected an absolute Git executable".into()),
            );
        }
        let checkout = checkout::Checkout {
            root: self.commands.checkout,
            git: self.commands.git,
            registered: self.registered,
        };
        let registered: Vec<_> = self
            .registered
            .iter()
            .map(|f| architecture_policy::File {
                relative_path: &f.relative_path,
                full_path: &f.full_path,
            })
            .collect();
        let context = dispatch::Context {
            checkout: checkout.root,
            assemblies: self.assemblies,
            registered: &registered,
        };
        let result = method.invoke(
            context,
            |query| {
                use dispatch::Query;
                let files = match query {
                    Query::Current => checkout.enumerate(),
                    Query::DeclaredTests => checkout.enumerate_declared("tools/tests"),
                    Query::DeclaredD5 => checkout.enumerate_declared("D5"),
                    Query::Tracked => checkout.enumerate_tracked(),
                }?;
                Ok(files
                    .into_iter()
                    .map(|f| (f.relative_path, f.full_path))
                    .collect())
            },
            |name| checkout::file_path(checkout.root, checkout.registered, name),
        );
        match result {
            Ok(r) => Row {
                assembly: r.assembly,
                class_name: r.class_name,
                method_name: r.method_name,
                display_name: r.display_name,
                test_id: r.test_id,
                result: match r.outcome {
                    architecture_policy::Outcome::Passed => CaseResult::Passed,
                    architecture_policy::Outcome::Failed { kind, message } => {
                        policy_failure(kind, message)
                    }
                },
            },
            Err(error) => Row::project(method, error.into()),
        }
    }
}

impl From<checkout::Failure> for CaseResult {
    fn from(error: checkout::Failure) -> Self {
        use checkout::FailureKind as Kind;
        let detail = error.message;
        match error.kind {
            Kind::Argument => Self::Argument(format!("System.ArgumentException : {detail}")),
            Kind::DirectoryNotFound => {
                Self::DirectoryNotFound(format!("System.IO.DirectoryNotFoundException : {detail}"))
            }
            Kind::FileNotFound => {
                Self::FileNotFound(format!("System.IO.FileNotFoundException : {detail}"))
            }
            Kind::UnauthorizedAccess => {
                Self::UnauthorizedAccess(format!("System.UnauthorizedAccessException : {detail}"))
            }
            Kind::Io => Self::Io(format!("System.IO.IOException : {detail}")),
            Kind::InvalidData => {
                Self::InvalidData(format!("System.IO.InvalidDataException : {detail}"))
            }
            Kind::Json => Self::Json(format!("System.Text.Json.JsonReaderException : {detail}")),
            Kind::KeyNotFound => Self::KeyNotFound(format!(
                "System.Collections.Generic.KeyNotFoundException : {detail}"
            )),
            Kind::DecoderFallback => {
                Self::DecoderFallback(format!("System.Text.DecoderFallbackException : {detail}"))
            }
            Kind::InvalidOperation => {
                Self::InvalidOperation(format!("System.InvalidOperationException : {detail}"))
            }
            Kind::Timeout => Self::InventoryTimeout(format!("System.TimeoutException : {detail}")),
            Kind::Process => {
                Self::LaunchFailed(format!("System.ComponentModel.Win32Exception : {detail}"))
            }
        }
    }
}

fn policy_failure(kind: architecture_policy::FailureKind, message: String) -> CaseResult {
    use architecture_policy::FailureKind as Kind;
    match kind {
        Kind::Assertion => CaseResult::Assertion(message),
        Kind::InvalidOperation => {
            CaseResult::InvalidOperation(format!("System.InvalidOperationException : {message}"))
        }
        Kind::ArgumentOutOfRange => CaseResult::ArgumentOutOfRange(message),
        Kind::UnsupportedSyntax => CaseResult::UnsupportedSyntax(message),
    }
}

impl From<cold::TypedOutcome> for CaseResult {
    fn from(outcome: cold::TypedOutcome) -> Self {
        match outcome {
            cold::TypedOutcome::Standard(value) => value.into(),
            cold::TypedOutcome::DecoderFallback { message } => Self::DecoderFallback(message),
        }
    }
}

#[derive(Clone, Copy)]
enum Case<'a> {
    Project(dispatch::Producer, ProjectInputs<'a>),
    Copy(copy::Case),
    Cold(cold::Case),
}

impl Case<'_> {
    fn id(self) -> &'static str {
        match self {
            Self::Project(method, _) => method.identity().2,
            Self::Copy(c) => c.test_id(),
            Self::Cold(c) => c.test_id(),
        }
    }

    fn execute(self, inputs: Inputs<'_>) -> Row {
        match self {
            Self::Project(method, context) => context.invoke(method),
            Self::Copy(case) => {
                let r = case.execute(copy::Inputs {
                    checkout: inputs.checkout,
                    git: inputs.git,
                });
                Row {
                    assembly: r.assembly,
                    class_name: r.class_name,
                    method_name: r.method_name,
                    display_name: r.display_name,
                    test_id: r.test_id,
                    result: r.outcome.into(),
                }
            }
            Self::Cold(case) => {
                let r = case.execute_typed(inputs);
                Row {
                    assembly: r.assembly,
                    class_name: r.class_name,
                    method_name: r.method_name,
                    display_name: r.display_name,
                    test_id: r.test_id,
                    result: r.outcome.into(),
                }
            }
        }
    }
}

impl From<copy::Outcome> for CaseResult {
    fn from(result: copy::Outcome) -> Self {
        match result {
            copy::Outcome::Passed => Self::Passed,
            copy::Outcome::Error { message } => Self::Error(message),
            copy::Outcome::LaunchFailed { message } => Self::LaunchFailed(message),
            copy::Outcome::Skipped { message } => Self::HangGuard(message),
            copy::Outcome::Failed { kind, message } => match kind {
                copy::FailureKind::Assertion => Self::Assertion(message),
                copy::FailureKind::AssertTrueWithMessage => Self::AssertTrueWithMessage(message),
                copy::FailureKind::InvalidOperation => Self::InvalidOperation(message),
            },
        }
    }
}

impl From<cold::Outcome> for CaseResult {
    fn from(result: cold::Outcome) -> Self {
        match result {
            cold::Outcome::Passed => Self::Passed,
            cold::Outcome::Error { message } => Self::Error(message),
            cold::Outcome::LaunchFailed { message } => Self::LaunchFailed(message),
            cold::Outcome::InventoryTimeout { message } => Self::InventoryTimeout(message),
            cold::Outcome::Skipped { message } => Self::HangGuard(message),
            cold::Outcome::Failed { kind, message } => policy_failure(kind, message),
        }
    }
}

impl CaseResult {
    fn export(&self) -> Export {
        let (kind, message) = match self {
            Self::Passed => return Export::Passed,
            Self::Error(message) => {
                return Export::Error {
                    message: message.clone(),
                };
            }
            Self::Assertion(s) => (FailureKind::Assertion, s),
            Self::AssertTrueWithMessage(s) => (FailureKind::AssertTrueWithMessage, s),
            Self::LaunchFailed(s) => (FailureKind::Win32Exception, s),
            Self::InventoryTimeout(s) => (FailureKind::TimeoutException, s),
            Self::Argument(s) => (FailureKind::Argument, s),
            Self::DirectoryNotFound(s) => (FailureKind::DirectoryNotFound, s),
            Self::FileNotFound(s) => (FailureKind::FileNotFound, s),
            Self::UnauthorizedAccess(s) => (FailureKind::UnauthorizedAccess, s),
            Self::Io(s) => (FailureKind::Io, s),
            Self::InvalidData(s) => (FailureKind::InvalidData, s),
            Self::Json(s) => (FailureKind::Json, s),
            Self::KeyNotFound(s) => (FailureKind::KeyNotFound, s),
            Self::DecoderFallback(s) => (FailureKind::DecoderFallback, s),
            Self::InvalidOperation(s) => (FailureKind::InvalidOperation, s),
            Self::ArgumentOutOfRange(s) => (FailureKind::ArgumentOutOfRange, s),
            Self::UnsupportedSyntax(s) => (FailureKind::UnsupportedSyntax, s),
            Self::HangGuard(s) => (FailureKind::SkipException, s),
        };
        Export::Failed {
            kind,
            message: message.clone(),
        }
    }
}

struct Row {
    assembly: &'static str,
    class_name: &'static str,
    method_name: &'static str,
    display_name: String,
    test_id: &'static str,
    result: CaseResult,
}

impl Row {
    fn project(method: dispatch::Producer, result: CaseResult) -> Self {
        let (class_name, method_name, test_id) = method.identity();
        Self {
            assembly: architecture_policy::ASSEMBLY,
            class_name,
            method_name,
            test_id,
            display_name: format!("{class_name}.{method_name}"),
            result,
        }
    }

    fn identity(&self) -> Identity<'_> {
        Identity {
            assembly: self.assembly,
            class_name: self.class_name,
            method_name: self.method_name,
            display_name: &self.display_name,
            test_id: self.test_id,
        }
    }

    fn export(&self) -> trx_writer::Observation<'static> {
        trx_writer::Observation {
            assembly: self.assembly,
            class_name: self.class_name,
            method_name: self.method_name,
            display_name: self.display_name.clone(),
            test_id: self.test_id,
            outcome: self.result.export(),
            output: Default::default(),
        }
    }
}

/// Resolve aliases in the existing prefix before comparing missing paths.
/// A dangling link or `..` below a missing component has no stable target.
fn prospective_path(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    for ancestor in absolute.ancestors() {
        match ancestor.canonicalize() {
            Ok(mut prefix) => {
                prefix.push(absolute.strip_prefix(ancestor).expect("path ancestor"));
                return Ok(prefix);
            }
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    && ancestor.file_name().is_some()
                    && !ancestor.is_symlink() => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("cannot resolve report destination"))
}

// Only a missing directory can be supplied by creating the output tree.
// A regular file before "..", for example, blocks OS traversal but does
// not block lexical checkout lookup. Leave that failure to the producer.
fn missing_directory(input: &Path) -> io::Result<Option<PathBuf>> {
    // Only the caller's spelling can establish a stable traversal failure.
    // A kernel lookup can follow links whose concatenation exceeds PATH_MAX.
    match fs::metadata(input) {
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e)
            if matches!(
                Errno::from_io_error(&e),
                Some(
                    Errno::NOTDIR | Errno::ACCESS | Errno::PERM | Errno::LOOP | Errno::NAMETOOLONG
                )
            ) || e.kind() == io::ErrorKind::InvalidInput =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    }

    let mut prefix = PathBuf::new();
    let mut path = std::path::absolute(input)?;
    'resolve: loop {
        let mut parts = path.components();
        while let Some(part) = parts.next() {
            prefix.push(part);
            if part == std::path::Component::ParentDir {
                // Collapse a traversed parent physically, including any links.
                prefix = prefix.canonicalize()?;
                continue;
            }
            match fs::metadata(&prefix) {
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            // An absent link target can be supplied by its physical name.
            // Expand the target relative to the link, retaining all parents.
            match prefix.symlink_metadata() {
                Ok(m) if m.is_symlink() => {
                    let target = prefix.read_link()?;
                    prefix.pop();
                    // Keep the traversed directory. An absolute target's
                    // root component resets it on the next iteration.
                    path = target.join(parts.as_path());
                    continue 'resolve;
                }
                Ok(_) => return Err(io::Error::other("checkout changed during report planning")),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    // Git has to traverse this prefix before it can use "..".
                    prefix.extend(parts.take_while(|c| *c != std::path::Component::ParentDir));
                    return prospective_path(&prefix).map(Some);
                }
                Err(e) => return Err(e),
            }
        }
        return Err(io::Error::other("checkout changed during report planning"));
    }
}

fn supplies_missing_directory(output: &Path, input: &Path) -> io::Result<bool> {
    match missing_directory(input)? {
        Some(missing) => Ok(prospective_path(output)?.starts_with(missing)),
        None => Ok(false),
    }
}

fn guard_export(output: &Path, input: &Path, selected: &[Case<'_>]) -> io::Result<()> {
    if output.is_dir() {
        return Ok(());
    }
    let project = selected
        .iter()
        .any(|case| matches!(case, Case::Project(..)));
    if !project
        && !selected.iter().any(|case| {
            matches!(
                case,
                Case::Copy(copy::Case::Checkout) | Case::Cold(cold::Case::Candidate)
            )
        })
    {
        return Ok(());
    }
    let working = supplies_missing_directory(output, input)?;
    let lookup = if project {
        let base = checkout::probe_root(input).map_err(io::Error::other)?;
        base != input && supplies_missing_directory(output, &base)?
    } else {
        false
    };
    if !policy::export_allowed(working, lookup) {
        return Err(io::Error::other("report would create the missing checkout"));
    }
    Ok(())
}

/// Run a complete selection of supported Git and cold-build cases. Calling
/// with an empty or unsupported plan cannot run a partial suite. A nonempty
/// export root requests a fresh invocation directory for this call alone.
pub fn execute(plan: &Plan, inputs: Inputs<'_>, export_root: Option<&Path>) -> io::Result<Run> {
    execute_plan(plan, inputs, None, export_root)
}

/// Run an arbitrary selection of supported file, copy, and cold-build rows.
/// Resolve every UUID before opening a file, running Git or creating output.
pub fn execute_project(
    plan: &Plan,
    inputs: ProjectInputs<'_>,
    export_root: Option<&Path>,
) -> io::Result<Run> {
    execute_plan(plan, inputs.commands, Some(inputs), export_root)
}

fn execute_plan(
    plan: &Plan,
    inputs: Inputs<'_>,
    project: Option<ProjectInputs<'_>>,
    export_root: Option<&Path>,
) -> io::Result<Run> {
    let table: Vec<_> = copy::CASES
        .into_iter()
        .map(Case::Copy)
        .chain(cold::CASES.into_iter().map(Case::Cold))
        .chain(
            project
                .into_iter()
                .flat_map(|source| dispatch::producers().map(move |m| Case::Project(m, source))),
        )
        .collect();
    let keys: Vec<_> = table.iter().map(|case| case.id()).collect();
    let mut selected = Vec::with_capacity(plan.cases().len());
    for id in plan.cases() {
        let Cardinality::One(index) = dispatch::resolve(&keys, id.test_id) else {
            return Err(io::Error::other(format!(
                "expected one producer for {}",
                id.test_id
            )));
        };
        selected.push(table[index]);
    }
    if let Some(root) = export_root.filter(|p| !p.as_os_str().is_empty()) {
        guard_export(root, inputs.checkout, &selected)?;
    }
    run(
        plan,
        selected
            .into_iter()
            .map(|case| move || case.execute(inputs)),
        export_root,
    )
}

fn run(
    plan: &Plan,
    calls: impl Iterator<Item = impl FnOnce() -> Row>,
    export_root: Option<&Path>,
) -> io::Result<Run> {
    let selected = plan.cases().len();
    if selected == 0 {
        return Err(io::Error::other("empty architecture test selection"));
    }
    let mut export = match export_root.filter(|p| !p.as_os_str().is_empty()) {
        None => None,
        Some(root) => Some((trx_writer::Run::start(selected)?, root)),
    };
    let mut execution = plan.start();
    let mut counts = Counts::default();
    let mut results = Vec::with_capacity(selected);
    for call in calls {
        let row = if let Some((writer, _)) = &mut export {
            let mut observed = None;
            writer.execute(|| {
                let row = call();
                let observation = row.export();
                observed = Some(row);
                observation
            })?;
            observed.ok_or_else(|| io::Error::other("missing timed observation"))?
        } else {
            call()
        };
        let verdict = row.result.verdict();
        execution.record(row.identity(), verdict);
        match verdict {
            Outcome::Passed => counts.passed += 1,
            Outcome::Failed => counts.failed += 1,
            Outcome::Error => counts.errors += 1,
            Outcome::Skipped => return Err(io::Error::other("unexpected unresolved skip")),
        }
        results.push(row.result);
    }
    let summary = execution
        .finish()
        .ok_or_else(|| io::Error::other("incomplete or mismatched architecture execution"))?;
    // Recording times is in-memory. Filesystem changes must follow every
    // observation, including Git's enumeration of untracked paths.
    let directory = if let Some((writer, root)) = export {
        fs::create_dir_all(root)?;
        let dir = tempfile::Builder::new()
            .prefix("invocation.")
            .tempdir_in(root)?;
        let report = writer.finish(dir.path())?;
        let actual = Counts {
            passed: report.passed,
            failed: report.failed,
            errors: report.error,
        };
        if !policy::matches_export(&counts, &actual, selected, report.total) {
            return Err(io::Error::other(
                "architecture export summary disagrees with execution",
            ));
        }
        Some(dir.keep())
    } else {
        None
    };
    Ok(Run {
        summary,
        results,
        directory,
    })
}

#[cfg(test)]
#[path = "../tests/unit/native.rs"]
mod tests;
