use crate::{
    Result,
    policy::{prepared_project_path, project_test_assembly},
};
use std::{env, ffi::OsString, fs, path::Path, process::Command};

fn select<'a>(project: &[u8], options: &'a [OsString]) -> Result<(&'static str, Option<&'a str>)> {
    let filter = options
        .get(2)
        .and_then(|value| value.to_str())
        .filter(|value| !value.trim().is_empty());
    let assembly = project_test_assembly(
        project,
        options.len(),
        options.get(1).map_or(b"", |value| value.as_encoded_bytes()),
        filter.is_some(),
    )
    .ok_or("USAGE: trureturing-admission project-test PROJECT [--filter FILTER] (select a published canonical project)")?;
    Ok((assembly, filter))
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
        install.join("project-tests/assemblies").join(filename)
    };
    let owner = assembly
        .file_stem()
        .ok_or("installed test assembly has no filename stem")?;
    let verifier = install.join("managed/StrataLint.TestEvidence.dll");
    for path in [
        assembly.clone(),
        assembly.with_extension("deps.json"),
        assembly.with_extension("runtimeconfig.json"),
        verifier.clone(),
        verifier.with_extension("runtimeconfig.json"),
    ] {
        if !fs::symlink_metadata(&path).is_ok_and(|entry| entry.is_file()) {
            return Err(format!("missing installed project-test file: {}", path.display()).into());
        }
    }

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
    let mut results_option = OsString::from("--ResultsDirectory:");
    results_option.push(&results);

    // Run VSTest and the verifier from the consumer. The outer CI unit's
    // restore flags describe only the projects prepared by that unit.
    let dotnet = || {
        let mut command = Command::new("dotnet");
        command
            .current_dir(&consumer)
            .env_remove("CI_DOTNET_PREPARED")
            .env_remove("CI_DOTNET_EVIDENCE_PREPARED");
        command
    };
    let mut tests = dotnet();
    tests.arg("vstest").arg(&assembly);
    if let Some(filter) = filter {
        tests.arg(format!("--TestCaseFilter:{filter}"));
    }
    let status = tests
        .args([
            "--logger:console;verbosity=normal",
            "--logger:trx;LogFileName=canonical.trx",
        ])
        .arg(results_option)
        .status()?;
    if !status.success() {
        return Ok(status.code().unwrap_or(2));
    }
    let verified = dotnet()
        .arg(verifier)
        .args(["verify-trx", "--results-directory"])
        .arg(results)
        .arg("--required-assembly")
        .arg(owner)
        .status()?;
    Ok(verified.code().unwrap_or(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{ENGINEERING_PROJECT, TEST_EVIDENCE_PROJECT};

    fn selection(args: &[&str]) -> Option<(&'static str, Option<String>)> {
        let args: Vec<_> = args.iter().map(OsString::from).collect();
        select(args.first().map_or(b"", |v| v.as_encoded_bytes()), &args)
            .ok()
            .map(|(file, filter)| (file, filter.map(str::to_owned)))
    }

    #[test]
    fn selects_the_exact_installed_filename_and_keeps_filter_as_data() {
        let filter = " (FullyQualifiedName~A | FullyQualifiedName~B) & Name!~Two Words ";
        for (project, file) in [
            (TEST_EVIDENCE_PROJECT, "StrataLint.TestEvidence.Tests.dll"),
            (ENGINEERING_PROJECT, "StrataLint.Engineering.Tests.dll"),
        ] {
            assert_eq!(selection(&[project]), Some((file, None)));
            assert_eq!(
                selection(&[project, "--filter", filter]),
                Some((file, Some(filter.into())))
            );
        }
    }

    #[test]
    fn rejects_unknown_project_spellings_and_malformed_options() {
        for project in [
            "",
            "./tools/tests/StrataLint.TestEvidence.Tests/StrataLint.TestEvidence.Tests.csproj",
            "/tools/tests/StrataLint.TestEvidence.Tests/StrataLint.TestEvidence.Tests.csproj",
            "tools/tests/../tests/StrataLint.TestEvidence.Tests/StrataLint.TestEvidence.Tests.csproj",
            "tools/tests/StrataLint.Tests/StrataLint.Tests.csproj",
            "StrataLint.Engineering.Tests.dll",
        ] {
            assert_eq!(selection(&[project]), None, "{project}");
        }
        for options in [
            &[][..],
            &[ENGINEERING_PROJECT, "--filter"],
            &[ENGINEERING_PROJECT, "--filter", ""],
            &[ENGINEERING_PROJECT, "--filter", "\u{2003}"],
            &[ENGINEERING_PROJECT, "--Filter", "Name~A"],
            &[
                ENGINEERING_PROJECT,
                "--filter",
                "Name~A",
                "--filter",
                "Name~B",
            ],
        ] {
            assert_eq!(selection(options), None, "{options:?}");
        }
    }
}
