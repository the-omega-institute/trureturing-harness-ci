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
pub use diagnostics::strings as string_difference;
pub use index::decode_text;
use std::path::Path;

pub use policy::FailureKind;
use policy::ReadError;

impl From<String> for ReadError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

impl From<&str> for ReadError {
    fn from(message: &str) -> Self {
        Self::Invalid(message.into())
    }
}

type Result<T> = std::result::Result<T, ReadError>;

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
