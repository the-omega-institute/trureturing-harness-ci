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

fn observe(
    assembly: &'static str,
    class_name: &'static str,
    method_name: &'static str,
    test_id: &'static str,
    result: Check,
) -> Observation {
    Observation {
        assembly,
        class_name,
        method_name,
        display_name: format!("{class_name}.{method_name}"),
        test_id,
        outcome: match result {
            Ok(()) => Outcome::Passed,
            Err((kind, message)) => Outcome::Failed { kind, message },
        },
    }
}

/// Run all five assertions in call order, including those following a failure.
/// IDs identify the original cases. The order of XML definitions is irrelevant.
pub fn evaluate(inputs: Inputs<'_>) -> [Observation; 5] {
    let [io, proof, time, count] = architecture(
        inputs.temporary_file_system,
        inputs.banned_symbols,
        inputs.banned_api_violations,
    );
    [io, proof, time, count, make_filter(inputs.makefile)]
}

/// Run the four architecture cases without requiring a Make selection.
pub fn architecture(
    temporary_file_system: &str,
    banned_symbols: &str,
    banned_api_violations: &str,
) -> [Observation; 4] {
    const ARCH: &str = "StrataLint.ArchitectureTests";
    const BANNED: &str = "StrataLint.ArchitectureTests.BannedApiCoverageTests";
    [
        observe(
            ARCH,
            "StrataLint.ArchitectureTests.RepositoryIoAccessPolicyTests",
            "TemporaryFileSystemEveryPathBearingApiRoutesThroughEnsureTemporaryPath",
            "ffe0a2f3-2814-3dd1-1105-164dabd6de25",
            csharp::wrappers(temporary_file_system),
        ),
        observe(
            ARCH,
            BANNED,
            "CompileProofComparesEveryMarkedLineWithAnRs0030Diagnostic",
            "ca3e108a-8119-b1ed-39db-22a1bed5a3c3",
            banned::exercise_validator(banned_api_violations),
        ),
        observe(
            ARCH,
            BANNED,
            "DeterminismBanNamesEveryWallClockAndDelaySymbol",
            "15f516c4-6e59-d8c3-65cd-8915d4566b37",
            banned::determinism(banned_symbols),
        ),
        observe(
            ARCH,
            BANNED,
            "CompileFailProofMarksEveryExpectedDiagnosticLine",
            "e1e987d1-adef-4e50-6988-ad93e6496810",
            banned::marker_count(banned_api_violations),
        ),
    ]
}

/// Check the Make declaration independently of the entry point's exact preflight.
pub fn make_filter(makefile: &str) -> Observation {
    observe(
        "StrataLint.WorkflowScript.Tests",
        "StrataLint.WorkflowScript.Tests.MakeWorkflowTests",
        "CheckFastFilterIsNonEmptyAndPinsRequiredRepositoryChecks",
        "5ecaa6c7-1e5c-be6e-c051-63b67ce1b7bc",
        make::selection(makefile),
    )
}
