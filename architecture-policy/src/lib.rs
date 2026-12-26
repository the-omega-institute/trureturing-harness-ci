//! StrataLint.ArchitectureTests over caller-selected, ordered files.
//! Production assembly references use [dependencies::Inputs].
//! Project registration and topology use [registration::Inputs].
//! See [Inputs] for the three independent enumerations and four direct lookups.
#![forbid(unsafe_code)]

mod diagnostic;
pub mod dispatch;
use dispatch::{FileCheck, Lookup, Query};
mod policy;
mod projects;
mod scans;
mod workflow;

pub use diagnostic::{list as collection, ordered as assert_ordered, quoted};
use policy::Encoding;
pub use policy::equal;
pub use scans::unrouted_hang_guard_calls;
use std::path::Path;

/// One candidate, with its repository identity and actual selected file.
#[derive(Debug, Clone, Copy)]
pub struct File<'a> {
    pub relative_path: &'a str,
    pub full_path: &'a Path,
}

/// The caller resolves and authenticates sources. Preserve enumeration order and
/// duplicates. Pass a lookup/enumeration error back to the runner before calling
/// this library. An empty successful enumeration is significant.
///
/// `files` corresponds to Enumerate, `tests` and `d5` to independent calls to
/// EnumerateDeclared for tools/tests and D5. The remaining fields are FilePath
/// results for the solution and the three test projects under tools/tests.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub files: &'a [File<'a>],
    pub tests: &'a [File<'a>],
    pub d5: &'a [File<'a>],
    pub solution: &'a Path,
    pub functional: &'a Path,
    pub architecture: &'a Path,
    pub scribe: &'a Path,
}

/// Compatible with the check-fast policy consumer's failure categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Assertion,
    InvalidOperation,
    ArgumentOutOfRange,
    UnsupportedSyntax,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed { kind: FailureKind, message: String },
}

/// Original xUnit identity and first failure of one executed assertion method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    pub display_name: String,
    pub outcome: Outcome,
}

type Check = Result<(), (FailureKind, String)>;
fn fail(message: impl Into<String>) -> Check {
    Err((FailureKind::Assertion, message.into()))
}

/// Read a candidate with the same BOM and text decoding as the architecture scans.
pub fn read(path: &Path) -> Result<String, (FailureKind, String)> {
    read_text(path, false).map(|(_, text)| text)
}

fn read_text(path: &Path, xml: bool) -> Result<(Encoding, String), (FailureKind, String)> {
    let raw = architecture_checkout::read_input(path).map_err(|e| {
        (
            FailureKind::InvalidOperation,
            format!("{}: {e}", path.display()),
        )
    })?;
    let (encoding, body) = detect(&raw, xml);
    let text = if xml && encoding == Encoding::Utf8 && raw.len() == body.len() {
        // Only the unmarked stream probes this byte before decoding UTF-8.
        if let [b'<', b'?', b'x', b'm', b'l', byte, ..] = body
            && !projects::valid_initial_unit(*byte)
        {
            return Err((
                FailureKind::UnsupportedSyntax,
                format!(
                    "{}: invalid or incompatible XML declaration",
                    path.display()
                ),
            ));
        }
        decode_unmarked_xml(body)
    } else {
        decode(body, encoding, xml)
    };
    let text = text.ok_or_else(|| {
        (
            FailureKind::UnsupportedSyntax,
            format!("{}: invalid XML character encoding", path.display()),
        )
    })?;
    Ok((encoding, text))
}

// Before detecting a stream encoding, XmlTextReader reads one code unit
// per byte through the declaration. Switching to UTF-8 repositions the
// stream using the UTF-8 byte count of those units. A BOM avoids this step.
fn decode_unmarked_xml(body: &[u8]) -> Option<String> {
    if body.starts_with(b"<?xml")
        && matches!(body.get(5), Some(b' ' | b'\t' | b'\r' | b'\n'))
        && let Some(end) = body.windows(2).position(|w| w == b"?>")
    {
        let (header, rest) = body.split_at(end + 2);
        let extra = policy::xml_resume_extra(header);
        if extra != 0 {
            let mut text: String = header.iter().copied().map(char::from).collect();
            text.push_str(std::str::from_utf8(rest.get(extra..)?).ok()?);
            return Some(text);
        }
    }
    decode(body, Encoding::Utf8, true)
}

