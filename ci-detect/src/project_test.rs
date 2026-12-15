use crate::{
    Result,
    policy::{
        ENGINEERING_DLL, TEST_EVIDENCE_DLL, add_check_option, check_options_complete,
        prepared_project_path, project_test_assembly, solution_project_tests_accepted,
    },
};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

const ISSUED_ASSEMBLIES: &str = "project-tests/assemblies";
const VERIFIER: &str = "managed/StrataLint.TestEvidence.dll";
const TRX: &str = "canonical.trx";
const CANDIDATE_PRODUCTS: [&str; 3] = [
    "StrataLint.Engineering.dll",
    "StrataLint.TestEvidence.dll",
    "StrataLint.Runtime.dll",
];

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

fn has_installed_tools(consumer: &Path) -> bool {
    consumer.join("Meta/tools-release.json").is_file() && consumer.join("tools/Makefile").is_file()
}

fn script_fixture(consumer: &Path, materials: &Path, catalog: &str) -> Result<tempfile::TempDir> {
    use std::collections::BTreeSet;
    use std::os::unix::fs::symlink;

    let workspace = tempfile::tempdir()?;
    let root = workspace.path();
    for entry in fs::read_dir(consumer)? {
        let entry = entry?;
        if entry.file_name() != "tools" && entry.file_name() != "build" {
            symlink(entry.path(), root.join(entry.file_name()))?;
        }
    }
    let mut live = BTreeSet::new();
    if consumer.join(".git").try_exists()? {
        live = crate::selftest_governance::tracked_tools(consumer)?;
        live.extend(crate::selftest_governance::untracked_tools(consumer)?);
    }
    let registered: BTreeSet<_> = catalog.lines().collect();
    let names: BTreeSet<_> = registered
        .iter()
        .copied()
        .chain(live.iter().map(String::as_str))
        .collect();
    for name in names {
        let candidate = consumer.join(name);
        let source = if candidate.try_exists()? {
            candidate
        } else if live.contains(name) {
            continue;
        } else {
            materials.join(name)
        };
        if !source.is_file() {
            return Err(format!("invalid script test input: {}", source.display()).into());
        }
        let target = root.join(name);
        fs::create_dir_all(target.parent().unwrap())?;
        fs::copy(source, target)?;
    }
    Ok(workspace)
}

fn lean_cache_script_fixture(consumer: &Path, install: &Path) -> Result<tempfile::TempDir> {
    use std::os::unix::fs::symlink;

    let workspace = tempfile::tempdir()?;
    let root = workspace.path();
    fs::create_dir_all(root.join("tools/scripts"))?;
    fs::create_dir_all(root.join(".config/mise/conf.d"))?;
    let interface = ".config/mise/conf.d/reg-interface.toml";
    symlink(consumer.join(interface), root.join(interface))?;
    symlink(consumer.join("Makefile"), root.join("Makefile"))?;
    symlink(
        install.join("project-tests/cache/tools/scripts/worktree"),
        root.join("tools/scripts/worktree"),
    )?;
    Ok(workspace)
}

