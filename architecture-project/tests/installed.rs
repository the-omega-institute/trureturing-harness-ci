//! Run the installed command with a minimal installation and a Rust Git double.
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, exit},
};
use trureturing_architecture_project::policy::{ARCHITECTURE_DLL, ARCHITECTURE_PROJECT};

fn put(path: impl AsRef<Path>, data: impl AsRef<[u8]>) {
    fs::create_dir_all(path.as_ref().parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn git(args: &[String]) {
    if let Some(path) = env::var_os("GIT_LOCK_HELPER") {
        let lock = fs::File::open(&path).unwrap();
        lock.lock().unwrap();
        fs::write(Path::new(&path).with_extension("held"), b"ready").unwrap();
        std::thread::sleep(std::time::Duration::from_secs(12));
        fs::write(Path::new(&path).with_extension("late"), b"survived").unwrap();
        return;
    }
    if let Some(path) = env::var_os("GIT_LEADER") {
        // Only Git receives TERM. Its helper holds a lock, with or
        // without inherited pipes, until group cleanup releases it.
        use std::process::Stdio;
        let pipe = || {
            if env::var_os("GIT_PIPE").as_deref() == Some("open".as_ref()) {
                Stdio::inherit()
            } else {
                Stdio::null()
            }
        };
        let mut child = Command::new(env::current_exe().unwrap())
            .env_remove("GIT_LEADER")
            .env("GIT_LOCK_HELPER", &path)
            .stdin(Stdio::null())
            .stdout(pipe())
            .stderr(pipe())
            .spawn()
            .unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while !Path::new(&path).with_extension("held").exists() {
            if std::time::Instant::now() >= end || child.try_wait().unwrap().is_some() {
                let _ = child.kill();
                let _ = child.wait();
                panic!("helper did not acquire the lock");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        eprintln!("Git interrupted");
        rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::TERM)
            .unwrap();
        exit(91);
    }
    if let Some(ready) = env::var_os("GIT_WAIT") {
        fs::write(ready, std::process::id().to_string()).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(15));
        exit(91);
    }
    let executable = PathBuf::from(env::args_os().next().unwrap());
    let host = if executable.is_absolute() {
        executable.parent().unwrap().to_owned()
    } else {
        env::current_dir().unwrap()
    };
    assert_eq!(args[0], "-C");
    assert_eq!(Path::new(&args[1]), host);
    let request = args[2..].join(" ");
    let (paths, listing) = match request.as_str() {
        "ls-files --cached -z -- tools" => (b"tools/tracked\0".as_slice(), "cached"),
        "diff --cached --no-renames --diff-filter=D --name-only -z -- tools" => {
            (b"tools/deleted\0".as_slice(), "deleted")
        }
        "ls-files --others --exclude-standard -z -- tools" => (
            b"tools/local\0tools/deleted\0tools/local\0".as_slice(),
            "untracked",
        ),
        other => panic!("unexpected Git request {other}"),
    };
    writeln!(
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(host.join("git-requests"))
            .unwrap(),
        "{request}"
    )
    .unwrap();
    if host.join("bad-path").exists() {
        std::io::stdout().write_all(b"tools/\xff\0").unwrap();
    }
    if env::var_os("FAIL_GIT").is_some() || (args[2] == "diff" && host.join("fail-diff").exists()) {
        eprintln!("index unavailable");
        exit(22);
    }
    let mut output = std::io::stdout().lock();
    output.write_all(paths).unwrap();
    if host.join(format!("solution-{listing}")).is_file() {
        write!(output, "{SOLUTION}\0").unwrap();
    }
}

// Distinct failures share the same diagnostic body. Only the byte stream
// and the inventory result determine which exception reaches the writer.
const DETAIL: &str =
    "Unable to translate bytes [FF] at index 3 from specified code page to Unicode.";

fn failed_inventory(name: &str, args: &[String]) {
    match args.join(" ").as_str() {
        "init --quiet" => return,
        "ls-files --stage -z" if name.starts_with("others-") => return,
        "ls-files --stage -z" | "ls-files --others --exclude-standard -z" => (),
        other => panic!("unexpected inventory request {other}"),
    }
    let bytes = if name.ends_with("-literal") {
        DETAIL.as_bytes()
    } else {
        b"abc\xff"
    };
    std::io::stderr().write_all(bytes).unwrap();
    exit(128)
}

fn typed_inventory(host: &Path) {
    use trureturing_architecture_project::{
        execution::Plan,
        native::{self, CaseResult, Inputs, ProjectInputs},
    };
    let plan = Plan::select(|id| {
        matches!(
            id.method_name,
            "CandidateEnumerationAndHangGuardReadUntrackedBytes"
                | "DeclaredD5LeanFilesIncludeTheProtectedFrontier"
        )
    });
    assert_eq!(plan.cases().len(), 2);
    for name in ["stage-raw", "stage-literal", "others-raw", "others-literal"] {
        let git = host.join(name);
        symlink(env::current_exe().unwrap(), &git).unwrap();
        let inputs = ProjectInputs {
            commands: Inputs {
                git: &git,
                checkout: host,
                lean_assembly: host,
            },
            assemblies: host,
            registered: &[],
        };
        for export in [None, Some(Path::new("")), Some(host)] {
            let run = native::execute_project(&plan, inputs, export).unwrap();
            assert_eq!(
                (run.summary.exit, run.summary.executed, run.summary.methods),
                (1, 2, 2)
            );
            let literal = name.ends_with("-literal");
            let expected = if literal {
                format!("System.InvalidOperationException : {DETAIL}")
            } else {
                format!("System.Text.DecoderFallbackException : {DETAIL}")
            };
            for result in run.results {
                if literal {
                    assert_eq!(result, CaseResult::InvalidOperation(expected.clone()));
                } else {
                    assert_eq!(result, CaseResult::DecoderFallback(expected.clone()));
                }
            }
            assert_eq!(run.directory.is_some(), export == Some(host));
            if let Some(dir) = run.directory {
                let content = fs::read_to_string(dir.join("canonical.trx")).unwrap();
                let doc = roxmltree::Document::parse(&content).unwrap();
                let errors: Vec<_> = doc
                    .descendants()
                    .filter(|n| n.has_tag_name("Message"))
                    .map(|n| n.text().unwrap())
                    .collect();
                assert_eq!(errors, [expected.as_str(); 2]);
            }
        }
    }
}

fn entries_git(args: &[String]) {
    let marker = match args.join(" ").as_str() {
        "ls-files --stage -z" => b'i',
        "ls-files --others --exclude-standard -z" => b'u',
        other => panic!("unexpected inventory request {other}"),
    };
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("visits")
        .unwrap()
        .write_all(&[marker])
        .unwrap();
    if marker == b'u' {
        std::io::stdout()
            .write_all(b"tools/App/App.csproj\0")
            .unwrap();
    }
}

fn reference_order(host: &Path) {
    use trureturing_architecture_project::{
        execution::Plan,
        native::{self, CaseResult, Inputs, ProjectInputs},
    };
    let uuid = "48be99a4-083d-6755-88ed-37b7be6a4b44";
    let plan = Plan::select(|id| id.test_id == uuid);
    let git = host.join("entries-git");
    symlink(env::current_exe().unwrap(), &git).unwrap();
    let source = host.join("registered.cs");
    let app = host.join("tools/App/App.csproj");
    let inputs = ProjectInputs {
        commands: Inputs {
            git: &git,
            checkout: host,
            lean_assembly: host,
        },
        assemblies: host,
        registered: &[architecture_checkout::File {
            relative_path: "tools/App/Program.cs".into(),
            full_path: source.clone(),
        }],
    };
    let visits = host.join("visits");
    let report = host.join("reports");
    assert!(native::execute_project(&plan, inputs, Some(&report)).is_err());
    let all = Plan::select(|_| true);
    assert!(native::execute_referenced(&all, inputs, &[], &[], Some(&report)).is_err());
    assert!(!report.exists() && !visits.exists());

    use trureturing_architecture_project::platform::{PinnedReferences, ReferenceManifest};
    let missing = ReferenceManifest {
        root: host,
        sha256: [0; 32],
        files: &[],
    };
    let pins = PinnedReferences {
        framework: missing,
        application: missing,
    };
    let census = Plan::select(|id| id.test_id == architecture_type_census::METHOD.test_id);
    assert_eq!(census.cases().len(), 1);
    for present in [false, true, false] {
        if present {
            put(&source, "public class Kept {}");
        }
        let run = native::execute_pinned(&census, inputs, pins, Some(&report)).unwrap();
        assert_eq!(fs::read(&visits).unwrap(), b"iu");
        fs::remove_file(&visits).unwrap();
        match (&run.results[..], present) {
            ([CaseResult::InvalidOperation(message)], false) => {
                assert!(message.contains("registered.cs"));
                assert_eq!((run.summary.exit, run.summary.executed), (1, 1));
            }
            ([CaseResult::Error(message)], true) => {
                assert!(message.contains("framework references"));
                assert_eq!((run.summary.exit, run.summary.executed), (2, 0));
                fs::remove_file(&source).unwrap();
            }
            other => panic!("{other:?}"),
        }
        let xml = fs::read_to_string(run.directory.unwrap().join("canonical.trx")).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let mut results = doc
            .descendants()
            .filter(|n| n.has_tag_name("UnitTestResult"));
        let row = results.next().unwrap();
        assert_eq!(
            row.attribute("testId"),
            Some(architecture_type_census::METHOD.test_id)
        );
        assert_eq!(
            row.attribute("outcome"),
            Some(if present { "Error" } else { "Failed" })
        );
        assert!(results.next().is_none());
    }
    for pinned in [false, true] {
        for root in [None, Some(Path::new("")), Some(report.as_path())] {
            for step in 0..4 {
                match step {
                    0 => put(&app, "<Project>"),
                    1 => put(&app, "<Project/>"),
                    2 => put(&source, "class C {}"),
                    _ => fs::remove_file(&source).unwrap(),
                }
                let run = if pinned {
                    native::execute_pinned(&plan, inputs, pins, root)
                } else {
                    native::execute_referenced(&plan, inputs, &[], &[], root)
                }
                .unwrap();
                assert_eq!(fs::read(&visits).unwrap(), b"iu");
                fs::remove_file(&visits).unwrap();
                let count = usize::from(step != 2);
                assert_eq!(
                    (run.summary.exit, run.summary.executed, run.summary.methods),
                    (if step == 2 { 2 } else { 1 }, count, count)
                );
                match (&run.results[..], step) {
                    ([CaseResult::UnsupportedSyntax(_)], 0) => {}
                    ([CaseResult::InvalidOperation(text)], 1 | 3) => {
                        assert!(text.contains("registered.cs"))
                    }
                    ([CaseResult::Error(text)], 2) => assert!(text.contains("references")),
                    other => panic!("{other:?}"),
                }
                assert_eq!(run.directory.is_some(), root == Some(report.as_path()));
                if let Some(dir) = run.directory {
                    let xml = fs::read_to_string(dir.join("canonical.trx")).unwrap();
                    let doc = roxmltree::Document::parse(&xml).unwrap();
                    let rows: Vec<_> = doc
                        .descendants()
                        .filter(|n| n.has_tag_name("UnitTestResult"))
                        .collect();
                    assert_eq!(rows.len(), 1);
                    assert_eq!(rows[0].attribute("testId"), Some(uuid));
                    assert_eq!(
                        rows[0].attribute("outcome"),
                        Some(if step == 2 { "Error" } else { "Failed" })
                    );
                }
            }
        }
    }
}

const SOLUTION: &str = "tools/StrataLint.sln";
const GOOD: &str = r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#;
const FILTER: &str = concat!(
    "FullyQualifiedName=StrataLint.ArchitectureTests.TestProjectTopologyPolicyTests.",
    "CanonicalSolutionIncludesTruthOwnedTestProjectExactlyOnce"
);
const SELECTED: [&str; 3] = [ARCHITECTURE_PROJECT, "--filter", FILTER];
const EMPTY: [&str; 3] = [
    ARCHITECTURE_PROJECT,
    "--filter",
    "FullyQualifiedName=Documented.Missing.Scenario",
];
const EXPORT: &str = "TEST_RESULTS_DIRECTORY";

fn check_report(root: &Path, outcome: Option<&str>) {
    let mut entries = fs::read_dir(root).unwrap();
    let dir = entries.next().unwrap().unwrap();
    assert!(dir.file_name().to_str().unwrap().starts_with("invocation."));
    assert!(entries.next().is_none());
    let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let mut rows = doc
        .descendants()
        .filter(|n| n.has_tag_name("UnitTestResult"));
    if let Some(state) = outcome {
        let row = rows.next().unwrap();
        assert_eq!(
            row.attribute("testId"),
            Some("ffab3fc8-c00f-df72-953e-dcc68031a305")
        );
        assert_eq!(row.attribute("outcome"), Some(state));
    }
    assert!(rows.next().is_none());
    let counts = doc
        .descendants()
        .find(|n| n.has_tag_name("Counters"))
        .unwrap();
    for (field, one) in [
        ("total", outcome.is_some()),
        ("executed", outcome.is_some()),
        ("passed", outcome == Some("Passed")),
        ("failed", outcome == Some("Failed")),
    ] {
        assert_eq!(
            counts.attribute(field),
            Some(if one { "1" } else { "0" }),
            "{field}"
        );
    }
}

fn run_installed(
    binary: &Path,
    host: &Path,
    args: &[&str],
    vars: &[(&str, &str)],
    expected: i32,
) -> String {
    let result = Command::new(binary)
        .current_dir(host)
        .env_clear()
        .env("PATH", host)
        .env("TMPDIR", host.join("scratch"))
        .env("TRURETURING_ARCHITECTURE_TEST_CHECKOUT", "wrong")
        .env("TRURETURING_ARCHITECTURE_TEST_SOURCES", "wrong")
        .envs(vars.iter().copied())
        .arg("project-test")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(expected),
        "{args:?} {vars:?} {result:?}"
    );
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    let accepted: Vec<_> = stdout
        .lines()
        .filter(|line| line.starts_with("TEST_ASSEMBLY_EVIDENCE_ACCEPTED"))
        .collect();
    if expected == 0 {
        let exported = vars
            .iter()
            .any(|&(name, value)| name == EXPORT && !value.is_empty());
        let evidence = if exported { "trx" } else { "native" };
        assert_eq!(
            accepted,
            [format!(
                "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly=StrataLint.ArchitectureTests evidence={evidence} executed=1 cases=1"
            )]
        );
    } else {
        assert!(accepted.is_empty(), "{stdout}");
        assert!(!stderr.is_empty() || !stdout.is_empty(), "{args:?}");
    }
    assert_eq!(fs::read_dir(host.join("scratch")).unwrap().count(), 0);
    stderr
}

// The installed executable is the only release file. The selected row reads
// the solution directly, so any eager requirement for reference data fails.
fn bare_installation(host: &Path, binary: &Path) {
    let run =
        |args: &[&str], vars: &[(&str, &str)], code| run_installed(binary, host, args, vars, code);
    let solution = host.join(SOLUTION);
    put(&solution, GOOD);
    for vars in [&[][..], &[(EXPORT, "")]] {
        run(&SELECTED, vars, 0);
        assert!(run(&EMPTY, vars, 2).contains("TEST_EVIDENCE_FAILED"));
    }
    for entry in fs::read_dir(host).unwrap() {
        let name = entry.unwrap().file_name();
        assert!(!name.to_str().unwrap().starts_with("invocation."));
        assert_ne!(name, "canonical.trx");
        assert_ne!(name, "TestResults");
    }
    assert!(run(&EMPTY, &[(EXPORT, "../zero")], 2).contains("TEST_EVIDENCE_FAILED"));
    check_report(&host.join("../zero"), None);

    let references = binary.parent().unwrap().join("architecture-reference");
    for group in ["framework", "application"] {
        let root = references.join(group);
        fs::create_dir_all(&root).unwrap();
        let alias = host.join(group);
        symlink(&root, &alias).unwrap();
        let table = root.join("StrataLint.Engine.ecma335");
        let output = alias.join("StrataLint.Engine.ecma335/../../../../outside");
        for filter in [&EMPTY, &SELECTED] {
            run(filter, &[(EXPORT, output.to_str().unwrap())], 2);
            assert!(!table.exists());
            assert!(!host.join("../outside").exists());
        }
        fs::write(&table, b"repair").unwrap();
        fs::remove_file(&table).unwrap();
        fs::remove_file(alias).unwrap();
        fs::remove_dir(&root).unwrap();
    }
    fs::remove_dir(references).unwrap();

    put(&solution, "broken");
    run(&SELECTED, &[(EXPORT, "../failed")], 1);
    check_report(&host.join("../failed"), Some("Failed"));
    fs::remove_file(&solution).unwrap();
    run(&SELECTED, &[], 1);
    put(&solution, GOOD);
    run(&SELECTED, &[], 0);

    let reports = host.join("../reports");
    put(&reports, "keep");
    run(&SELECTED, &[(EXPORT, "../reports")], 2);
    assert_eq!(fs::read(&reports).unwrap(), b"keep");
    fs::remove_file(&reports).unwrap();
    run(&SELECTED, &[(EXPORT, "../reports")], 0);
    check_report(&reports, Some("Passed"));

    let prepared = host.join("ready").join(ARCHITECTURE_DLL);
    for ext in ["dll", "deps.json", "runtimeconfig.json"] {
        put(prepared.with_extension(ext), "forged");
    }
    for args in [
        &[][..],
        &["../wrong"],
        &[ARCHITECTURE_PROJECT, "--filter"],
        &[ARCHITECTURE_PROJECT, "--filter", "  "],
        &[ARCHITECTURE_PROJECT, "--filter", "worktree|"],
        &[ARCHITECTURE_PROJECT, "filter", "value"],
        &[ARCHITECTURE_PROJECT, "--filter", FILTER, "--filter", FILTER],
        &["--built-assembly", "wrong.dll"],
        &[
            "--built-assembly",
            prepared.to_str().unwrap(),
            "--filter",
            FILTER,
        ],
    ] {
        run(args, &[(EXPORT, "../invalid")], 2);
        assert!(!host.join("../invalid").exists());
    }
    run(&SELECTED, &[], 0);
}

fn interrupted_query(host: &Path, binary: &Path, filter: &str) {
    use rustix::process::{Pid, Signal, kill_process, kill_process_group, test_kill_process};
    use std::{
        os::unix::process::{CommandExt, ExitStatusExt},
        time::{Duration, Instant},
    };
    for pipe in ["closed", "open"] {
        let tmp = tempfile::tempdir_in(host).unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lock");
        let lock = fs::File::create(&path).unwrap();
        let code = if filter == FILTER { 2 } else { 1 };
        run_installed(
            binary,
            host,
            &[ARCHITECTURE_PROJECT, "--filter", filter],
            &[
                ("GIT_LEADER", path.to_str().unwrap()),
                ("GIT_PIPE", pipe),
                ("TMPDIR", scratch.path().to_str().unwrap()),
            ],
            code,
        );
        assert!(path.with_extension("held").exists());
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);
        let end = Instant::now() + Duration::from_secs(2);
        while lock.try_lock().is_err() {
            assert!(
                Instant::now() < end,
                "Git helper still holds the lock after {filter}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!path.with_extension("late").exists());
        run_installed(binary, host, &SELECTED, &[], 0);
    }
    for by_group in [false, true] {
        let tmp = tempfile::tempdir_in(host).unwrap();
        let ready = tmp.path().join("git.pid");
        let output = tmp.path().join("report");
        let mut child = Command::new(binary)
            .current_dir(host)
            .env_clear()
            .env("PATH", host)
            .env("GIT_WAIT", &ready)
            .env(EXPORT, &output)
            .arg("project-test")
            .args([ARCHITECTURE_PROJECT, "--filter", filter])
            .process_group(0)
            .spawn()
            .unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        let git = loop {
            if let Ok(text) = fs::read_to_string(&ready)
                && let Ok(raw) = text.parse::<i32>()
            {
                break Pid::from_raw(raw).unwrap();
            }
            if Instant::now() >= end || child.try_wait().unwrap().is_some() {
                let _ = child.kill();
                let _ = child.wait();
                panic!("Git did not enter the query");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let pid = Pid::from_child(&child);
        if by_group {
            kill_process_group(pid, Signal::TERM).unwrap();
        } else {
            kill_process(pid, Signal::TERM).unwrap();
        }
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= end {
                let _ = kill_process_group(git, Signal::KILL);
                let _ = child.kill();
                let _ = child.wait();
                panic!("interruption did not finish");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(status.signal(), Some(libc::SIGTERM));
        assert_eq!(test_kill_process(git), Err(rustix::io::Errno::SRCH));
        assert!(!output.exists());
        run_installed(binary, host, &SELECTED, &[], 0);
    }
}

fn main() {
    let args: Vec<_> = env::args().collect();
    match Path::new(&args[0]).file_name().unwrap().to_str().unwrap() {
        "git" => return git(&args[1..]),
        "entries-git" => return entries_git(&args[1..]),
        name @ ("stage-raw" | "stage-literal" | "others-raw" | "others-literal") => {
            return failed_inventory(name, &args[1..]);
        }
        _ => {}
    }
    let inventory = tempfile::tempdir().unwrap();
    typed_inventory(&inventory.path().canonicalize().unwrap());
    reference_order(&inventory.path().canonicalize().unwrap());
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let host = root.join("checkout");
    let install = root.join("release");
    let binary = install.join("trureturing-admission");
    fs::create_dir(&install).unwrap();
    fs::create_dir_all(host.join("scratch")).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_trureturing-admission"), &binary).unwrap();
    // Keep the executable name even when the command resolves Git through realpath.
    fs::copy(env::current_exe().unwrap(), host.join("git")).unwrap();
    bare_installation(&host, &binary);

    // With no source selector, Git first runs in the selected producer.
    // Exercise each implementation separately from catalog discovery.
    for filter in [
        "FullyQualifiedName~EnumerateDeclaredReturnsEveryTrackedFileUnderThePrefix",
        "FullyQualifiedName~ExecutableSourcesUseTheCanonicalCopyImplementation",
        "FullyQualifiedName~CandidateEnumerationAndHangGuardReadUntrackedBytes",
    ] {
        interrupted_query(&host, &binary, filter);
    }

    fs::create_dir(install.join("project-tests")).unwrap();
    let version = "e".repeat(40);
    let directory = install.join("selftest-sources").join(&version);
    let inventory = json!({
        "source":version,
        "policy":(0..10).map(|n|(n.to_string(),json!(""))).collect::<serde_json::Map<_,_>>(),
        "projects":[], "sources":{}
    })
    .to_string();
    let pointer = host.join("Meta/admission-selftest/source.json");
    let inventory_path = directory.join("inventory.json");
    put(&inventory_path, &inventory);
    let catalog = directory.join("architecture.json");
    let identities = ["tools/tracked", "tools/deleted", "tools/local", SOLUTION];
    let digest = sha(GOOD.as_bytes());
    let registered = identities
        .iter()
        .map(|s| (s.to_string(), json!(digest)))
        .collect::<serde_json::Map<_, _>>();
    put(&catalog, json!(registered).to_string());
    let git = host.join("git");
    let sources = || trureturing_architecture_project::registered_sources(&host, &install, &git);
    assert!(sources().unwrap().is_empty());
    assert!(
        trureturing_architecture_project::registered_sources(&host.join("absent"), &install, &git)
            .is_err()
    );
    let requests = host.join("git-requests");
    assert!(!requests.exists());
    put(
        &pointer,
        json!({"source":version,"inventory_sha256":sha(inventory.as_bytes())}).to_string(),
    );
    let expected = |solution| {
        vec![
            architecture_checkout::File {
                relative_path: SOLUTION.into(),
                full_path: solution,
            },
            architecture_checkout::File {
                relative_path: "tools/local".into(),
                full_path: host.join("tools/local"),
            },
        ]
    };
    let issued = expected(install.join("architecture-sources").join(&digest));
    put(host.join("tools/deleted"), b"recreated");
    assert!(
        trureturing_architecture_project::registered_sources(&host, &install, Path::new("git"))
            .is_err()
    );
    assert!(
        trureturing_architecture_project::registered_sources(&host, &install, &host.join("absent"))
            .is_err()
    );
    assert!(!requests.exists());
    assert_eq!(&*sources().unwrap(), issued.as_slice());
    let ordered = concat!(
        "ls-files --cached -z -- tools\n",
        "diff --cached --no-renames --diff-filter=D --name-only -z -- tools\n",
        "ls-files --others --exclude-standard -z -- tools\n",
    );
    assert_eq!(fs::read_to_string(&requests).unwrap(), ordered);
    // The kernel follows the link before resolving '..'. Source reads
    // cancel '..' first, so keep the catalog and payload on the same root.
    let via = host.join("via");
    symlink(install.join("project-tests"), &via).unwrap();
    let indirect = via.join("..");
    let through_parent =
        || trureturing_architecture_project::registered_sources(&host, &indirect, &git).unwrap();
    let leaf = Path::new("architecture-sources").join(&digest);
    assert_eq!(&*through_parent(), issued.as_slice());
    put(install.join(&leaf), b"issued");
    put(host.join(&leaf), b"other");
    let aliased = through_parent();
    assert_eq!(
        architecture_checkout::read_input(&aliased[0].full_path).unwrap(),
        b"issued"
    );
    let plain = host.join("plain");
    symlink(&install, &plain).unwrap();
    let linked = trureturing_architecture_project::registered_sources(&host, &plain, &git).unwrap();
    assert_eq!(&*linked, expected(plain.join(&leaf)).as_slice());
    // Expanding a short, valid link can push the body past PATH_MAX.
    let back = plain.join("project-tests/..");
    assert_eq!(
        &*trureturing_architecture_project::registered_sources(&host, &back, &git).unwrap(),
        &*linked
    );
    assert_eq!(
        architecture_checkout::read_input(&linked[0].full_path).unwrap(),
        b"issued"
    );
    fs::remove_file(install.join(&leaf)).unwrap();
    fs::remove_file(host.join(&leaf)).unwrap();
    fs::remove_file(&via).unwrap();
    assert!(trureturing_architecture_project::registered_sources(&host, &indirect, &git).is_err());
    // Same installation, distinct lexical parent, and a physical
    // body name that will not fit in a single pathname argument.
    #[cfg(target_os = "linux")]
    {
        let mut deep = host.join("deep");
        while deep.join(&leaf).as_os_str().len() + 230 < 4096 {
            deep.push("x".repeat(210));
        }
        fs::create_dir_all(&deep).unwrap();
        let n = 4096 - deep.join(&leaf).as_os_str().len() - 1;
        let moved = deep.join("y".repeat(n));
        assert_eq!(moved.join(&leaf).as_os_str().len(), 4096);
        fs::rename(&install, &moved).unwrap();
        let short = host.join("short");
        symlink(&moved, &short).unwrap();
        symlink(short.join("project-tests"), &via).unwrap();
        put(short.join(&leaf), b"issued");
        let selected = through_parent();
        let body = selected[0].full_path.clone();
        assert_eq!(architecture_checkout::read_input(&body).unwrap(), b"issued");
        put(short.join(&leaf), b"changed");
        assert_eq!(
            architecture_checkout::read_input(&body).unwrap(),
            b"changed"
        );
        let alias = body.parent().unwrap().parent().unwrap().to_owned();
        drop(selected);
        assert!(!alias.try_exists().unwrap());
        assert_eq!(fs::read(short.join(&leaf)).unwrap(), b"changed");
        fs::remove_file(&via).unwrap();
        fs::remove_file(short.join(&leaf)).unwrap();
        fs::rename(&moved, &install).unwrap();
    }
    assert_eq!(&*sources().unwrap(), issued.as_slice());
    put(&requests, []);
    put(host.join("fail-diff"), []);
    assert_eq!(sources().unwrap_err().to_string(), "index unavailable\n");
    assert_eq!(
        fs::read_to_string(&requests).unwrap(),
        ordered.split_once("ls-files --others").unwrap().0
    );
    fs::remove_file(host.join("fail-diff")).unwrap();
    put(host.join("bad-path"), []);
    assert!(sources().is_err());
    fs::remove_file(host.join("bad-path")).unwrap();
    assert_eq!(&*sources().unwrap(), issued.as_slice());
    let selected =
        |vars: &[(&str, &str)], code| run_installed(&binary, &host, &SELECTED, vars, code);
    let solution = host.join(SOLUTION);
    put(install.join(&leaf), GOOD);
    interrupted_query(&host, &binary, FILTER);
    for listing in ["cached", "deleted", "untracked"] {
        let marker = host.join(format!("solution-{listing}"));
        put(&marker, []);
        put(&solution, "broken");
        selected(&[], 1);
        put(&solution, GOOD);
        selected(&[], 0);
        fs::remove_file(&solution).unwrap();
        if listing != "untracked" {
            // A missing tracked file must not fall back to the catalog.
            selected(&[], 1);
        }
        fs::remove_file(&marker).unwrap();
        selected(&[], 0);
    }

    // Losing the index or Git itself cannot silently select the issued file.
    selected(&[("FAIL_GIT", "1")], 2);
    selected(&[("PATH", host.join("scratch").to_str().unwrap())], 2);
    selected(&[], 0);
    put(&inventory_path, "damaged");
    put(&requests, []);
    assert!(
        sources()
            .unwrap_err()
            .to_string()
            .contains("inventory differs")
    );
    assert!(fs::read(&requests).unwrap().is_empty());
    assert!(selected(&[], 2).contains("installed selftest inventory differs"));
    put(&inventory_path, &inventory);
    put(
        &catalog,
        json!({"tools/../file":"a".repeat(64)}).to_string(),
    );
    assert!(selected(&[], 2).contains("invalid architecture source entry"));
    put(&catalog, json!(registered).to_string());
    let archive = sha(b"archive");
    let development = "d".repeat(40);
    let mut historical = registered.clone();
    historical.insert(SOLUTION.into(), json!("b".repeat(64)));
    put(
        install
            .join("selftest-sources")
            .join(&development)
            .join("architecture.json"),
        json!(historical).to_string(),
    );
    put(
        host.join("Meta/tools-release.json"),
        json!({"version":format!("v1.2.3-dev.g{development}"),"sha256":archive}).to_string(),
    );
    put(host.join("tools/Makefile"), []);
    let cache = host
        .join("build/tools-releases")
        .join(format!("{archive}.tar.gz"));
    // A different development pin cannot override the selected inventory,
    // even when its archive is present and authentic.
    selected(&[], 0);
    put(&cache, b"archive");
    assert_eq!(&*sources().unwrap(), issued.as_slice());
    selected(&[], 0);
    fs::remove_file(pointer).unwrap();
    put(&cache, b"wrong");
    assert!(selected(&[], 2).contains("archive digest mismatch"));
    assert!(
        sources()
            .unwrap_err()
            .to_string()
            .contains("archive digest mismatch")
    );
    put(&cache, b"archive");
    assert_eq!(
        &*sources().unwrap(),
        expected(host.join(SOLUTION)).as_slice()
    );
    fs::remove_file(&cache).unwrap();
    // A non-regular target must fail before a read.
    symlink("/dev/null", &cache).unwrap();
    assert!(sources().unwrap_err().to_string().contains("non-regular"));
    fs::remove_file(&cache).unwrap();
    put(&cache, b"archive");
    // The matching installation selects the checkout file even when Git omits it.
    put(&solution, "broken");
    selected(&[], 1);
    put(&solution, GOOD);
    selected(&[], 0);
}
