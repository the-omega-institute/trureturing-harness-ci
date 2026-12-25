//! Write one invocation's measured test outcomes. Selection and exit codes
//! belong to the runner. No test inventory or prior evidence is an input.
#![forbid(unsafe_code)]

mod policy;
mod xml;

pub use policy::{FailureKind, Outcome, Summary};
use std::{
    io::{self, BufWriter, Write},
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

/// Optional actual per-test output. Leave unavailable channels empty.
#[derive(Debug, Default)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub stack_trace: String,
}

/// The selected method's original identity and the result returned by its call.
/// Assembly is the logical stem. The display name includes all theory arguments.
#[derive(Debug)]
pub struct Observation<'a> {
    pub assembly: &'a str,
    pub class_name: &'a str,
    pub method_name: &'a str,
    pub display_name: String,
    pub test_id: &'a str,
    pub outcome: Outcome,
    pub output: Output,
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn timestamp() -> io::Result<Duration> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)
}

fn valid_text(s: &str) -> bool {
    s.chars().all(|c| policy::xml_char(c as u32))
}

impl Observation<'_> {
    fn validate(&self) -> io::Result<Uuid> {
        if !policy::identifier(self.assembly.as_bytes(), true)
            || self.assembly.to_ascii_lowercase().ends_with(".dll")
            || !policy::identifier(self.class_name.as_bytes(), true)
            || !policy::identifier(self.method_name.as_bytes(), false)
            || !policy::display(
                self.display_name.as_bytes(),
                format!("{}.{}", self.class_name, self.method_name).as_bytes(),
            )
        {
            return Err(invalid("invalid TRX test identity"));
        }
        let id = Uuid::try_parse(self.test_id).map_err(|_| invalid("invalid TRX test ID"))?;
        if self.test_id.len() != 36 || id.is_nil() {
            return Err(invalid("expected a nonzero hyphenated TRX test ID"));
        }
        let message = match &self.outcome {
            Outcome::Passed => {
                if !self.output.stack_trace.is_empty() {
                    return Err(invalid("a passing test cannot have a failure stack trace"));
                }
                ""
            }
            Outcome::Failed { message, .. } | Outcome::Error { message } => {
                if message.trim().is_empty() {
                    return Err(invalid("missing TRX failure message"));
                }
                message
            }
        };
        if ![
            message,
            &self.display_name,
            &self.output.stdout,
            &self.output.stderr,
            &self.output.stack_trace,
        ]
        .into_iter()
        .all(valid_text)
        {
            return Err(invalid("invalid XML character in TRX observation"));
        }
        Ok(id)
    }
}

struct Row<'a> {
    case: Observation<'a>,
    execution: Uuid,
    start: Duration,
    end: Duration,
    elapsed: Duration,
}

/// Records callbacks sequentially. An interrupted or invalid observation
/// permanently invalidates this invocation, including if a caller catches a panic.
pub struct Run<'a> {
    selected: usize,
    computer: String,
    started: Duration,
    rows: Vec<Row<'a>>,
    ids: Vec<u128>,
    poisoned: bool,
}

impl<'a> Run<'a> {
    /// Supply the actual number of selected rows, before running any of them.
    pub fn start(expected_rows: usize) -> io::Result<Self> {
        if !policy::valid_size(expected_rows) {
            return Err(invalid("invalid number of selected TRX tests"));
        }
        let computer = hostname::get()?
            .into_string()
            .map_err(|_| invalid("invalid hostname"))?;
        if computer.trim().is_empty() || !valid_text(&computer) {
            return Err(invalid("invalid TRX computer name"));
        }
        Ok(Self {
            selected: expected_rows,
            computer,
            started: timestamp()?,
            rows: Vec::new(),
            ids: Vec::new(),
            poisoned: false,
        })
    }

    fn last_time(&self) -> Duration {
        self.rows.last().map_or(self.started, |row| row.end)
    }

    fn reserve(&mut self, id: Uuid) -> io::Result<()> {
        if !policy::fresh(&self.ids, id.as_u128()) {
            return Err(invalid("duplicate or empty TRX identity"));
        }
        self.ids.push(id.as_u128());
        Ok(())
    }

    /// Invoke exactly one selected assertion. A failed assertion is a result,
    /// so the runner can continue to the next test. An Err stops publication.
    pub fn execute(&mut self, test: impl FnOnce() -> Observation<'a>) -> io::Result<()> {
        let ready = policy::can_execute(self.poisoned, self.rows.len(), self.selected);
        self.poisoned = true;
        if !ready {
            return Err(invalid("unexpected TRX execution or invalid invocation"));
        }
        let start = timestamp()?;
        let clock = Instant::now();
        let case = test();
        let elapsed = clock.elapsed();
        let end = timestamp()?;
        if !policy::ordered(
            self.last_time().as_nanos(),
            start.as_nanos(),
            end.as_nanos(),
        ) {
            return Err(invalid("TRX wall clock moved backwards"));
        }
        self.reserve(case.validate()?)?;
        let execution = Uuid::new_v4();
        self.reserve(execution)?;
        self.rows.push(Row {
            case,
            execution,
            start,
            end,
            elapsed,
        });
        self.poisoned = false;
        Ok(())
    }

    /// Publish one complete document in the caller's existing invocation directory.
    /// Returns counts even when tests failed. Never replace an existing report.
    pub fn finish(mut self, directory: &Path) -> io::Result<Summary> {
        if !policy::complete(self.poisoned, self.rows.len(), self.selected) {
            return Err(invalid("incomplete or invalid TRX invocation"));
        }
        let finished = timestamp()?;
        if !policy::ordered(
            self.started.as_nanos(),
            self.last_time().as_nanos(),
            finished.as_nanos(),
        ) {
            return Err(invalid("TRX wall clock moved backwards"));
        }
        let run_id = Uuid::new_v4();
        self.reserve(run_id)?;
        let settings_id = Uuid::new_v4();
        self.reserve(settings_id)?;
        let states = self
            .rows
            .iter()
            .map(|r| r.case.outcome.state())
            .collect::<Vec<_>>();
        let summary = policy::summarize(&states);
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Request ordinary report permissions at creation so umask still applies.
            builder.permissions(std::fs::Permissions::from_mode(0o666));
        }
        let mut file = builder.tempfile_in(directory)?;
        {
            let mut out = BufWriter::new(&mut file);
            xml::write(&mut out, &self, run_id, settings_id, finished, &summary)?;
            out.flush()?;
        }
        file.as_file().sync_all()?;
        file.persist_noclobber(directory.join("canonical.trx"))
            .map_err(|e| e.error)?;
        Ok(summary)
    }
}
