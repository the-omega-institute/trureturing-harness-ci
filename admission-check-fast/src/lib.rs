//! The installed host operator and its source-derived package inputs.
use std::{env, fs, process::Command};
pub mod policy;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub const ASSEMBLIES: [&str; 3] = [
    "StrataLint.Tests",
    "StrataLint.ArchitectureTests",
    "StrataLint.WorkflowScript.Tests",
];

pub fn filter(makefile: &str) -> Result<&str> {
    let mut entries = makefile
        .lines()
        .filter_map(|line| line.strip_prefix("CHECK_FAST_FILTER :="));
    let selected = entries
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or("missing CHECK_FAST_FILTER declaration")?;
    if entries.next().is_some() {
        return Err("duplicate CHECK_FAST_FILTER declaration".into());
    }
    Ok(selected)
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

pub fn run() -> Result<i32> {
    let host = env::current_dir()?;
    let install = env::current_exe()?
        .parent()
        .ok_or("missing admission installation")?
        .to_owned();
    let published = install.join("check-fast");
    let managed = install.join("managed");
    let declaration = fs::read_to_string(host.join("Makefile"))?;
    let selected = filter(&declaration)?;
    let original = fs::read_to_string(published.join("filter"))?;
    if !policy::same_bytes(selected.as_bytes(), original.trim_end().as_bytes()) {
        return Err("CHECK_FAST_FILTER differs from the published fast test selection".into());
    }

    // The selected repository policy tests find the consumer by walking up from
    // AppContext.BaseDirectory. Give each invocation its own view of that tree.
    let scratch = tempfile::tempdir()?;
    let view = scratch.path();
    let assemblies = view.join("tools/tests/fast");
    fs::create_dir_all(&assemblies)?;
    fs::write(view.join("tools/Makefile"), &declaration)?;
    let full_tools = host.join("tools/StrataLint.sln").is_file();
    for (path, material) in MATERIALS {
        let local = host.join(path);
        let source = if full_tools || local.try_exists()? {
            local
        } else {
            install.join(material).join(path)
        };
        let destination = view.join(path);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::copy(source, destination)?;
    }
    for root in [published.join("assemblies"), managed.clone()] {
        for entry in fs::read_dir(&root)? {
            let path = entry?.path();
            let destination = assemblies.join(path.file_name().unwrap());
            if path.is_file()
                && !destination.try_exists()?
                && (root != managed || path.extension() == Some("dll".as_ref()))
            {
                // The test host resolves symbolic links before choosing AppContext.BaseDirectory.
                // A hard link keeps the assembly inside this invocation's source view.
                if fs::hard_link(&path, &destination).is_err() {
                    fs::copy(&path, destination)?;
                }
            }
        }
    }

    let explicit = env::var_os("TEST_RESULTS_DIRECTORY").filter(|p| !p.is_empty());
    let results = if let Some(directory) = explicit {
        let directory = host.join(directory);
        fs::create_dir_all(&directory)?;
        tempfile::Builder::new()
            .prefix("invocation.")
            .tempdir_in(directory)?
            .keep()
    } else {
        let directory = view.join("results");
        fs::create_dir(&directory)?;
        directory
    };
    let status = Command::new("dotnet")
        .current_dir(view)
        .arg("vstest")
        .args(
            ASSEMBLIES
                .iter()
                .map(|a| assemblies.join(format!("{a}.dll"))),
        )
        .arg(format!("--TestCaseFilter:{selected}"))
        .args([
            "--logger:console;verbosity=normal",
            "--logger:trx;LogFileName=canonical.trx",
        ])
        .arg(format!(
            "--ResultsDirectory:{}",
            results.to_str().ok_or("invalid results directory")?
        ))
        .status()?;
    if let Some(code) = policy::test_failure(status.code()) {
        return Ok(code);
    }
    let verify = Command::new("dotnet")
        .current_dir(view)
        .arg(managed.join("StrataLint.TestEvidence.dll"))
        .args(["verify-trx", "--results-directory"])
        .arg(&results)
        .status()?;
    Ok(verify.code().unwrap_or(2))
}
