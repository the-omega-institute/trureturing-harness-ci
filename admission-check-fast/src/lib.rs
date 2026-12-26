//! Execute all check-fast assertions.
use check_fast_capacity as capacity;
use check_fast_policy as architecture;
use rustix::fs::{Mode, OFlags, open};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::fd::AsFd,
    path::Path,
};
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
        architecture::Material::BannedSymbols.relative_path(),
        "compile-proof",
    ),
    (
        architecture::Material::Violations.relative_path(),
        "compile-proof",
    ),
    (
        architecture::Material::TemporaryFileSystem.relative_path(),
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

impl Case<'_> {
    fn id(self) -> &'static str {
        match self {
            Self::Capacity(case) => case.test_id(),
            Self::Policy(case, _) => case.test_id(),
        }
    }

    fn execute(self, out: &mut dyn Write, err: &mut dyn Write) -> Result<policy::Observed> {
        let (test_id, name, message, fault) = match self {
            Self::Capacity(case) => {
                let o = case.execute();
                let (message, fault) = match o.outcome {
                    capacity::Outcome::Passed => (None, false),
                    capacity::Outcome::Failed { message, .. } => (Some(message), false),
                    capacity::Outcome::Error { message } => (Some(message), true),
                };
                (o.test_id, o.display_name, message, fault)
            }
            Self::Policy(case, text) => {
                let o = case.execute(text);
                let message = match o.outcome {
                    architecture::Outcome::Passed => None,
                    architecture::Outcome::Failed { message, .. } => Some(message),
                };
                (o.test_id, o.display_name, message, false)
            }
        };
        let id = Uuid::try_parse(test_id)?.as_u128();
        let state = policy::result_state(
            message.is_none(),
            fault,
            message.as_deref().is_some_and(|m| !m.trim().is_empty()),
        );
        if let Some(message) = message {
            // The authoritative diagnostic goes to stdout. Losing the redundant
            // stderr marker must not hide it or skip the remaining assertions.
            let _ = writeln!(err, "    {name} [FAIL]");
            writeln!(out, "  Failed {name}\n  Error Message:\n{message}")?;
        } else {
            writeln!(out, "  Passed {name}")?;
        }
        Ok(policy::Observed { id, state })
    }
}

fn execute(cases: &[Case<'_>], out: &mut dyn Write, err: &mut dyn Write) -> Result<i32> {
    let plan = cases
        .iter()
        .map(|case| Uuid::try_parse(case.id()).map(|v| v.as_u128()))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if !policy::valid_selection(&plan) {
        return Err("invalid check-fast test selection".into());
    }
    let mut rows = Vec::with_capacity(plan.len());
    for &case in cases {
        rows.push(case.execute(out, err)?);
    }
    let exit = policy::verdict(&plan, &rows);
    let passed = policy::count_passed(&rows);
    if exit == 0 {
        writeln!(out, "\nTest Run Successful.")?;
    } else {
        let _ = writeln!(err, "Test Run Failed.");
    }
    writeln!(out, "Total tests: {}\n     Passed: {passed}", rows.len())?;
    if passed < rows.len() {
        writeln!(out, "     Failed: {}", rows.len() - passed)?;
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
    // Stdout treats a bad descriptor as a successful write. Use a File so
    // an undelivered verdict reaches the infrastructure error path.
    let mut output = fs::File::from(io::stdout().as_fd().try_clone_to_owned()?);
    execute(&sources.selected(), &mut output, &mut io::stderr().lock())
}

#[cfg(test)]
#[path = "../tests/unit/installed.rs"]
mod installed;