fn worktree_fixture(consumer: &Path, install: &Path) -> Result<tempfile::TempDir> {
    use std::os::unix::fs::symlink;

    let workspace = tempfile::tempdir()?;
    let root = workspace.path();
    let suite = install.join("project-tests/worktree");
    let cache = install.join("project-tests/cache/tools");
    fs::create_dir_all(root.join("tools/scripts"))?;
    fs::create_dir(root.join("Reg"))?;
    for path in [
        "Makefile",
        "lean-toolchain",
        "lake-manifest.json",
        "Reg/lakefile.toml",
        "Reg/lake-manifest.json",
        "lean-report-inputs.json",
    ] {
        symlink(consumer.join(path), root.join(path))?;
    }
    let tools = root.join("tools");
    for path in [
        "Makefile",
        "lean-inspector-reg",
        "tests",
        "scripts/agent",
        "scripts/worktree-init.sh",
        "scripts/clean-lanes.sh",
        "scripts/host-cleanup.py",
    ] {
        symlink(suite.join(path), tools.join(path))?;
    }
    // The fixture resolves its module directory before loading the neighboring maintenance logger.
    let modules = tools.join("scripts/worktree");
    fs::create_dir(&modules)?;
    for entry in fs::read_dir(suite.join("scripts/worktree"))? {
        let entry = entry?;
        fs::copy(entry.path(), modules.join(entry.file_name()))?;
    }
    // The cleanup fixture acquires its artifact lock through the released Lean cache modules.
    for name in [
        "lean_cache.py",
        "lean_cache_release.py",
        "lean_cache_release_io.py",
        "lean_cache_topology.py",
    ] {
        fs::copy(
            cache.join("scripts/worktree").join(name),
            modules.join(name),
        )?;
    }
    for path in [
        "lean-inspector",
        "scripts/report",
        "scripts/maintenance_log.py",
    ] {
        symlink(cache.join(path), tools.join(path))?;
    }
    Ok(workspace)
}

fn pinned_version(manifest: &Path, tool: &str) -> Result<String> {
    installed_file(manifest)?;
    let config: toml::Table = toml::from_str(&fs::read_to_string(manifest)?)?;
    config
        .get("tools")
        .and_then(|tools| tools.get(tool))
        .and_then(|entry| entry.get("version"))
        .and_then(toml::Value::as_str)
        .filter(|version| !version.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("missing {tool} version in {}", manifest.display()).into())
}

fn pinned_test_assembly(
    consumer: &Path,
    profile: &str,
    tool: &str,
    filename: &str,
) -> Result<PathBuf> {
    let profile = consumer.join(profile);
    let version = pinned_version(&profile.join("mise.toml"), tool)?;
    let selection = format!("{tool}@{version}");
    let output = Command::new("mise")
        .current_dir(&profile)
        .args([
            "--quiet", "exec", &selection, "--", "mise", "--quiet", "where", &selection,
        ])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "failed to install {tool}: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let installed = Path::new(std::str::from_utf8(&output.stdout)?.trim_end_matches(['\r', '\n']));
    if !installed.is_absolute() {
        return Err(format!("expected an absolute {tool} installation path").into());
    }
    Ok(installed.join(filename))
}

