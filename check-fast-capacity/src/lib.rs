//! Independent native capacity assertions for check-fast. Every call runs one
//! case. The suite can time it and publish the resulting observation.
mod audit;
mod cases;
mod diagnostics;
mod fixtures;
mod index;
mod policy;
mod process;

pub use audit::Output;
pub use cases::{CASES, Case};
use std::path::Path;

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub display_name: String,
    pub test_id: &'static str,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed { kind: FailureKind, message: String },
    Error { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Assertion,
    InvalidOperation,
    ArgumentOutOfRange,
}

/// Dispatch a capacity-audit invocation in the production environment.
/// Other commands remain the responsibility of the calling dispatcher.
pub fn dispatch(
    root: &Path,
    argv: &[&str],
    out: &mut dyn std::io::Write,
    err: &mut dyn std::io::Write,
) -> Option<i32> {
    audit::dispatch(root, argv, &mut index::Index, out, err)
}

#[cfg(test)]
#[path = "../tests/unit/observations.rs"]
mod tests;
