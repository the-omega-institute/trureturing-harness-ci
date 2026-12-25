//! Execute all check-fast assertions. Reports are an optional output only.
use check_fast_capacity as capacity;
use check_fast_policy as architecture;
use rustix::fs::{Mode, OFlags, open};
use std::{
    env,
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use trx_writer::{FailureKind, Observation, Outcome};
use uuid::Uuid;

pub mod policy;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn filter(makefile: &str) -> Result<&str> {
    let mut entries = makefile
        .lines()
        .filter_map(|line| line.strip_prefix("CHECK_FAST_FILTER :="));
    let selected = entries.next().unwrap_or_default().trim();
    match policy::accepts_filter(!selected.is_empty(), entries.next().is_some()) {
        1 => Err("missing CHECK_FAST_FILTER declaration".into()),
        2 => Err("duplicate CHECK_FAST_FILTER declaration".into()),
        _ => Ok(selected),
    }
}

pub fn check_selection(selected: &str) -> Result<()> {
    if !policy::same_bytes(
        selected.as_bytes(),
        architecture::required_filter().as_bytes(),
    ) {
        return Err("CHECK_FAST_FILTER differs from the published fast test selection".into());
    }
    Ok(())
}

pub const MATERIALS: [(&str, &str); 4] = [
    ("global.json", "compile-proof"),
    (
        "tools/Architecture/BannedSymbols.Determinism.txt",
        "compile-proof",
    ),
    (
        "tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs",
        "compile-proof",
    ),
    (
        "tools/TestSupport/StrataLint.TestSupport/TemporaryFileSystem.cs",
        "check-fast",
    ),
];

struct Sources {
    makefile: String,
    symbols: String,
    proof: String,
    wrappers: String,
}

// Follow symlinks as in the original overlay. Inspect the opened descriptor,
// so a path replaced by a FIFO cannot block preflight or bypass the check.
fn open_input(path: &Path) -> io::Result<fs::File> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY;
    let file = fs::File::from(open(path, flags, Mode::empty())?);
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the source path is neither a regular file nor a symlink to a regular file",
        ));
    }
    Ok(file)
}

impl Sources {
    fn read(host: &Path, install: &Path) -> Result<Self> {
        let makefile = io::read_to_string(open_input(&host.join("Makefile"))?)?;
        let selected = filter(&makefile)?;
        let published = io::read_to_string(open_input(&install.join("check-fast/filter"))?)?;
        if !policy::same_bytes(selected.as_bytes(), published.trim_end().as_bytes()) {
            return Err("CHECK_FAST_FILTER differs from the published fast test selection".into());
        }
        check_selection(selected)?;
        let full = host.join("tools/StrataLint.sln").is_file();
        let read = |(path, directory): (&str, &str)| -> io::Result<Vec<u8>> {
            let local = host.join(path);
            let source = if policy::use_local(full, !full && local.try_exists()?) {
                local
            } else {
                install.join(directory).join(path)
            };
            let mut bytes = Vec::new();
            open_input(&source)?.read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        // Both repository layout helpers require global.json as a root marker.
        // SDK selection was a separate concern of the managed launcher.
        let [global, symbols, proof, wrappers] = MATERIALS;
        read(global)?;
        Ok(Self {
            makefile,
            symbols: capacity::decode_text(&read(symbols)?),
            proof: capacity::decode_text(&read(proof)?),
            wrappers: capacity::decode_text(&read(wrappers)?),
        })
    }

    fn selected(&self) -> Vec<Case<'_>> {
        let policies = architecture::selected(architecture::Inputs {
            temporary_file_system: &self.wrappers,
            banned_symbols: &self.symbols,
            banned_api_violations: &self.proof,
            makefile: self
                .makefile
                .strip_prefix('\u{feff}')
                .unwrap_or(&self.makefile),
        });
        capacity::CASES
            .into_iter()
            .map(Case::Capacity)
            .chain(
                policies
                    .into_iter()
                    .map(|(case, text)| Case::Policy(case, text)),
            )
            .collect()
    }
}

#[derive(Clone, Copy)]
enum Case<'a> {
    Capacity(capacity::Case),
    Policy(architecture::Case, &'a str),
}

fn capacity_outcome(outcome: capacity::Outcome) -> Outcome {
    match outcome {
        capacity::Outcome::Passed => Outcome::Passed,
        capacity::Outcome::Failed { kind, message } => Outcome::Failed {
            kind: match kind {
                capacity::FailureKind::Assertion => FailureKind::Assertion,
                capacity::FailureKind::InvalidOperation => FailureKind::InvalidOperation,
                capacity::FailureKind::ArgumentOutOfRange => FailureKind::ArgumentOutOfRange,
                capacity::FailureKind::DecoderFallback => FailureKind::DecoderFallback,
            },
            message,
        },
        capacity::Outcome::Error { message } => Outcome::Error { message },
    }
}

