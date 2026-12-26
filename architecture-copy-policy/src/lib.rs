//! Native, individually timed WorktreeCopyPolicyTests observations.
#![forbid(unsafe_code)]

mod git;
mod policy;

pub use policy::{Case, FailureKind, Outcome};
use policy::{Next, Step};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

const ASSEMBLY: &str = "StrataLint.ArchitectureTests";
const CLASS: &str = "StrataLint.ArchitectureTests.WorktreeCopyPolicyTests";
const TIMEOUT: Duration = Duration::from_secs(300);
const CLEAN: &[u8] = b"# canonical copy implementation\n";
const VIOLATION: &[u8] = b"# cp -c source destination\n";

/// Execution order observed in the selected assembly. Selection can also
/// address any individual case by ID before starting its clock.
pub const CASES: [Case; 5] = [
    Case::Unstaged,
    Case::Staged,
    Case::Untracked,
    Case::Committed,
    Case::Checkout,
];

/// Supply the resolved checkout and an absolute trusted Git executable.
/// No issued source, Git index copy or prior observations are inputs.
#[derive(Clone, Copy, Debug)]
pub struct Inputs<'a> {
    pub checkout: &'a Path,
    pub git: &'a Path,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Observation {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    pub display_name: String,
    pub outcome: Outcome,
}

impl Case {
    pub fn test_id(self) -> &'static str {
        match self {
            Self::Unstaged => "ce7e004c-3577-3391-fd02-9058540e1e0d",
            Self::Staged => "717d7b24-bcc7-b900-d76d-ee8d7d3e8804",
            Self::Untracked => "cc90a105-e75e-cc5b-a8e8-5dda325f0196",
            Self::Committed => "eda52c3b-9ada-1874-ec86-c461dba0cc23",
            Self::Checkout => "96599045-b64d-8b99-eac4-fcbf020442f8",
        }
    }

    pub fn method_name(self) -> &'static str {
        match self {
            Self::Checkout => "ExecutableSourcesUseTheCanonicalCopyImplementation",
            _ => "CandidateSourceViolationsAreRejected",
        }
    }

    pub fn display_name(self) -> String {
        let name = format!("{CLASS}.{}", self.method_name());
        let state = match self {
            Self::Checkout => return name,
            Self::Unstaged => "unstaged",
            Self::Staged => "staged",
            Self::Untracked => "untracked",
            Self::Committed => "committed",
        };
        format!("{name}(state: \"{state}\")")
    }

    #[must_use]
    pub fn execute(self, inputs: Inputs<'_>) -> Observation {
        self.execute_git(inputs, None)
    }

    /// Stop this case's Git group on a nonzero signal and reap the direct child.
    /// The caller owns signal handling and must keep the flag set until return.
    /// Check it again before publishing a result or starting another case.
    #[must_use]
    pub fn execute_cancellable(self, inputs: Inputs<'_>, cancelled: &AtomicUsize) -> Observation {
        self.execute_git(inputs, Some(cancelled))
    }

    fn execute_git(self, inputs: Inputs<'_>, cancelled: Option<&AtomicUsize>) -> Observation {
        if let Err(error) = git::check_cancelled(cancelled) {
            return self.observation(error);
        }
        let mut row = self.execute_with(inputs.checkout, |root, args| {
            git::run(
                inputs.git,
                root,
                args,
                self != Case::Checkout,
                TIMEOUT,
                cancelled,
            )
        });
        if let Some(flag) = cancelled {
            row.outcome = policy::finish(row.outcome, flag.load(Ordering::SeqCst));
        }
        row
    }

    fn execute_with(
        self,
        checkout: &Path,
        mut git: impl FnMut(&Path, &[&str]) -> Result<Output, Outcome>,
    ) -> Observation {
        let result = match policy::first(self) {
            Step::Checkout => {
                if checkout.is_absolute() && checkout.is_dir() {
                    self.run(checkout, Step::Checkout, &mut git)
                } else {
                    Err(Outcome::Error {
                        message: format!(
                            "Expected an absolute architecture test checkout at '{}'.",
                            checkout.display()
                        ),
                    })
                }
            }
            step => self.fixture(checkout, step, &mut git),
        };
        self.observation(result.err().unwrap_or(Outcome::Passed))
    }

    fn observation(self, outcome: Outcome) -> Observation {
        Observation {
            assembly: ASSEMBLY,
            class_name: CLASS,
            method_name: self.method_name(),
            test_id: self.test_id(),
            display_name: self.display_name(),
            outcome,
        }
    }

    fn fixture(
        self,
        checkout: &Path,
        first: Step,
        git: &mut impl FnMut(&Path, &[&str]) -> Result<Output, Outcome>,
    ) -> Result<(), Outcome> {
        let parent = std::env::temp_dir().canonicalize()?;
        if checkout
            .canonicalize()
            .is_ok_and(|root| parent.starts_with(root))
        {
            return Err(Outcome::Error {
                message: "temporary directory is inside the invoking checkout".into(),
            });
        }
        let tmp = tempfile::Builder::new()
            .prefix("architecture-copy-")
            .tempdir_in(parent)?;
        let result = self.run(tmp.path(), first, git);
        // Always attempt removal. Preserve the original failure if both fail.
        let owned = tmp.keep();
        let cleaned = cleanup(|| fs::remove_dir_all(&owned), std::thread::sleep);
        result?;
        cleaned?;
        Ok(())
    }

    fn run(
        self,
        root: &Path,
        mut step: Step,
        git: &mut impl FnMut(&Path, &[&str]) -> Result<Output, Outcome>,
    ) -> Result<(), Outcome> {
        let scan = policy::scan();
        let source = root.join("tools/candidate.py");
        loop {
            let output = match step {
                Step::Checkout | Step::ScanClean | Step::ScanViolation => git(root, &scan)?,
                Step::Init => git(root, &["init", "--quiet"])?,
                Step::Base | Step::CommitClean | Step::CommitViolation => {
                    let mut args = vec![
                        "-c",
                        "user.name=Fixture",
                        "-c",
                        "user.email=fixture@example.invalid",
                        "commit",
                        "--quiet",
                    ];
                    if step == Step::Base {
                        args.push("--allow-empty");
                    }
                    args.extend([
                        "-m",
                        match step {
                            Step::Base => "base",
                            Step::CommitClean => "source",
                            _ => "violation",
                        },
                    ]);
                    git(root, &args)?
                }
                Step::AddClean | Step::AddViolation => git(root, &["add", "."])?,
                Step::WriteClean => {
                    fs::create_dir_all(root.join("tools"))?;
                    fs::write(&source, CLEAN)?;
                    Output::default()
                }
                Step::WriteViolation => {
                    fs::write(&source, VIOLATION)?;
                    Output::default()
                }
            };
            let witness =
                step == Step::ScanViolation && output.exit == 0 && policy::witness(&output.stdout);
            let decision = policy::advance(self, step, output.exit, witness);
            let message = match decision {
                Next::Run(next) => {
                    step = next;
                    continue;
                }
                Next::Pass => return Ok(()),
                Next::CheckoutFailure => String::from_utf8_lossy(&output.stdout).into_owned(),
                Next::WrongExit(expected) => format!(
                    "Assert.Equal() Failure: Values differ\nExpected: {expected}\nActual:   {}",
                    output.exit
                ),
                Next::MissingWitness => format!(
                    "Assert.Contains() Failure: Sub-string not found\nString:    {}\nNot found: \"tools/candidate.py:1:\"",
                    preview(&String::from_utf8_lossy(&output.stdout))
                ),
            };
            return Err(policy::assertion(decision, message));
        }
    }
}

