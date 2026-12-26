//! Installed ArchitectureTests project and its TRX evidence reader.
pub mod execution;
pub mod filter;
pub mod native;
pub mod platform;
pub mod policy;
mod sources;
pub use sources::{RegisteredSources, registered_sources};

use policy::{prepared_project_path, project_test_assembly};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const ISSUED_ASSEMBLIES: &str = "project-tests/assemblies";
const VERIFIER: &str = "managed/StrataLint.TestEvidence.dll";
const TRX: &str = "canonical.trx";
fn filter_value(value: &OsStr) -> Option<&str> {
    value.to_str().filter(|value| !value.trim().is_empty())
}

fn select<'a>(project: &[u8], options: &'a [OsString]) -> Result<(&'static str, Option<&'a str>)> {
    let filter = options.get(2).and_then(|value| filter_value(value));
    let assembly = project_test_assembly(
        project,
        options.len(),
        options.get(1).map_or(b"", |value| value.as_encoded_bytes()),
        filter.is_some(),
    )
    .ok_or("USAGE: trureturing-admission project-test PROJECT [--filter FILTER] (select a published canonical project)")?;
    Ok((assembly, filter))
}

fn installed_file(path: &Path) -> Result<()> {
    if !fs::symlink_metadata(path).is_ok_and(|entry| entry.is_file()) {
        return Err(format!("missing installed project-test file: {}", path.display()).into());
    }
    Ok(())
}

fn test_assembly_files(assembly: &Path) -> Result<()> {
    installed_file(assembly)?;
    installed_file(&assembly.with_extension("deps.json"))?;
    installed_file(&assembly.with_extension("runtimeconfig.json"))
}

fn dotnet(consumer: &Path) -> Command {
    // The outer CI unit's restore flags describe only the projects it prepared.
    let mut command = Command::new("dotnet");
    command
        .current_dir(consumer)
        .env_remove("CI_DOTNET_PREPARED")
        .env_remove("CI_DOTNET_EVIDENCE_PREPARED");
    command
}

fn vstest(
    consumer: &Path,
    assemblies: &[PathBuf],
    results: &Path,
    filter: Option<&str>,
) -> Command {
    let mut results_option = OsString::from("--ResultsDirectory:");
    results_option.push(results);
    let mut tests = dotnet(consumer);
    tests.arg("vstest").args(assemblies);
    if let Some(filter) = filter {
        tests.arg(format!("--TestCaseFilter:{filter}"));
    }
    tests
        .arg("--logger:console;verbosity=normal")
        .arg(format!("--logger:trx;LogFileName={TRX}"))
        .arg(results_option);
    tests
}

fn verifier_command(
    consumer: &Path,
    verifier: &Path,
    results: &Path,
    required: &[PathBuf],
) -> Result<Command> {
    let mut command = dotnet(consumer);
    command
        .arg(verifier)
        .args(["verify-trx", "--results-directory"])
        .arg(results);
    for assembly in required {
        command.arg("--required-assembly").arg(
            assembly
                .file_stem()
                .ok_or("installed test assembly has no filename stem")?,
        );
    }
    Ok(command)
}

pub fn run(options: &[OsString]) -> Result<i32> {
    let (prepared, options) = match options.split_first() {
        Some((flag, rest)) if flag == "--built-assembly" => (true, rest),
        _ => (false, options),
    };
    let input = options
        .first()
        .ok_or("USAGE: trureturing-admission project-test PROJECT or --built-assembly DLL")?;
    let logical = if prepared {
        let filename = Path::new(input)
            .file_name()
            .ok_or("missing prepared test assembly filename")?;
        prepared_project_path(filename.as_encoded_bytes())
            .ok_or("unsupported prepared project test assembly")?
            .as_bytes()
    } else {
        input.as_encoded_bytes()
    };
    let (filename, filter) = select(logical, options)?;
    let consumer = env::current_dir()?;
    let executable = env::current_exe()?;
    let install = executable
        .parent()
        .ok_or("missing admission installation")?;
    let assembly = if prepared {
        consumer.join(input)
    } else {
        install.join(ISSUED_ASSEMBLIES).join(filename)
    };
    let verifier = install.join(VERIFIER);
    test_assembly_files(&assembly)?;
    installed_file(&verifier)?;
    installed_file(&verifier.with_extension("runtimeconfig.json"))?;

    let scratch;
    let results =
        if let Some(directory) = env::var_os("TEST_RESULTS_DIRECTORY").filter(|p| !p.is_empty()) {
            let directory = consumer.join(directory);
            fs::create_dir_all(&directory)?;
            tempfile::Builder::new()
                .prefix("invocation.")
                .tempdir_in(directory)?
                .keep()
        } else {
            scratch = tempfile::tempdir()?;
            scratch.path().to_owned()
        };
    let assemblies = [assembly];
    let mut command = vstest(&consumer, &assemblies, &results, filter);

    command
        .env("TRURETURING_ARCHITECTURE_TEST_CHECKOUT", &consumer)
        .env_remove("TRURETURING_ARCHITECTURE_TEST_SOURCES");
    let sources = sources::architecture_sources(&consumer, install)?;
    if let Some(ref file) = sources {
        command.env("TRURETURING_ARCHITECTURE_TEST_SOURCES", file.path());
    }
    if let Some(code) = policy::test_failure(command.status()?.code()) {
        return Ok(code);
    }
    let verified = verifier_command(&consumer, &verifier, &results, &assemblies)?.status()?;
    Ok(verified.code().unwrap_or(2))
}
