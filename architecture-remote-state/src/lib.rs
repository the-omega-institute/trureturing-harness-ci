//! Syntax-only remote-state observations for StrataLint.ArchitectureTests.
#![forbid(unsafe_code)]
mod cases;
mod fixtures;
mod inspect;
mod policy;
mod syntax;
pub use cases::CASES;
pub use inspect::{Finding, inspect};
use policy::Verdict;
use std::path::Path;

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

pub const WORKTREE: &str = "tools/tests/StrataLint.Tests/Commands/WorktreeCommandTests.cs";
const ASSEMBLY: &str = "StrataLint.ArchitectureTests";
const CLASS: &str = "StrataLint.ArchitectureTests.RemoteStateEarlyFeedbackPolicyTests";

#[derive(Clone, Copy)]
enum Detail {
    LocationOnly,
    Operation(&'static str),
    Message(&'static str),
}

#[derive(Clone, Copy)]
enum Input {
    Empty(&'static str, &'static str),
    Single(&'static str, &'static str, usize, Detail),
    Revision(&'static str),
    LiveAndLoopback,
    Selected,
}

#[derive(Clone, Copy)]
pub struct Case {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    input: Input,
}

impl Case {
    pub fn display_name(self) -> String {
        let suffix = match self.input {
            Input::Revision(rev) => format!("(revision: \"{rev}\")"),
            Input::Selected => {
                "(relativePath: \"tools/tests/StrataLint.Tests/Commands/WorktreeComm\"···)"
                    .to_owned()
            }
            _ => String::new(),
        };
        format!("{}.{}{suffix}", self.class_name, self.method_name)
    }

    /// Only the inert-literals case opens a selected file. The caller owns
    /// authentication, override precedence, selection and per-case timing.
    pub fn required_path(self) -> Option<&'static str> {
        matches!(self.input, Input::Selected).then_some(WORKTREE)
    }

    pub fn execute(self, worktree_command_tests: &Path) -> Observation {
        self.execute_with(|_| std::fs::read(worktree_command_tests))
            .unwrap_or_else(|error| {
                self.observation(Err((
                    FailureKind::InvalidOperation,
                    format!("{}: {error}", worktree_command_tests.display()),
                )))
            })
    }

    fn observation(self, result: Check) -> Observation {
        let outcome = match result {
            Ok(()) => Outcome::Passed,
            Err((kind, message)) => Outcome::Failed { kind, message },
        };
        Observation {
            assembly: self.assembly,
            class_name: self.class_name,
            method_name: self.method_name,
            display_name: self.display_name(),
            test_id: self.test_id,
            outcome,
        }
    }

    /// Request the original bytes for the file theory only. Preserve the
    /// caller's error type across lookup and read failures.
    pub fn execute_with<E>(
        self,
        read: impl FnOnce(&'static str) -> Result<Vec<u8>, E>,
    ) -> Result<Observation, E> {
        use fixtures::*;
        let result = match self.input {
            Input::Empty(path, source) => check(path, source, None),
            Input::Single(path, source, line, detail) => check(path, source, Some((line, detail))),
            Input::Revision(rev) => check(
                "OtherRevisionTests.cs",
                &REVISION.replace("{{revision}}", rev),
                Some((6, Detail::Message("not head or base"))),
            ),
            Input::LiveAndLoopback => check(
                "RemoteApiTests.cs",
                LIVE,
                Some((6, Detail::Operation("remote API"))),
            )
            .and_then(|()| check("LoopbackApiTests.cs", LOOPBACK, None)),
            Input::Selected => check(WORKTREE, &decode(&read(WORKTREE)?), None),
        };
        Ok(self.observation(result))
    }
}

pub fn evaluate(worktree_command_tests: &Path) -> [Observation; 16] {
    CASES.map(|case| case.execute(worktree_command_tests))
}

fn decode(bytes: &[u8]) -> String {
    match bytes {
        [255, 254, 0, 0, tail @ ..] | [0, 0, 254, 255, tail @ ..] => {
            let (words, remainder) = tail.as_chunks::<4>();
            let mut text = words
                .iter()
                .map(|&unit| {
                    char::from_u32(if bytes[0] == 255 {
                        u32::from_le_bytes(unit)
                    } else {
                        u32::from_be_bytes(unit)
                    })
                    .unwrap_or(char::REPLACEMENT_CHARACTER)
                })
                .collect::<String>();
            if !remainder.is_empty() {
                text.push(char::REPLACEMENT_CHARACTER)
            }
            text
        }
        [255, 254, tail @ ..] | [254, 255, tail @ ..] => {
            let units = tail.chunks(2).map(|b| match b {
                [a, b] if bytes[0] == 255 => u16::from_le_bytes([*a, *b]),
                [a, b] => u16::from_be_bytes([*a, *b]),
                _ => 0xfffd,
            });
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        _ => String::from_utf8_lossy(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes))
            .into_owned(),
    }
}

fn check(path: &str, source: &str, expected: Option<(usize, Detail)>) -> Check {
    let findings = inspect(path, source);
    compare(path, &findings, expected)
}

fn compare(path: &str, findings: &[Finding], expected: Option<(usize, Detail)>) -> Check {
    let (line, detail) = expected.unwrap_or((0, Detail::LocationOnly));
    let first = findings.first();
    let result = policy::verdict(
        expected.is_some(),
        findings.len(),
        first.is_some_and(|f| f.path == path),
        first.is_some_and(|f| f.line == line),
        first.is_some_and(|f| match detail {
            Detail::LocationOnly => true,
            Detail::Operation(op) => f.operation == op,
            Detail::Message(part) => f.message.contains(part),
        }),
    );
    let message = match result {
        Verdict::Pass => return Ok(()),
        Verdict::Count if findings.is_empty() => {
            "Assert.Single() Failure: The collection was empty".to_owned()
        }
        Verdict::Count => {
            let items = findings
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            if expected.is_none() {
                format!("Assert.Empty() Failure: Collection was not empty\nCollection: [{items}]")
            } else {
                format!(
                    "Assert.Single() Failure: The collection contained {} items\nCollection: [{items}]",
                    findings.len()
                )
            }
        }
        Verdict::Location => format!(
            "Assert.Equal() Failure: Strings differ\nExpected: {path}:{line}\nActual: {}:{}",
            findings[0].path, findings[0].line
        ),
        Verdict::Detail => match detail {
            Detail::Message(part) => format!(
                "Assert.Contains() Failure: Sub-string not found\nString: {}\nNot found: {part}",
                findings[0].message
            ),
            Detail::Operation(op) => format!(
                "Assert.Equal() Failure: Strings differ\nExpected: {op}\nActual: {}",
                findings[0].operation
            ),
            Detail::LocationOnly => unreachable!(),
        },
    };
    Err((FailureKind::Assertion, message))
}

#[cfg(test)]
#[path = "../tests/unit/assertions.rs"]
mod tests;