// Only XML readers infer a byte order from the opening markup without a BOM.
fn detect(raw: &[u8], xml: bool) -> (Encoding, &[u8]) {
    use Encoding::*;
    match raw {
        [255, 254, 0, 0, tail @ ..] => (Utf32Le, tail),
        [0, 0, 254, 255, tail @ ..] => (Utf32Be, tail),
        [255, 254, tail @ ..] => (Utf16Le, tail),
        [254, 255, tail @ ..] => (Utf16Be, tail),
        [239, 187, 191, tail @ ..] => (Utf8, tail),
        [b'<', 0, 0, 0, ..] if xml => (Utf32Le, raw),
        [0, 0, 0, b'<', ..] if xml => (Utf32Be, raw),
        [b'<', 0, b'?', 0, ..] if xml => (Utf16Le, raw),
        [0, b'<', 0, b'?', ..] if xml => (Utf16Be, raw),
        _ => (Utf8, raw),
    }
}

// Plain text readers replace malformed sequences. Project XML must not
// silently recover by replacing a malformed sequence inside an ignored node.
fn decode(raw: &[u8], encoding: Encoding, strict: bool) -> Option<String> {
    let replacement = (!strict).then_some(char::REPLACEMENT_CHARACTER);
    if matches!(encoding, Encoding::Utf32Le | Encoding::Utf32Be) {
        return raw
            .chunks(4)
            .map(|chunk| {
                let Ok(bytes) = chunk.try_into() else {
                    return replacement;
                };
                let value = if encoding == Encoding::Utf32Le {
                    u32::from_le_bytes(bytes)
                } else {
                    u32::from_be_bytes(bytes)
                };
                char::from_u32(value).or(replacement)
            })
            .collect();
    }
    if matches!(encoding, Encoding::Utf16Le | Encoding::Utf16Be) {
        if strict && raw.len() % 2 == 1 {
            return None;
        }
        let words = raw.chunks(2).map(|chunk| {
            let Ok(bytes) = chunk.try_into() else {
                return 0xfffd;
            };
            if encoding == Encoding::Utf16Le {
                u16::from_le_bytes(bytes)
            } else {
                u16::from_be_bytes(bytes)
            }
        });
        return char::decode_utf16(words)
            .map(|c| c.ok().or(replacement))
            .collect();
    }
    if strict {
        std::str::from_utf8(raw).ok().map(str::to_owned)
    } else {
        Some(String::from_utf8_lossy(raw).into_owned())
    }
}