#[derive(Default, Debug)]
struct Output {
    exit: i32,
    stdout: Vec<u8>,
}

impl From<std::io::Error> for Outcome {
    fn from(error: std::io::Error) -> Self {
        Self::Error {
            message: error.to_string(),
        }
    }
}

/// Convenience entry for callers without a per-case clock.
#[must_use]
pub fn evaluate(inputs: Inputs<'_>) -> [Observation; 5] {
    CASES.map(|case| case.execute(inputs))
}

// xUnit bounds substring previews in UTF-16 units before escaping controls.
fn preview(text: &str) -> String {
    let units: Vec<_> = text.encode_utf16().take(41).collect();
    let mut out = String::from("\"");
    for ch in String::from_utf16_lossy(&units[..units.len().min(40)]).chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            '\\' => out.push_str("\\\\"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\x0b' => out.push_str("\\v"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    if units.len() > 40 {
        out.push_str("···");
    }
    out
}

// A short-lived Git maintenance worker can repopulate .git/objects
// during removal. Retry only this invocation's private repository.
fn cleanup(
    mut remove: impl FnMut() -> std::io::Result<()>,
    mut pause: impl FnMut(Duration),
) -> std::io::Result<()> {
    for attempt in 1..=40 {
        match remove() {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if attempt == 40 || e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(e);
            }
            Err(_) => pause(Duration::from_millis(25)),
        }
    }
    unreachable!()
}

#[cfg(test)]
#[path = "../tests/unit/copy.rs"]
mod tests;
