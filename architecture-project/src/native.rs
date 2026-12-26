//! Native project execution. Resolve the whole plan before starting a case.
pub use crate::policy::CaseResult;
use crate::{
    execution::{Identity, Outcome, Plan, Summary},
    policy::{self, Counts},
};
use architecture_cold_build as cold;
use architecture_copy_policy as copy;
use architecture_policy::dispatch::{self, Cardinality};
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

#[derive(Clone, Copy)]
enum Case {
    Copy(copy::Case),
    Cold(cold::Case),
}

impl Case {
    fn id(self) -> &'static str {
        match self {
            Self::Copy(c) => c.test_id(),
            Self::Cold(c) => c.test_id(),
        }
    }

    fn execute(self, inputs: Inputs<'_>) -> Row {
        match self {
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
                let r = case.execute(inputs);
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
            cold::Outcome::Failed { kind, message } => match kind {
                cold::FailureKind::Assertion => Self::Assertion(message),
                cold::FailureKind::InvalidOperation => Self::InvalidOperation(message),
                cold::FailureKind::ArgumentOutOfRange => Self::ArgumentOutOfRange(message),
                cold::FailureKind::UnsupportedSyntax => Self::UnsupportedSyntax(message),
            },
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

/// Run a complete selection of supported Git and cold-build cases. Calling
/// with an empty or unsupported plan cannot run a partial suite. A nonempty
/// export root requests a fresh invocation directory for this call alone.
pub fn execute(plan: &Plan, inputs: Inputs<'_>, export_root: Option<&Path>) -> io::Result<Run> {
    let table: Vec<_> = copy::CASES
        .into_iter()
        .map(Case::Copy)
        .chain(cold::CASES.into_iter().map(Case::Cold))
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
    // Never leave a directory that can turn a missing checkout into a
    // successful Git lookup on retry. The budget reads only metadata.
    if let Some(root) = export_root.filter(|p| !p.as_os_str().is_empty())
        && selected.iter().any(|case| {
            matches!(
                case,
                Case::Copy(copy::Case::Checkout) | Case::Cold(cold::Case::Candidate)
            )
        })
        && !inputs.checkout.try_exists()?
        && prospective_path(root)?.starts_with(prospective_path(inputs.checkout)?)
    {
        return Err(io::Error::other("report would create the missing checkout"));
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
