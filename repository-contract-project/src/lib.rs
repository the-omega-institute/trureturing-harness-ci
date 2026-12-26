//! Standalone installed project. The executable supplies verified caller data.
#![forbid(unsafe_code)]
mod callers;
mod filter;
pub mod inputs;
mod make;
mod policy;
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

const ASSEMBLY: &str = "StrataLint.RepositoryContract.Tests";
const CLASS: &str = "StrataLint.RepositoryContract.Tests.CliVerbLinkageTests";
#[derive(Clone, Copy, Eq, PartialEq)]
enum Case {
    Deposit,
    Linkage,
    Emit,
    Release,
}
const CASES: [(Case, &str); 4] = [
    (
        Case::Deposit,
        "DepositWorkflowInvokesRegisteredFreezeCommands",
    ),
    (
        Case::Linkage,
        "EveryCliVerbTheRepositoryInvokesIsImplemented",
    ),
    (Case::Emit, "ScribeEmissionRemainsVisibleToTheExtractor"),
    (Case::Release, "ReleaseCommandsRemainVisibleToTheExtractor"),
];

fn check(case: Case, root: &Path, data: &inputs::Inputs) -> Result<(), String> {
    match case {
        Case::Deposit => make::check(root, "deposit")?,
        Case::Emit => make::check(root, "emit")?,
        Case::Release => make::check(root, "scribe-release")?,
        Case::Linkage => (),
    }
    callers::check(root, data, case)
}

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

pub fn execute(
    load: impl FnOnce() -> io::Result<inputs::Inputs>,
) -> Result<u8, Box<dyn std::error::Error>> {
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
    for (case, method) in CASES {
        let name = format!("{CLASS}.{method}");
        if filter::selected(filter, &name)? {
            let hash = Sha256::digest(&name);
            let id = Uuid::new_v8(hash[..16].try_into().unwrap()).to_string();
            selected.push((case, method, name, id));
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
    let data = load()?;
    let mut run = Run::start(selected.len())?;
    for (case, method, name, id) in &selected {
        run.execute(|| {
            let outcome = match check(*case, &checkout, &data) {
                Ok(()) => Outcome::Passed,
                Err(message) => {
                    eprintln!("Failed {name}\n{message}");
                    Outcome::Failed {
                        kind: FailureKind::AssertTrueWithMessage,
                        message,
                    }
                }
            };
            Observation {
                assembly: ASSEMBLY,
                class_name: CLASS,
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
        0 => println!(
            "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={ASSEMBLY} evidence=trx executed={}",
            summary.passed
        ),
        1 => (),
        _ => return Err("TEST_EVIDENCE_FAILED unexpected result counts".into()),
    }
    Ok(code)
}
