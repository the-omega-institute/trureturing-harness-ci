//! Installed Configuration selector. Every policy input belongs to the test fixture.
#![forbid(unsafe_code)]
mod cases;
#[path = "../../repository-configuration-project/src/filter.rs"]
mod filter;
mod fixture;
mod model;
mod policy;
mod routes;

use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::Path,
};
use trx_writer::{FailureKind, Observation, Outcome, Run};
use uuid::Uuid;

type Check = Result<(), String>;

fn require(ok: bool, message: &str) -> Check {
    if ok { Ok(()) } else { Err(message.to_owned()) }
}

const ASSEMBLY: &str = "StrataLint.Configuration.Tests";
fn empty(directory: &Path) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(
        tmp,
        r#"<TestRun id="{}" xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">
<ResultSummary outcome="Completed"><Counters total="0" executed="0" passed="0" failed="0" error="0" timeout="0" aborted="0" notExecuted="0"/></ResultSummary></TestRun>"#,
        Uuid::new_v4()
    )?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(directory.join("canonical.trx"))
        .map_err(|e| e.error)?;
    Ok(())
}
const USAGE: &str = "USAGE: trureturing-admission project-test PROJECT [--filter FILTER] (select a published canonical project)";

// StdoutLock treats EBADF as a successful write. Use the descriptor
// directly for the required evidence line, including short writes.
fn accept(methods: usize) -> io::Result<()> {
    let line = format!(
        "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={ASSEMBLY} evidence=trx executed={methods}\n"
    );
    let output = io::stdout().lock();
    let mut remaining = line.as_bytes();
    while !remaining.is_empty() {
        match rustix::io::write(&output, remaining) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(count) => remaining = &remaining[count..],
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn execute() -> Result<u8, Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() != Some("project-test".as_ref()) {
        return Err(USAGE.into());
    }
    let args: Vec<OsString> = args.collect();
    let filter = args
        .get(2)
        .and_then(|arg| arg.to_str())
        .filter(|s| !s.trim().is_empty());
    if !policy::installed(
        args.first().ok_or(USAGE)?.as_encoded_bytes(),
        args.len(),
        args.get(1).map_or(&[], |s| s.as_encoded_bytes()),
        filter.is_some(),
    ) {
        return Err(USAGE.into());
    }
    let mut selected = Vec::new();
    let fixture = fixture::Fixture::default();
    for case in cases::cases() {
        let class = case.class;
        let method = case.method;
        let qualified = format!("{class}.{method}");
        let name = format!("{qualified}{}", case.arguments);
        if filter::selected(filter, &qualified, &name)? {
            // Truncated theory arguments can share a display name. Bind the full input.
            let hash = Sha256::new()
                .chain_update(&qualified)
                .chain_update(&case.identity)
                .finalize();
            let id = Uuid::new_v8(hash[..16].try_into().unwrap()).to_string();
            selected.push((case, class, method, name, id));
        }
    }
    let checkout = env::current_dir()?;
    let scratch;
    let directory = match env::var_os("TEST_RESULTS_DIRECTORY").filter(|s| !s.is_empty()) {
        Some(path) => {
            let base = checkout.join(path);
            fs::create_dir_all(&base)?;
            tempfile::Builder::new()
                .prefix("invocation.")
                .tempdir_in(base)?
                .keep()
        }
        None => {
            scratch = tempfile::tempdir()?;
            scratch.path().to_owned()
        }
    };
    if selected.is_empty() {
        empty(&directory)?;
        return Err("TEST_EVIDENCE_FAILED dotnet test executed zero tests".into());
    }
    let methods = selected
        .iter()
        .map(|row| (row.1, row.2))
        .collect::<std::collections::BTreeSet<_>>()
        .len();

    let mut run = Run::start(selected.len())?;
    for (case, class, method, name, id) in &selected {
        run.execute(|| {
            let result = (case.check)(&fixture);

            let outcome = match result {
                Ok(()) => Outcome::Passed,
                Err(message) => {
                    // A broken diagnostic sink must not truncate the invocation.
                    // Each assertion and its message are also retained in the TRX.
                    let _ = writeln!(io::stderr().lock(), "Failed {name}\n{message}");
                    Outcome::Failed {
                        kind: FailureKind::AssertTrueWithMessage,
                        message,
                    }
                }
            };
            Observation {
                assembly: ASSEMBLY,
                class_name: class,
                method_name: method,
                display_name: name.clone(),
                test_id: id,
                outcome,
                output: Default::default(),
            }
        })?;
    }
    let summary = run.finish(&directory)?;
    let code = policy::verdict(
        selected.len(),
        summary.total,
        summary.passed,
        summary.failed,
    );
    match code {
        0 => accept(methods)?,
        1 => (),
        _ => return Err("TEST_EVIDENCE_FAILED unexpected result counts".into()),
    }
    Ok(code)
}

fn main() -> std::process::ExitCode {
    let result = execute();

    match result {
        Ok(code) => code.into(),
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            2.into()
        }
    }
}
