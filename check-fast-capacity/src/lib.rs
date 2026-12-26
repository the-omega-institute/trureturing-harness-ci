//! Independent native capacity assertions for check-fast. Every call runs one
//! case and returns its observation to the suite.
mod audit;
mod cases;
mod diagnostics;
mod fixtures;
mod index;
mod policy;
mod process;

pub use cases::{CASES, Case};
pub use index::decode_text;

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

#[cfg(test)]
#[path = "../tests/unit/observations.rs"]
mod tests;
