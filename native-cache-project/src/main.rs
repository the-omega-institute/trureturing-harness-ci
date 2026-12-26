//! Installed project entry for the one registered Native Cache fact.
#![forbid(unsafe_code)]
mod filter;
mod lake;
mod policy;
mod report;
use std::{env, ffi::OsString, fs, process::ExitCode};
use trx_writer::{FailureKind, Observation, Outcome, Run};

const ASSEMBLY: &str = "StrataLint.Cache.Native.Tests";
const CLASS: &str = "StrataLint.Cache.Native.Tests.NativeCacheReuseTests";
const METHOD: &str = "MissingTransientSetupFilesDoNotInvalidateCompiledModules";
const USAGE: &str = "USAGE: trureturing-admission project-test PROJECT [--filter FILTER] (select a published canonical project)";

fn display_name() -> String {
    format!("{CLASS}.{METHOD}")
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
    let selected = filter::selected(filter)?;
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
    if !selected {
        report::unexecuted(&directory, None)?;
        return Err("TEST_EVIDENCE_FAILED dotnet test executed zero tests".into());
    }

    let mut run = Run::start(1)?;
    let mut guard = None;
    let mut failure = None;
    let id = report::identity();
    run.execute(|| {
        let outcome = match lake::run(&checkout) {
            Ok(()) => Outcome::Passed,
            Err(lake::Failure::Failed(message)) => {
                failure = Some(message.clone());
                Outcome::Failed {
                    kind: FailureKind::AssertTrueWithMessage,
                    message,
                }
            }
            Err(lake::Failure::Guard(reason)) => {
                guard = Some(reason.clone());
                Outcome::Error { message: reason }
            }
        };
        Observation {
            assembly: ASSEMBLY,
            class_name: CLASS,
            method_name: METHOD,
            display_name: display_name(),
            test_id: &id,
            outcome,
            output: Default::default(),
        }
    })?;
    if let Some(reason) = guard {
        // The shared writer publishes only executed cases. Do not publish
        // its interrupted observation as an assertion result.
        report::unexecuted(&directory, Some(&reason))?;
        return Err(format!(
            "TEST_EVIDENCE_FAILED INFRASTRUCTURE_UNRESOLVED count=1 tests={}: {reason}",
            display_name()
        )
        .into());
    }
    let summary = run.finish(&directory)?;
    let code = policy::verdict(summary.total, summary.passed, summary.failed);
    match code {
        0 => println!(
            "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={ASSEMBLY} evidence=trx executed={}",
            summary.passed
        ),
        1 => eprintln!(
            "Failed {}\n{}",
            display_name(),
            failure.as_deref().unwrap_or_default()
        ),
        _ => return Err("TEST_EVIDENCE_FAILED unexpected result counts".into()),
    }
    Ok(code)
}

fn main() -> ExitCode {
    match execute() {
        Ok(code) => code.into(),
        Err(error) => {
            eprintln!("{error}");
            2.into()
        }
    }
}
