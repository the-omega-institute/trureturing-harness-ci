//! A disposable repository, with a fresh current projection at each assertion.
use crate::{
    FailureKind, Outcome, TypedOutcome, assertion, difference, error,
    policy::{self, Next, Step},
};
use architecture_policy::{
    File, assert_ordered, collection, equal, quoted, read, unrouted_hang_guard_calls,
};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use trureturing_ci_detect::source_entry::{
    FixtureError, FixtureInventoryError, fixture_files_typed, fixture_files_typed_cancellable,
    fixture_setup, fixture_setup_cancellable,
};

const CANDIDATE: &str = "tools/tests/Candidate.cs";
const VIOLATION: &str =
    "BoundedProcessRunner.Run(\"tool\", [], \".\", BoundedProcessRunner.HangDetectionBudget);\n";
const CLEAN: &str = "// canonical process routing\n";
const HANG_GUARD: Duration = Duration::from_secs(300);
const OUTPUT_LIMIT: usize = 1024 * 1024;

fn command(git: &Path) -> Command {
    let mut cmd = Command::new(git);
    // Match the copy fixture's repository isolation. Keep config selection,
    // including the global excludes file, effective for all twelve commands.
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_QUARANTINE_PATH",
        "GIT_SHALLOW_FILE",
        "GIT_GRAFT_FILE",
        "GIT_REPLACE_REF_BASE",
        "GIT_NO_REPLACE_OBJECTS",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

fn invalid(message: String) -> Outcome {
    Outcome::Failed {
        kind: FailureKind::InvalidOperation,
        message,
    }
}

// Only typed inventory timeouts carry the process reader's completion snapshot.
// xUnit renders a recorded inner exception on a separate line.
fn inventory_timeout(detail: &str) -> String {
    let mut message = format!("System.TimeoutException : {detail}");
    if let Some((_, snapshot)) = detail.split_once("; completion observations [")
        && let Some((_, cause)) = snapshot.split_once("; exception-type=")
        && let Some((kind, tail)) = cause.split_once("; exception-message=")
        && let Some((reason, _)) = tail.split_once("; token=")
        && !kind.is_empty()
    {
        message.push_str(&format!("\n---- {kind} : {reason}"));
    }
    message
}

// Retain the original detail until the caller selects a reporting contract.
pub(super) enum RawOutcome {
    Standard(Outcome),
    Decoder(String),
}

impl<T: Into<Outcome>> From<T> for RawOutcome {
    fn from(value: T) -> Self {
        Self::Standard(value.into())
    }
}

impl RawOutcome {
    pub(super) fn legacy(self) -> Outcome {
        match self {
            Self::Standard(outcome) => outcome,
            Self::Decoder(detail) => invalid(detail),
        }
    }

    pub(super) fn typed(self) -> TypedOutcome {
        match self {
            Self::Standard(outcome) => TypedOutcome::Standard(outcome),
            Self::Decoder(detail) => TypedOutcome::DecoderFallback {
                message: format!("System.Text.DecoderFallbackException : {detail}"),
            },
        }
    }
}

fn git_error(failure: FixtureInventoryError, step: Step) -> RawOutcome {
    use policy::{GitFault, GitResult};
    let (fault, detail) = match failure {
        FixtureInventoryError::DecoderFallback(message) => (GitFault::Decoder, message),
        FixtureInventoryError::Standard(error) => match error {
            FixtureError::Launch(message) => (GitFault::Launch, message),
            FixtureError::Timeout(message) => (GitFault::Timeout, message),
            FixtureError::Invalid(message) => (GitFault::Invalid, message),
        },
    };
    let outcome = match policy::git_result(step, fault) {
        GitResult::DecoderFallback => return RawOutcome::Decoder(detail),
        GitResult::LaunchFailed => Outcome::LaunchFailed {
            message: format!("System.ComponentModel.Win32Exception : {detail}"),
        },
        GitResult::InventoryTimeout => Outcome::InventoryTimeout {
            message: inventory_timeout(&detail),
        },
        GitResult::SetupTimeout => Outcome::Skipped {
            message: format!("infrastructure-hang-guard expired for git: {detail}"),
        },
        GitResult::InvalidOperation => invalid(detail),
    };
    outcome.into()
}

pub(super) fn execute(
    checkout: &Path,
    git: &Path,
    cancelled: Option<&AtomicUsize>,
) -> Result<(), RawOutcome> {
    let interrupted = || cancelled.is_some_and(|flag| flag.load(Ordering::SeqCst) != 0);
    if interrupted() {
        return Err(error("Git fixture interrupted").into());
    }
    if !git.is_absolute() {
        return Err(error("expected an absolute trusted Git executable").into());
    }
    let parent = std::env::temp_dir().canonicalize()?;
    if parent.starts_with(checkout.canonicalize()?) {
        return Err(error("temporary directory is inside the invoking checkout").into());
    }
    let result = fixture(
        &parent,
        |root, args, timeout, limit| {
            let mut cmd = command(git);
            cmd.args(args);
            match cancelled {
                Some(flag) => fixture_setup_cancellable(root, cmd, timeout, limit, flag),
                None => fixture_setup(root, cmd, timeout, limit),
            }
        },
        |root| match cancelled {
            Some(flag) => fixture_files_typed_cancellable(root, || command(git), flag),
            None => fixture_files_typed(root, || command(git)),
        },
    );
    // Preserve a terminal disposal error even if the signal arrived while
    // removing the fixture. The caller still owns the pending signal.
    match result {
        Err(RawOutcome::Standard(Outcome::Error { .. })) => result,
        _ if interrupted() => Err(error("Git fixture interrupted").into()),
        _ => result,
    }
}

fn fixture(
    parent: &Path,
    mut setup: impl FnMut(&Path, &[&str], Duration, usize) -> Result<i32, FixtureError>,
    mut enumerate: impl FnMut(&Path) -> Result<Vec<String>, FixtureInventoryError>,
) -> Result<(), RawOutcome> {
    let tmp = tempfile::Builder::new()
        .prefix("architecture-cold-")
        .tempdir_in(parent)?;
    let root = tmp.path();
    let file = root.join(CANDIDATE);
    let mut run = || -> Result<(), RawOutcome> {
        let mut step = Step::Init;
        loop {
            let mut exit = 0;
            let mut items = Vec::new();
            match step {
                Step::Init | Step::Add => {
                    let args = if step == Step::Init {
                        ["init", "--quiet"]
                    } else {
                        ["add", "."]
                    };
                    exit = setup(root, &args, HANG_GUARD, OUTPUT_LIMIT)
                        .map_err(|e| git_error(FixtureInventoryError::Standard(e), step))?;
                }
                Step::Write => {
                    fs::create_dir_all(root.join("tools/tests"))?;
                    fs::write(&file, VIOLATION)?;
                }
                Step::Declared => {
                    let paths = enumerate(root).map_err(|e| git_error(e, step))?;
                    let declared = paths
                        .iter()
                        .map(String::as_str)
                        .filter(|p| policy::declared(p.as_bytes(), b"tools/tests/"))
                        .collect::<Vec<_>>();
                    assert_ordered(&[CANDIDATE], &declared)?;
                }
                Step::Read | Step::Empty => {
                    items = enumerate(root).map_err(|e| git_error(e, step))?
                }
                Step::Violation | Step::Clean => {
                    let paths = enumerate(root).map_err(|e| git_error(e, step))?;
                    let full: Vec<_> = paths.iter().map(|p| root.join(p)).collect();
                    let files = paths
                        .iter()
                        .zip(&full)
                        .map(|(relative_path, full_path)| File {
                            relative_path,
                            full_path,
                        })
                        .collect::<Vec<_>>();
                    items = unrouted_hang_guard_calls(&files)?;
                }
                Step::Rewrite => fs::write(&file, CLEAN)?,
                Step::Delete => fs::remove_file(&file)?,
            }
            match policy::advance(step, exit, items.len()) {
                Next::Run(next) => {
                    if step == Step::Read {
                        let actual = read(&root.join(&items[0]))?;
                        if !equal(VIOLATION.as_bytes(), actual.as_bytes()) {
                            return Err(assertion(check_fast_capacity::string_difference(
                                VIOLATION, &actual,
                            ))
                            .into());
                        }
                    }
                    step = next;
                }
                Next::Exit => return Err(difference(0, exit).into()),
                Next::Single | Next::Nonempty => return Err(cardinality(step, root, &items).into()),
                Next::Pass => return Ok(()),
            }
        }
    };
    let result = run();
    let owned = tmp.keep();
    cleanup(|| fs::remove_dir_all(&owned), std::thread::sleep)?;
    result
}

fn cardinality(step: Step, root: &Path, items: &[String]) -> Outcome {
    let list = collection(items.iter().map(|item| {
        if matches!(step, Step::Read | Step::Empty) {
            format!(
                "({}, {})",
                quoted(item),
                quoted(&root.join(item).to_string_lossy())
            )
        } else {
            quoted(item)
        }
    }));
    if matches!(step, Step::Clean | Step::Empty) {
        assertion(format!(
            "Assert.Empty() Failure: Collection was not empty\nCollection: {list}"
        ))
    } else if items.is_empty() {
        assertion("Assert.Single() Failure: The collection was empty")
    } else {
        assertion(format!(
            "Assert.Single() Failure: The collection contained {} items\nCollection: {list}",
            items.len()
        ))
    }
}

// TestDirectoryCleanup retries transient I/O failures from Git maintenance.
// Dispose runs even on a failed assertion and a terminal cleanup error escapes.
fn cleanup(
    mut remove: impl FnMut() -> std::io::Result<()>,
    mut pause: impl FnMut(Duration),
) -> std::io::Result<()> {
    for attempt in 1.. {
        match remove() {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if policy::retry(attempt, e.kind() == std::io::ErrorKind::PermissionDenied) => {
                pause(Duration::from_millis(25))
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

#[cfg(test)]
#[path = "../tests/production.rs"]
mod tests;
