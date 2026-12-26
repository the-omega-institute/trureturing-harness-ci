use crate::{cases, filter, policy, report, runner};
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

const ASSEMBLY: &str = "StrataLint.Runtime.Tests";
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
    for case in cases::cases() {
        let class = case.class;
        let method = case.method;
        let qualified = format!("{class}.{method}");
        let name = format!("{qualified}{}", case.arguments);
        if filter::selected(filter, &qualified, &name)? {
            let hash = Sha256::digest(&name);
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
    let mut guards = Vec::new();
    runner::listen()?;
    let mut run = Run::start(selected.len())?;
    for (case, class, method, name, id) in &selected {
        run.execute(|| {
            runner::propagate();
            let result = (case.check)();
            runner::propagate();
            let outcome = match result {
                Ok(()) => Outcome::Passed,
                Err(e) if e.kind == runner::Kind::Skip => {
                    guards.push((id.as_str(), name.as_str(), e.message.clone()));
                    Outcome::Error {
                        message: e.message.to_string(),
                    }
                }
                Err(e) => {
                    let message = e.message.to_string();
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
    let summary = if guards.is_empty() {
        run.finish(&directory)?
    } else {
        report::interrupted(run, &directory, &guards)?
    };
    let code = policy::verdict(
        selected.len(),
        summary.total,
        summary.passed,
        summary.failed,
        summary.error,
    );
    match code {
        0 => accept(methods)?,
        1 => (),
        _ if !guards.is_empty() => {
            return Err(format!(
                "TEST_EVIDENCE_FAILED INFRASTRUCTURE_UNRESOLVED count={} tests={}",
                guards.len(),
                guards
                    .iter()
                    .map(|(_, n, e)| format!("{n}: {e}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
            .into());
        }
        _ => return Err("TEST_EVIDENCE_FAILED unexpected result counts".into()),
    }
    Ok(code)
}

pub fn run() -> std::process::ExitCode {
    let result = execute();
    runner::propagate();
    match result {
        Ok(code) => code.into(),
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            2.into()
        }
    }
}
