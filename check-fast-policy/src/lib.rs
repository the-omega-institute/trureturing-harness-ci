//! Production decisions for the four architecture cases and one Make case.
//! The caller supplies the same decoded files as the original per-run view.
//! No process, TRX reader, or evidence writer is involved.
mod banned;
mod csharp;
mod diagnostics;
mod make;
mod policy;

/// Text after resolving the host overlays and decoding the staged files.
/// The Make assertion runs on tools/Makefile, after the driver's exact preflight.
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    pub temporary_file_system: &'a str,
    pub banned_symbols: &'a str,
    pub banned_api_violations: &'a str,
    pub makefile: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed { kind: FailureKind, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Assertion,
    InvalidOperation,
    ArgumentOutOfRange,
    UnsupportedSyntax,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub display_name: String,
    pub test_id: &'static str,
    pub outcome: Outcome,
}

type Check = Result<(), (FailureKind, String)>;

fn assertion(message: impl Into<String>) -> (FailureKind, String) {
    (FailureKind::Assertion, message.into())
}

/// The exact published selection accepted by the native suite. The Make
/// assertion still checks its own declaration, including empty segments.
pub fn required_filter() -> String {
    make::REQUIRED.join("|")
}

#[derive(Clone, Copy)]
pub struct Case {
    assembly: &'static str,
    class_name: &'static str,
    method_name: &'static str,
    test_id: &'static str,
    check: fn(&str) -> Check,
}

impl Case {
    pub fn test_id(&self) -> &'static str {
        self.test_id
    }

    /// Run only this assertion on its own selected text.
    pub fn execute(&self, text: &str) -> Observation {
        Observation {
            assembly: self.assembly,
            class_name: self.class_name,
            method_name: self.method_name,
            display_name: format!("{}.{}", self.class_name, self.method_name),
            test_id: self.test_id,
            outcome: match (self.check)(text) {
                Ok(()) => Outcome::Passed,
                Err((kind, message)) => Outcome::Failed { kind, message },
            },
        }
    }
}

const ARCH: &str = "StrataLint.ArchitectureTests";
const BANNED: &str = "StrataLint.ArchitectureTests.BannedApiCoverageTests";
const IO: Case = Case {
    assembly: ARCH,
    class_name: "StrataLint.ArchitectureTests.RepositoryIoAccessPolicyTests",
    method_name: "TemporaryFileSystemEveryPathBearingApiRoutesThroughEnsureTemporaryPath",
    test_id: "ffe0a2f3-2814-3dd1-1105-164dabd6de25",
    check: csharp::wrappers,
};
const PROOF: Case = Case {
    assembly: ARCH,
    class_name: BANNED,
    method_name: "CompileProofComparesEveryMarkedLineWithAnRs0030Diagnostic",
    test_id: "ca3e108a-8119-b1ed-39db-22a1bed5a3c3",
    check: banned::exercise_validator,
};
const TIME: Case = Case {
    assembly: ARCH,
    class_name: BANNED,
    method_name: "DeterminismBanNamesEveryWallClockAndDelaySymbol",
    test_id: "15f516c4-6e59-d8c3-65cd-8915d4566b37",
    check: banned::determinism,
};
const COUNT: Case = Case {
    assembly: ARCH,
    class_name: BANNED,
    method_name: "CompileFailProofMarksEveryExpectedDiagnosticLine",
    test_id: "e1e987d1-adef-4e50-6988-ad93e6496810",
    check: banned::marker_count,
};
const MAKE: Case = Case {
    assembly: "StrataLint.WorkflowScript.Tests",
    class_name: "StrataLint.WorkflowScript.Tests.MakeWorkflowTests",
    method_name: "CheckFastFilterIsNonEmptyAndPinsRequiredRepositoryChecks",
    test_id: "5ecaa6c7-1e5c-be6e-c051-63b67ce1b7bc",
    check: make::selection,
};

/// Pair each case with its source before the runner starts timing individual calls.
pub fn selected(inputs: Inputs<'_>) -> [(Case, &str); 5] {
    [
        (IO, inputs.temporary_file_system),
        (PROOF, inputs.banned_api_violations),
        (TIME, inputs.banned_symbols),
        (COUNT, inputs.banned_api_violations),
        (MAKE, inputs.makefile),
    ]
}

pub fn evaluate(inputs: Inputs<'_>) -> [Observation; 5] {
    selected(inputs).map(|(case, text)| case.execute(text))
}

/// Run the four architecture cases without requiring a Make selection.
pub fn architecture(
    temporary_file_system: &str,
    banned_symbols: &str,
    banned_api_violations: &str,
) -> [Observation; 4] {
    [
        IO.execute(temporary_file_system),
        PROOF.execute(banned_api_violations),
        TIME.execute(banned_symbols),
        COUNT.execute(banned_api_violations),
    ]
}

pub fn make_filter(makefile: &str) -> Observation {
    MAKE.execute(makefile)
}