fn report_workspace(consumer: &Path) -> Result<PathBuf> {
    if has_installed_tools(consumer) {
        return Ok(consumer.to_path_buf());
    }
    let profile = consumer.join("Meta/scoped-report-workspace");
    let manifest = profile.join("mise.toml");
    let tool = "http:trureturing-compiled-judge-runtime";
    let version = pinned_version(&manifest, tool)?;
    let program = "trureturing-compiled-judge-runtime";
    let output = Command::new("mise")
        .arg("-C")
        .arg(&profile)
        .args([
            "exec",
            &format!("{tool}@{version}"),
            "--",
            "/usr/bin/which",
            program,
        ])
        .env("MISE_ACTIVATE_AGGRESSIVE", "1")
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "failed to resolve scoped report runtime: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let resolved = std::str::from_utf8(&output.stdout)?.trim_end_matches(['\r', '\n']);
    let executable = Path::new(resolved);
    if !executable.is_absolute() || executable.file_name() != Some(OsStr::new(program)) {
        return Err("expected the installed scoped report runtime path".into());
    }
    Ok(executable
        .parent()
        .ok_or("missing scoped report installation")?
        .to_path_buf())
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
    } else if filename == crate::policy::TRUTH_DLL {
        pinned_test_assembly(
            &consumer,
            "Meta/truth-test-project",
            "http:trureturing-truth-tests",
            filename,
        )?
    } else if filename == crate::policy::SCRIBE_DLL {
        pinned_test_assembly(
            &consumer,
            "Meta/scribe-test-project",
            "http:trureturing-scribe-tests",
            filename,
        )?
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
    if matches!(
        filename,
        crate::policy::ENGINE_DLL
            | crate::policy::FILEMAP_DLL
            | crate::policy::REPOSITORY_FILEMAP_DLL
            | crate::policy::REPOSITORY_CONFIGURATION_DLL
    ) {
        command.env("TRURETURING_FILEMAP_TEST_CHECKOUT", &consumer);
    }
    if filename == crate::policy::SCRIBE_DLL {
        command.env("TRURETURING_SCRIBE_TEST_CHECKOUT", &consumer);
        // The Scribe suite launches the SDK again from disposable consumer directories.
        let selected = Command::new("/usr/bin/which").arg("dotnet").output()?;
        let sdk = Path::new(std::str::from_utf8(&selected.stdout)?.trim_end());
        if !selected.status.success() || !sdk.is_absolute() {
            return Err("cannot locate the dotnet SDK used to run the Scribe tests".into());
        }
        command.env("DOTNET_HOST_PATH", sdk);
    }
    if filename == crate::policy::REPOSITORY_CONTRACT_DLL {
        command.env("TRURETURING_REPOSITORY_CONTRACT_CHECKOUT", &consumer);
    }
    if filename == crate::policy::NATIVE_CACHE_DLL {
        command.env("TRURETURING_NATIVE_CACHE_TEST_CHECKOUT", &consumer);
    }
    let script_project = match filename {
        crate::policy::WORKFLOW_SCRIPT_DLL => Some((
            "TRURETURING_WORKFLOW_SCRIPT_TEST_CHECKOUT",
            "project-tests/workflow",
            include_str!("../workflow-project-inputs.txt"),
        )),
        crate::policy::SCRIPT_TESTS_DLL => Some((
            "TRURETURING_TEST_CHECKOUT",
            "project-tests/script",
            include_str!("../script-project-inputs.txt"),
        )),
        _ => None,
    };
    let script_inputs;
    if let Some((variable, directory, catalog)) = script_project {
        let checkout = if has_installed_tools(&consumer) {
            consumer.as_path()
        } else {
            script_inputs = script_fixture(&consumer, &install.join(directory), catalog)?;
            script_inputs.path()
        };
        command.env(variable, checkout.canonicalize()?);
    }
    let native_project = match filename {
        crate::policy::CORE_TESTS_DLL => Some((
            "project-tests/core",
            include_str!("../core-project-inputs.txt"),
            "tools/StrataLint.Cli/bin/Release/net10.0",
        )),
        crate::policy::LEAN_TESTS_DLL => Some((
            "project-tests/lean",
            include_str!("../lean-project-inputs.txt"),
            "tools/StrataLint.Lean/bin/Release/net10.0",
        )),
        _ => None,
    };
    let native_inputs;
    if let Some((directory, catalog, cli_path)) = native_project {
        native_inputs = script_fixture(&consumer, &install.join(directory), catalog)?;
        // The original suites launch the CLI at its canonical source-build path.
        let cli = native_inputs.path().join(cli_path);
        if !cli.try_exists()? {
            fs::create_dir_all(cli.parent().unwrap())?;
            std::os::unix::fs::symlink(
                assemblies[0]
                    .parent()
                    .ok_or("missing test assembly directory")?,
                cli,
            )?;
        }
        command.env(
            "TRURETURING_TEST_CHECKOUT",
            native_inputs.path().canonicalize()?,
        );
    }
    let architecture_sources;
    if filename == crate::policy::ARCHITECTURE_DLL {
        command
            .env("TRURETURING_ARCHITECTURE_TEST_CHECKOUT", &consumer)
            .env_remove("TRURETURING_ARCHITECTURE_TEST_SOURCES");
        architecture_sources =
            crate::selftest_governance::architecture_sources(&consumer, install)?;
        if let Some(ref sources) = architecture_sources {
            command.env("TRURETURING_ARCHITECTURE_TEST_SOURCES", sources.path());
        }
    }
    let lean_cache_inputs;
    if filename == crate::policy::LEAN_CACHE_SCRIPT_DLL {
        lean_cache_inputs = lean_cache_script_fixture(&consumer, install)?;
        command
            .env("TRURETURING_LEAN_CACHE_SCRIPT_INPUTS", lean_cache_inputs.path())
            .env(
                "TRURETURING_CACHE_TEST_CONTRACTS",
                install.join("project-tests/report-supervisor/contracts/bin/trureturing-cache-publish-contracts"),
            );
    }
    let worktree_inputs;
    if filename == crate::policy::WORKTREE_CONTRACT_DLL {
        worktree_inputs = worktree_fixture(&consumer, install)?;
        command
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("TRURETURING_WORKTREE_TEST_INPUTS", worktree_inputs.path())
            .env(
                "TRURETURING_WORKTREE_TEST_CLI",
                install.join("managed/StrataLint.dll"),
            );
    }
    if filename == crate::policy::LEAN_REPORT_SCRIPT_DLL {
        command
            .env("TRURETURING_LEAN_REPORT_TEST_INPUTS", install.join("project-tests/cache"))
            .env("TRURETURING_CACHE_TEST_CONTRACTS", install.join("project-tests/report-supervisor/contracts/bin/trureturing-cache-publish-contracts"));
    }
    if filename == crate::policy::CLI_INTEGRATION_DLL {
        command.env("TRURETURING_CLI_TEST_CHECKOUT", &consumer).env(
            "TRURETURING_CLI_TEST_ANALYZERS",
            install.join("managed/Scripting"),
        );
    }
    if filename == crate::policy::DECLARED_TEMPLATE_DLL {
        command.env("TRURETURING_DECLARED_TEMPLATE_TEST_CHECKOUT", &consumer);
    }
    if matches!(
        filename,
        crate::policy::PLAYBOOK_SCRIPT_DLL
            | crate::policy::SCRIPT_TESTS_DLL
            | crate::policy::CORE_TESTS_DLL
    ) {
        command.env("TRURETURING_PLAYBOOK_TEST_CHECKOUT", &consumer);
        if has_installed_tools(&consumer)
            && consumer
                .join("tools/scripts/workflow/playbook-workflows.sh")
                .is_file()
        {
            command.env_remove("TRURETURING_PLAYBOOK_TEST_DEPOSIT");
        } else {
            let deposit = install.join("project-tests/playbook/trureturing-lean-deposit");
            installed_file(&deposit)?;
            command.env("TRURETURING_PLAYBOOK_TEST_DEPOSIT", deposit);
        }
    }
    let cache_workspace;
    if matches!(
        filename,
        crate::policy::CACHE_DLL | crate::policy::RELEASE_CACHE_DLL
    ) {
        let suite = install.join("project-tests/cache");
        let programs = suite.join("bin");
        let has_tools = has_installed_tools(&consumer);
        let inputs = if has_tools {
            consumer.clone()
        } else {
            cache_workspace = tempfile::tempdir()?;
            let root = cache_workspace.path();
            fs::create_dir(root.join("Meta"))?;
            fs::copy(
                consumer.join("Meta/ci-cache-paths.json"),
                root.join("Meta/ci-cache-paths.json"),
            )?;
            if filename == crate::policy::RELEASE_CACHE_DLL {
                let profile = ".config/mise/conf.d/reg-interface.toml";
                fs::create_dir_all(root.join(".config/mise/conf.d"))?;
                fs::copy(consumer.join(profile), root.join(profile))?;
                fs::copy(consumer.join("Makefile"), root.join("Makefile"))?;
            }
            std::os::unix::fs::symlink(suite.join("tools"), root.join("tools"))?;
            root.to_path_buf()
        };
        let path = env::var_os("PATH").unwrap_or_default();
        let paths = std::iter::once(programs.clone()).chain(env::split_paths(&path));
        command
            .env("PATH", env::join_paths(paths)?)
            .env(
                "TRURETURING_CACHE_TEST_KEYS",
                programs.join("trureturing-dependency-cache"),
            )
            .env("TRURETURING_CACHE_TEST_INPUTS", inputs);
        if has_tools && filename == crate::policy::RELEASE_CACHE_DLL {
            command.env_remove("TRURETURING_CACHE_TEST_CONTRACTS");
        } else {
            command.env("TRURETURING_CACHE_TEST_CONTRACTS", install.join("project-tests/report-supervisor/contracts/bin/trureturing-cache-publish-contracts"));
        }
    }
    if filename == crate::policy::INSTRUCTION_CONTRACT_DLL {
        let tools = if has_installed_tools(&consumer) {
            consumer.join("tools")
        } else {
            install.join("project-tests/instruction-tools")
        };
        command
            .env("TRURETURING_INSTRUCTION_CHECKOUT", &consumer)
            .env("TRURETURING_INSTRUCTION_TOOLS", tools);
    }
    if filename == crate::policy::HEADER_SCRIPT_DLL {
        let package = if consumer.join("Meta/tools-release.json").is_file()
            && consumer.join("tools/Makefile").is_file()
        {
            consumer.clone()
        } else {
            install.join("header-check")
        };
        command.env("TRURETURING_HEADER_CHECK_ROOT", package);
    }
    if filename == crate::policy::REPOSITORY_TOPOLOGY_DLL {
        command
            .env("TRURETURING_REPOSITORY_TOPOLOGY_CHECKOUT", &consumer)
            .env("TRURETURING_REPOSITORY_TOPOLOGY_ADMISSION", &executable);
    }
    if filename == crate::policy::REPORT_SUPERVISOR_DLL {
        let suite = install.join("project-tests/report-supervisor");
        let inputs = if has_installed_tools(&consumer) {
            consumer.clone()
        } else {
            suite.join("inputs")
        };
        command
            .env(
                "TRURETURING_REPORT_SUPERVISOR_WORKSPACE",
                report_workspace(&consumer)?,
            )
            .env("TRURETURING_REPORT_RUNNER_INPUTS", inputs)
            .env(
                "TRURETURING_REPORT_RUNNER_CONTRACTS",
                suite.join("contracts/bin/trureturing-cache-publish-contracts"),
            );
    }
    if filename == crate::policy::RESOURCE_OBSERVATION_DLL {
        command.env(
            "TRURETURING_RESOURCE_OBSERVATION_LIBRARY",
            report_workspace(&consumer)?.join("tools/scripts/lib/resource-observation-lib.sh"),
        );
    }
    let status = command.status()?;
    if !status.success() {
        return Ok(status.code().unwrap_or(2));
    }
    let verified = verifier_command(&consumer, &verifier, &results, &assemblies)?.status()?;
    Ok(verified.code().unwrap_or(2))
}