fn normalized(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn ordinal(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// A production method. Runners may time each execute call individually.
#[derive(Clone, Copy)]
pub struct Method {
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    check: FileCheck,
}

impl Method {
    /// Execute this method against the actual selected files.
    #[must_use]
    pub fn execute(&self, inputs: Inputs<'_>) -> Observation {
        observe(
            self.class_name,
            self.method_name,
            self.test_id,
            self.check.snapshot(inputs),
        )
    }
}

pub const ASSEMBLY: &str = "StrataLint.ArchitectureTests";

fn observe(
    class_name: &'static str,
    method_name: &'static str,
    test_id: &'static str,
    result: Check,
) -> Observation {
    let outcome = match result {
        Ok(()) => Outcome::Passed,
        Err((kind, message)) => Outcome::Failed { kind, message },
    };
    Observation {
        assembly: ASSEMBLY,
        class_name,
        method_name,
        test_id,
        display_name: format!("{class_name}.{method_name}"),
        outcome,
    }
}

macro_rules! method {
    ($class:literal, $method:literal, $id:literal, $check:expr $(, $query:expr)?) => {
        Method {
            class_name: concat!("StrataLint.ArchitectureTests.", $class),
            method_name: $method,
            test_id: $id,
            check: $check,
            $(query: $query,)?
        }
    };
}

pub mod dependencies;
pub mod registration;

/// Execution order is independent of TRX serialization order.
pub const METHODS: [Method; 13] = [
    method!(
        "HangGuardRoutingTests",
        "EveryHangGuardBudgetGoesThroughTheSkipClassifyingRunner",
        "fa387231-1f11-8429-8a9c-67c42731fa3f",
        FileCheck::Scan(Query::Current, scans::hang)
    ),
    method!(
        "BoundedProcessRunnerBudgetTests",
        "ThirtySecondHangBudgetHasNoScatteredRepresentatives",
        "5ef3592d-ec45-0608-83ee-db244edf3aae",
        FileCheck::Scan(Query::Current, scans::budget)
    ),
    method!(
        "BoundedProcessRunnerBudgetTests",
        "TestScratchWallClockBridgeHasOneExactLocationPerCapability",
        "16dd256e-544b-6d8d-6be4-d3e931fa9a49",
        FileCheck::Scan(Query::Current, scans::bridge)
    ),
    method!(
        "ColdBuildBudgetReviewLineTests",
        "EnumerateDeclaredReturnsEveryTrackedFileUnderThePrefix",
        "ff1d93c7-5cdb-cb53-a990-baa65a850e4c",
        FileCheck::Compare(Query::Current, Query::DeclaredD5, scans::complete)
    ),
    method!(
        "ColdBuildBudgetReviewLineTests",
        "DeclaredD5LeanFilesIncludeTheProtectedFrontier",
        "5cb0751b-0cfd-e6f0-2eec-e25201b6dde0",
        FileCheck::Scan(Query::DeclaredD5, scans::frontier)
    ),
    method!(
        "WorkflowTestProhibitionTests",
        "TheScanSurfaceActuallyEnumeratesTheTestTree",
        "91f56d77-ce55-3fdc-5d28-961b9b8f4df3",
        FileCheck::Scan(Query::DeclaredTests, workflow::surface)
    ),
    method!(
        "WorkflowTestProhibitionTests",
        "EveryExemptionIsStillPresentAndStillNeedsIt",
        "9ebdeb86-f2d1-d53a-146a-13071f13be65",
        FileCheck::Compare(
            Query::DeclaredTests,
            Query::DeclaredTests,
            workflow::exemption
        )
    ),
    method!(
        "WorkflowTestProhibitionTests",
        "SyntheticWorkflowFixturesAreNotFlagged",
        "b361f0e6-f94f-45e4-3f02-761e48a81e69",
        FileCheck::Scan(Query::DeclaredTests, workflow::synthetic)
    ),
    method!(
        "WorkflowTestProhibitionTests",
        "NoTestSourceReadsTheRealWorkflow",
        "9a0f14d0-3e19-9a48-d7d1-74fbb1cda8be",
        FileCheck::Scan(Query::DeclaredTests, workflow::real)
    ),
    method!(
        "TestProjectTopologyPolicyTests",
        "CanonicalSolutionIncludesTruthOwnedTestProjectExactlyOnce",
        "ffab3fc8-c00f-df72-953e-dcc68031a305",
        FileCheck::Direct(Lookup::Solution, projects::solution)
    ),
    method!(
        "DependencyDirectionTests",
        "FunctionalTestsReferenceOnlyCliEngineAndScribe",
        "7bfadc72-2ba6-e34a-410e-640b107f2e9e",
        FileCheck::Direct(Lookup::Functional, |path| projects::references(
            path,
            projects::FUNCTIONAL
        ))
    ),
    method!(
        "DependencyDirectionTests",
        "ArchitectureTestsReferenceOnlyDeclaredDependencies",
        "a2511c49-9ee2-e665-26ce-26c7f804d131",
        FileCheck::Direct(Lookup::Architecture, |path| projects::references(
            path,
            projects::ARCHITECTURE
        ))
    ),
    method!(
        "DependencyDirectionTests",
        "ScribeTestsReferenceOnlyEngineAndScribe",
        "6e3f9a08-0e02-29b8-ce0b-0121a293febd",
        FileCheck::Direct(Lookup::Scribe, |path| projects::references(
            path,
            projects::SCRIBE
        ))
    ),
];

/// Execute each method in array order. An assertion, read or parse error is
/// local to the current method. No Git, test runner or TRX access is performed.
#[must_use]
pub fn evaluate(inputs: Inputs<'_>) -> [Observation; 13] {
    METHODS.map(|method| method.execute(inputs))
}
