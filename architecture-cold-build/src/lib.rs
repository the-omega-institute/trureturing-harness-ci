//! Individually timed ColdBuildBudgetReviewLineTests observations.
#![forbid(unsafe_code)]

mod budget;
mod candidate;
mod policy;
pub use architecture_policy::FailureKind;
pub use policy::Case;
use std::{path::Path, sync::atomic::AtomicUsize};

const CLASS: &str = "StrataLint.ArchitectureTests.ColdBuildBudgetReviewLineTests";
pub const CASES: [Case; 2] = [Case::Budget, Case::Candidate];

#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    /// Invoking checkout. Scratch space must be outside it.
    pub checkout: &'a Path,
    /// Absolute trusted Git executable for the private candidate fixture.
    pub git: &'a Path,
    /// The installed managed/StrataLint.Lean.dll, read as metadata only.
    pub lean_assembly: &'a Path,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    Passed,
    Failed {
        kind: FailureKind,
        message: String,
    },
    /// An executed Git call failed to start. Includes the exception type.
    LaunchFailed {
        message: String,
    },
    /// A direct inventory call timed out outside the setup hang guard.
    InventoryTimeout {
        message: String,
    },
    Error {
        message: String,
    },
    Skipped {
        message: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypedOutcome {
    /// All outcomes except a strict decode failure on a failed inventory's stderr.
    Standard(Outcome),
    /// Complete xUnit diagnostic, including the exception type.
    DecoderFallback { message: String },
}

pub type TypedObservation = Observation<TypedOutcome>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Observation<T = Outcome> {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    pub display_name: String,
    pub outcome: T,
}

/// Run only the budget observation on the issued ECMA-335 tables.
/// Pass the result of reading the selected metadata inside the timed case.
/// A read or authentication failure is an execution error. No DLL is opened.
#[must_use]
pub fn budget_from_metadata(data: Result<&[u8], &str>) -> TypedObservation {
    let result = data.map_err(error).and_then(budget::from_metadata);
    Case::Budget.observation(TypedOutcome::Standard(
        result.err().unwrap_or(Outcome::Passed),
    ))
}

impl Case {
    pub fn test_id(self) -> &'static str {
        match self {
            Self::Budget => "5e12f7a6-f27d-7876-bd52-5110cb00cd98",
            Self::Candidate => "50f3a152-cd28-0ea4-28a0-9412b174542e",
        }
    }
    pub fn method_name(self) -> &'static str {
        match self {
            Self::Budget => "CommandCutoffAndConfiguredFloorRemainIndependentlyPinned",
            Self::Candidate => "CandidateEnumerationAndHangGuardReadUntrackedBytes",
        }
    }
    pub fn display_name(self) -> String {
        format!("{CLASS}.{}", self.method_name())
    }
    /// Compatibility entry point. Failed inventory diagnostics use InvalidOperation.
    #[must_use]
    pub fn execute(self, inputs: Inputs<'_>) -> Observation {
        self.observation(self.run(inputs, None).legacy())
    }

    /// Call once inside the runner's timed closure. Forward a DecoderFallback
    /// message unchanged and use the existing mapping for Standard outcomes.
    #[must_use]
    pub fn execute_typed(self, inputs: Inputs<'_>) -> TypedObservation {
        self.observation(self.run(inputs, None).typed())
    }

    /// Supervise the candidate's Git commands with a caller-owned signal flag.
    /// The caller retains the signal and checks it before publishing results.
    /// Budget observations do not use Git.
    #[must_use]
    pub fn execute_typed_cancellable(
        self,
        inputs: Inputs<'_>,
        cancelled: &AtomicUsize,
    ) -> TypedObservation {
        self.observation(self.run(inputs, Some(cancelled)).typed())
    }

    fn run(self, inputs: Inputs<'_>, cancelled: Option<&AtomicUsize>) -> candidate::RawOutcome {
        let result = match self {
            Self::Budget => budget::execute(inputs.lean_assembly).map_err(Into::into),
            Self::Candidate => candidate::execute(inputs.checkout, inputs.git, cancelled),
        };
        result.err().unwrap_or_else(|| Outcome::Passed.into())
    }

    fn observation<T>(self, outcome: T) -> Observation<T> {
        Observation {
            assembly: "StrataLint.ArchitectureTests",
            class_name: CLASS,
            method_name: self.method_name(),
            display_name: self.display_name(),
            test_id: self.test_id(),
            outcome,
        }
    }
}

type Check<T = ()> = Result<T, Outcome>;
fn error(message: impl Into<String>) -> Outcome {
    Outcome::Error {
        message: message.into(),
    }
}
fn assertion(message: impl Into<String>) -> Outcome {
    Outcome::Failed {
        kind: FailureKind::Assertion,
        message: message.into(),
    }
}
fn difference(expected: i32, actual: i32) -> Outcome {
    assertion(format!(
        "Assert.Equal() Failure: Values differ\nExpected: {expected}\nActual:   {actual}"
    ))
}

impl From<std::io::Error> for Outcome {
    fn from(e: std::io::Error) -> Self {
        error(e.to_string())
    }
}
impl From<(FailureKind, String)> for Outcome {
    fn from((kind, message): (FailureKind, String)) -> Self {
        Self::Failed { kind, message }
    }
}