struct SolutionOptions<'a> {
    results: &'a Path,
    filter: Option<&'a str>,
    products: Option<&'a Path>,
}

fn solution_options(options: &[OsString]) -> Result<SolutionOptions<'_>> {
    let usage = "USAGE: trureturing-admission solution-project-tests --results-directory DIRECTORY [--filter FILTER] [--candidate-products DIRECTORY]";
    let mut selected = SolutionOptions {
        results: Path::new(""),
        filter: None,
        products: None,
    };
    let mut seen = 0;
    for pair in options.chunks(2) {
        let Some(value) = pair.get(1) else {
            return Err(usage.into());
        };
        let path = !value.to_string_lossy().trim().is_empty();
        let (flag, supplied) = match pair[0].to_str() {
            Some("--results-directory") => {
                selected.results = Path::new(value);
                (1, path)
            }
            Some("--filter") => {
                selected.filter = filter_value(value);
                (2, selected.filter.is_some())
            }
            Some("--candidate-products") => {
                selected.products = Some(Path::new(value));
                (4, path)
            }
            _ => (0, false),
        };
        seen = add_check_option(seen, flag, supplied);
    }
    if !check_options_complete(seen, false) {
        return Err(usage.into());
    }
    Ok(selected)
}

fn stage_assemblies(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let target = destination.join(&name);
        let kind = entry.file_type()?;
        if kind.is_dir() {
            stage_assemblies(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        } else {
            return Err(format!(
                "invalid installed project-test file: {}",
                entry.path().display()
            )
            .into());
        }
    }
    Ok(())
}