impl Case<'_> {
    fn id(self) -> &'static str {
        match self {
            Self::Capacity(case) => case.test_id(),
            Self::Policy(case, _) => case.test_id(),
        }
    }

    fn execute(self) -> Observation<'static> {
        match self {
            Self::Capacity(case) => {
                let o = case.execute();
                let outcome = capacity_outcome(o.outcome);
                Observation {
                    assembly: o.assembly,
                    class_name: o.class_name,
                    method_name: o.method_name,
                    display_name: o.display_name,
                    test_id: o.test_id,
                    outcome,
                    output: Default::default(),
                }
            }
            Self::Policy(case, text) => {
                let o = case.execute(text);
                let outcome = match o.outcome {
                    architecture::Outcome::Passed => Outcome::Passed,
                    architecture::Outcome::Failed { kind, message } => Outcome::Failed {
                        kind: match kind {
                            architecture::FailureKind::Assertion => FailureKind::Assertion,
                            architecture::FailureKind::InvalidOperation => {
                                FailureKind::InvalidOperation
                            }
                            architecture::FailureKind::ArgumentOutOfRange => {
                                FailureKind::ArgumentOutOfRange
                            }
                            architecture::FailureKind::UnsupportedSyntax => {
                                FailureKind::UnsupportedSyntax
                            }
                        },
                        message,
                    },
                };
                Observation {
                    assembly: o.assembly,
                    class_name: o.class_name,
                    method_name: o.method_name,
                    display_name: o.display_name,
                    test_id: o.test_id,
                    outcome,
                    output: Default::default(),
                }
            }
        }
    }
}

fn destination(host: &Path, requested: Option<&OsStr>) -> io::Result<Option<PathBuf>> {
    let name = requested.unwrap_or_default();
    if !policy::retain(requested.is_some(), name.is_empty()) {
        return Ok(None);
    }
    let parent = host.join(name);
    fs::create_dir_all(&parent)?;
    Ok(Some(
        tempfile::Builder::new()
            .prefix("invocation.")
            .tempdir_in(parent)?
            .keep(),
    ))
}

struct Receipt {
    id: u128,
    display: String,
    state: policy::State,
    message: Option<String>,
}

impl Receipt {
    fn capture(o: &Observation<'_>) -> Result<Self> {
        let (passed, fault, message) = match &o.outcome {
            Outcome::Passed => (true, false, None),
            Outcome::Failed { message, .. } => (false, false, Some(message.clone())),
            Outcome::Error { message } => (false, true, Some(message.clone())),
        };
        Ok(Self {
            id: Uuid::try_parse(o.test_id)?.as_u128(),
            display: o.display_name.clone(),
            state: policy::result_state(
                passed,
                fault,
                message.as_deref().is_some_and(|m| !m.trim().is_empty()),
            ),
            message,
        })
    }

    fn print(self, out: &mut dyn Write, err: &mut dyn Write) -> io::Result<policy::Observed> {
        let name = self.display;
        if let Some(message) = self.message {
            // The authoritative diagnostic goes to stdout. Losing the redundant
            // stderr marker must not hide it or skip the remaining assertions.
            let _ = writeln!(err, "    {name} [FAIL]");
            writeln!(out, "  Failed {name}\n  Error Message:\n{message}")?;
        } else {
            writeln!(out, "  Passed {name}")?;
        }
        Ok(policy::Observed {
            id: self.id,
            state: self.state,
        })
    }
}

// Only an explicit export brackets calls with the writer's timestamps.
// Capture the outcome from the actual call before handing it to the writer.
fn observe(case: Case<'_>, writer: Option<&mut trx_writer::Run<'static>>) -> Result<Receipt> {
    let Some(run) = writer else {
        return Receipt::capture(&case.execute());
    };
    let mut receipt = None;
    run.execute(|| {
        let o = case.execute();
        receipt = Some(Receipt::capture(&o));
        o
    })?;
    receipt.ok_or("missing check-fast observation")?
}

fn execute(
    cases: &[Case<'_>],
    host: &Path,
    requested: Option<&OsStr>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32> {
    let plan = cases
        .iter()
        .map(|case| Uuid::try_parse(case.id()).map(|v| v.as_u128()))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if !policy::valid_selection(&plan) {
        return Err("invalid check-fast test selection".into());
    }
    let directory = destination(host, requested)?;
    let mut writer = directory
        .as_ref()
        .map(|_| trx_writer::Run::start(plan.len()))
        .transpose()?;
    let mut rows = Vec::with_capacity(plan.len());
    for &case in cases {
        let receipt = observe(case, writer.as_mut())?;
        rows.push(receipt.print(out, err)?);
    }
    let exit = policy::verdict(&plan, &rows);
    let passed = policy::count_passed(&rows);
    if let (Some(run), Some(dir)) = (writer, directory.as_ref()) {
        let summary = run.finish(dir)?;
        if !policy::matches_export(
            rows.len(),
            passed,
            exit,
            summary.total,
            summary.passed,
            summary.is_success(),
        ) {
            return Err("check-fast export summary disagrees with execution".into());
        }
    }
    if exit == 0 {
        writeln!(out, "\nTest Run Successful.")?;
    } else {
        let _ = writeln!(err, "Test Run Failed.");
    }
    writeln!(out, "Total tests: {}\n     Passed: {passed}", rows.len())?;
    if passed < rows.len() {
        writeln!(out, "     Failed: {}", rows.len() - passed)?;
    }
    if let Some(dir) = directory {
        writeln!(out, "Results File: {}", dir.join("canonical.trx").display())?;
    }
    if exit == 2 {
        return Err("invalid, incomplete or faulted check-fast execution".into());
    }
    Ok(exit)
}

pub fn run() -> Result<i32> {
    let host = env::current_dir()?;
    let executable = env::current_exe()?;
    let install = executable
        .parent()
        .ok_or("missing admission installation")?;
    let sources = Sources::read(&host, install)?;
    execute(
        &sources.selected(),
        &host,
        env::var_os("TEST_RESULTS_DIRECTORY").as_deref(),
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    )
}

#[cfg(test)]
#[path = "../tests/unit/installed.rs"]
mod installed;
