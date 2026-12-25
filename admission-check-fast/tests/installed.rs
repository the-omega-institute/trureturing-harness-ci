//! Run the installed driver. Its only available child program is this Rust mock.
use std::{
    env, fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, exit},
};
use trureturing_check_fast::MATERIALS;

const DECLARATION: &str = "CHECK_FAST_FILTER := first|second\n";

fn dotnet() {
    let args: Vec<_> = env::args().skip(1).collect();
    let root = PathBuf::from(env::var_os("INSTALL").unwrap());
    let view = env::current_dir().unwrap();
    let case = env::var("CASE").unwrap();
    assert_ne!(view, root);
    let read = |p: &str| fs::read_to_string(p).unwrap();
    assert_eq!(read("tools/Makefile"), DECLARATION);
    assert_eq!(read("global.json"), "host");
    assert_eq!(
        read("tools/Architecture/BannedSymbols.Determinism.txt"),
        "package"
    );
    assert_eq!(
        read("tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs"),
        "package"
    );
    assert_eq!(
        read("tools/TestSupport/StrataLint.TestSupport/TemporaryFileSystem.cs"),
        "package"
    );
    if args[0] == "vstest" {
        assert_eq!(args.len(), 8);
        for (arg, name) in args[1..4].iter().zip([
            "StrataLint.Tests.dll",
            "StrataLint.ArchitectureTests.dll",
            "StrataLint.WorkflowScript.Tests.dll",
        ]) {
            assert_eq!(Path::new(arg), view.join("tools/tests/fast").join(name));
            assert_eq!(read(arg), "assembly");
        }
        assert_eq!(read("tools/tests/fast/StrataLint.Runtime.dll"), "shared");
        assert_eq!(read("tools/tests/fast/override.dll"), "private");
        assert!(!Path::new("tools/tests/fast/ignored.json").exists());
        assert_eq!(
            args[4..7],
            [
                "--TestCaseFilter:first|second",
                "--logger:console;verbosity=normal",
                "--logger:trx;LogFileName=canonical.trx"
            ]
        );
        let results = Path::new(args[7].strip_prefix("--ResultsDirectory:").unwrap());
        assert!(results.is_dir());
        if case == "ephemeral" {
            assert_eq!(results, view.join("results"));
        } else {
            assert_eq!(
                results.parent(),
                Some(root.join("retained results").as_path())
            );
            assert!(
                results
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("invocation.")
            );
        }
        fs::write(results.join("started"), view.as_os_str().as_encoded_bytes()).unwrap();
        println!("run");
        eprintln!("runner stderr");
        if case == "failed" {
            exit(1);
        }
    } else {
        assert_eq!(args.len(), 4);
        assert_eq!(
            Path::new(&args[0]),
            root.join("managed/StrataLint.TestEvidence.dll")
        );
        assert_eq!(args[1..3], ["verify-trx", "--results-directory"]);
        let started = fs::read(Path::new(&args[3]).join("started")).unwrap();
        assert_eq!(started, view.as_os_str().as_encoded_bytes());
        println!("verify");
        eprintln!("verifier stderr");
        if case == "rejected" {
            exit(37);
        }
    }
}

fn main() {
    if Path::new(&env::args_os().next().unwrap())
        .file_name()
        .unwrap()
        == "dotnet"
    {
        return dotnet();
    }
    let work = tempfile::tempdir().unwrap();
    let root = work.path().canonicalize().unwrap();
    let driver = root.join("trureturing-admission");
    fs::copy(env!("CARGO_BIN_EXE_trureturing-admission"), &driver).unwrap();
    let tmp = root.join("scratch");
    fs::create_dir(&tmp).unwrap();
    let invoke = |args: &[&str], case: &str, status: i32, out: &str, err: &str| {
        let result = Command::new(&driver)
            .current_dir(&root)
            .env_clear()
            .env("PATH", &root)
            .env("INSTALL", &root)
            .env("TMPDIR", &tmp)
            .env("CASE", case)
            .env(
                "TEST_RESULTS_DIRECTORY",
                if case == "ephemeral" {
                    ""
                } else {
                    "retained results"
                },
            )
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(status), "{case} {result:?}");
        assert_eq!(result.stdout, out.as_bytes(), "{case}");
        assert_eq!(result.stderr, err.as_bytes(), "{case}");
        assert!(fs::read_dir(&tmp).unwrap().next().is_none());
    };
    let cmd = &["check-fast"];
    invoke(
        &["check-fast", "extra"],
        "usage",
        2,
        "",
        "USAGE: trureturing-admission check-fast\n",
    );
    let write = |p: &str, content: &str| {
        let path = root.join(p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    };
    write("check-fast/filter", "first|second");
    for (text, msg) in [
        ("", "missing CHECK_FAST_FILTER declaration"),
        (
            "CHECK_FAST_FILTER :=  \n",
            "missing CHECK_FAST_FILTER declaration",
        ),
        (
            "CHECK_FAST_FILTER := partial\nCHECK_FAST_FILTER := extra",
            "duplicate CHECK_FAST_FILTER declaration",
        ),
        (
            "CHECK_FAST_FILTER := first",
            "CHECK_FAST_FILTER differs from the published fast test selection",
        ),
        (
            "CHECK_FAST_FILTER := first|seconD",
            "CHECK_FAST_FILTER differs from the published fast test selection",
        ),
    ] {
        write("Makefile", text);
        invoke(
            cmd,
            "invalid",
            2,
            "",
            &format!("INFRASTRUCTURE_FAILURE check-fast: {msg}\n"),
        );
    }
    write("Makefile", DECLARATION);
    for (path, dir) in MATERIALS {
        write(&format!("{dir}/{path}"), "package");
    }
    write("global.json", "host");
    for name in [
        "StrataLint.Tests",
        "StrataLint.ArchitectureTests",
        "StrataLint.WorkflowScript.Tests",
    ] {
        write(&format!("check-fast/assemblies/{name}.dll"), "assembly");
    }
    write("managed/StrataLint.Runtime.dll", "shared");
    write("managed/override.dll", "shared");
    write("managed/ignored.json", "ignored");
    write("check-fast/assemblies/override.dll", "private");
    write("tools/StrataLint.sln", "present");
    let missing = std::io::Error::from_raw_os_error(2);
    invoke(
        cmd,
        "incomplete checkout",
        2,
        "",
        &format!("INFRASTRUCTURE_FAILURE check-fast: {missing}\n"),
    );
    assert!(!root.join("retained results").exists());
    fs::remove_file(root.join("tools/StrataLint.sln")).unwrap();
    symlink(env::current_exe().unwrap(), root.join("dotnet")).unwrap();
    assert_eq!(trureturing_check_fast::policy::test_failure(None), Some(2));
    invoke(cmd, "failed", 1, "run\n", "runner stderr\n");
    for (case, code) in [("rejected", 37), ("recovered", 0), ("ephemeral", 0)] {
        invoke(
            cmd,
            case,
            code,
            "run\nverify\n",
            "runner stderr\nverifier stderr\n",
        );
    }
    let retained = fs::read_dir(root.join("retained results"))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(retained.len(), 3);
    for entry in retained {
        assert!(entry.path().join("started").is_file());
    }
}