pub fn run_solution(options: &[OsString]) -> Result<i32> {
    let options = solution_options(options)?;
    let consumer = env::current_dir()?;
    let executable = env::current_exe()?;
    let install = executable
        .parent()
        .ok_or("missing admission installation")?;
    let issued = install.join(ISSUED_ASSEMBLIES);
    let verifier = install.join(VERIFIER);
    let names = [TEST_EVIDENCE_DLL, ENGINEERING_DLL];
    for name in names {
        test_assembly_files(&issued.join(name))?;
    }
    for name in ["testhost.dll", "xunit.runner.visualstudio.testadapter.dll"] {
        installed_file(&issued.join(name))?;
    }
    installed_file(&verifier)?;
    installed_file(&verifier.with_extension("runtimeconfig.json"))?;

    let destination = consumer.join(options.results);
    let scratch = tempfile::Builder::new()
        .prefix(".admission-project-tests-")
        .tempdir_in(&destination)?;
    let results = scratch.path().join("results");
    fs::create_dir(&results)?;
    let assembly_dir = if let Some(products) = options.products {
        let products = consumer.join(products);
        for name in CANDIDATE_PRODUCTS {
            let product = products.join(name);
            if !fs::symlink_metadata(&product).is_ok_and(|entry| entry.is_file()) {
                return Err(
                    format!("missing candidate product file: {}", product.display()).into(),
                );
            }
        }
        let staged = scratch.path().join("assemblies");
        stage_assemblies(&issued, &staged)?;
        for name in CANDIDATE_PRODUCTS {
            fs::copy(products.join(name), staged.join(name))?;
        }
        staged
    } else {
        issued
    };
    let assemblies = names.map(|name| assembly_dir.join(name));
    let status = vstest(&consumer, &assemblies, &results, options.filter).status()?;
    if status.success() {
        for entry in fs::read_dir(&results)? {
            let path = entry?.path();
            if path.extension() == Some(OsStr::new("trx"))
                && path.file_name() != Some(OsStr::new(TRX))
            {
                return Err(format!("unexpected project-test result: {}", path.display()).into());
            }
        }
        let required = if options.filter.is_some() {
            &[][..]
        } else {
            &assemblies[..]
        };
        let verified = verifier_command(&consumer, &verifier, &results, required)?.output()?;
        let code = verified.status.code().unwrap_or(-1);
        let accepted = solution_project_tests_accepted(
            options.filter.is_some(),
            code,
            &verified.stdout,
            &verified.stderr,
        );
        // A successful filtered contribution may have no matches. The host
        // still verifies the whole directory and requires a combined result.
        if code == 0 || !accepted {
            io::stdout().write_all(&verified.stdout)?;
            io::stderr().write_all(&verified.stderr)?;
        }
        if !accepted {
            return Ok(verified.status.code().unwrap_or(2));
        }
    }
    let trx = results.join(TRX);
    if !status.success() && !trx.try_exists()? {
        return Ok(status.code().unwrap_or(2));
    }
    installed_file(&trx)?;
    let name = scratch
        .path()
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or("missing work directory name")?;
    let published = destination.join(format!("{}.trx", name.trim_start_matches('.')));
    let temporary = tempfile::TempPath::try_from_path(trx)?;
    if let Err(mut error) = temporary.persist_noclobber(&published) {
        error.path.disable_cleanup(true);
        let retained = scratch.keep().join("results").join(TRX);
        return Err(format!(
            "cannot publish {}: {}; kept {}",
            published.display(),
            error,
            retained.display()
        )
        .into());
    }
    Ok(status.code().unwrap_or(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{
        CONFIGURATION_PROJECT, ENGINE_PROJECT, ENGINEERING_PROJECT, FILEMAP_PROJECT,
        REPORT_SUPERVISOR_PROJECT, REPOSITORY_CONFIGURATION_PROJECT, REPOSITORY_FILEMAP_PROJECT,
        REPOSITORY_TOPOLOGY_PROJECT, RULES_PROJECT, RUNTIME_PROJECT, TEST_EVIDENCE_PROJECT,
    };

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
            (
                crate::policy::ARCHITECTURE_PROJECT,
                crate::policy::ARCHITECTURE_DLL,
            ),
            (
                crate::policy::WORKFLOW_SCRIPT_PROJECT,
                crate::policy::WORKFLOW_SCRIPT_DLL,
            ),
            (
                crate::policy::SCRIPT_TESTS_PROJECT,
                crate::policy::SCRIPT_TESTS_DLL,
            ),
            (
                crate::policy::LEAN_TESTS_PROJECT,
                crate::policy::LEAN_TESTS_DLL,
            ),
            (crate::policy::TRUTH_PROJECT, crate::policy::TRUTH_DLL),
            (
                crate::policy::CORE_TESTS_PROJECT,
                crate::policy::CORE_TESTS_DLL,
            ),
            (crate::policy::SCRIBE_PROJECT, crate::policy::SCRIBE_DLL),
            (
                crate::policy::LEAN_CACHE_SCRIPT_PROJECT,
                crate::policy::LEAN_CACHE_SCRIPT_DLL,
            ),
            (ENGINEERING_PROJECT, "StrataLint.Engineering.Tests.dll"),
            (CONFIGURATION_PROJECT, "StrataLint.Configuration.Tests.dll"),
            (RUNTIME_PROJECT, "StrataLint.Runtime.Tests.dll"),
            (RULES_PROJECT, "StrataLint.Rules.Tests.dll"),
            (ENGINE_PROJECT, "StrataLint.Engine.Tests.dll"),
            (
                REPORT_SUPERVISOR_PROJECT,
                "StrataLint.ReportSupervisor.Tests.dll",
            ),
            (
                REPOSITORY_TOPOLOGY_PROJECT,
                "StrataLint.RepositoryTopology.Tests.dll",
            ),
            (FILEMAP_PROJECT, "StrataLint.FileMap.Tests.dll"),
            (
                REPOSITORY_FILEMAP_PROJECT,
                "StrataLint.RepositoryFileMap.Tests.dll",
            ),
            (
                REPOSITORY_CONFIGURATION_PROJECT,
                "StrataLint.RepositoryConfiguration.Tests.dll",
            ),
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
            "tools/tests/UnknownProject/UnknownProject.csproj",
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

    #[test]
    fn solution_options_require_one_output_and_accept_a_filter_as_one_value() {
        let compound = "(FullyQualifiedName=A | FullyQualifiedName~B) & Name!~Two Words";
        let args = [
            "--candidate-products",
            "candidate products",
            "--filter",
            compound,
            "--results-directory",
            "combined results",
        ]
        .map(OsString::from);
        let selected = solution_options(&args).unwrap();
        assert_eq!(selected.results, Path::new("combined results"));
        assert_eq!(selected.filter, Some(compound));
        assert_eq!(selected.products, Some(Path::new("candidate products")));

        for args in [
            &[][..],
            &["--filter", "Name~A"],
            &["--results-directory"],
            &["--results-directory", " "],
            &["--results-directory", "result", "--filter", "\u{2003}"],
            &[
                "--results-directory",
                "result",
                "--results-directory",
                "other",
            ],
            &["--results-directory", "result", "--built-assembly", "other"],
            &["--results-directory", "result", "--candidate-products"],
        ] {
            let options: Vec<_> = args.iter().map(OsString::from).collect();
            assert!(solution_options(&options).is_err(), "{args:?}");
        }
    }
}
