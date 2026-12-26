use std::{
    env, fs,
    io::Write,
    os::unix::fs::symlink,
    path::Path,
    process::{self, Command},
};

const PROJECT: &str =
    "tools/tests/StrataLint.Cache.Native.Tests/StrataLint.Cache.Native.Tests.csproj";
const NAME: &str = "StrataLint.Cache.Native.Tests.NativeCacheReuseTests.MissingTransientSetupFilesDoNotInvalidateCompiledModules";
const ACCEPT: &str = "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly=StrataLint.Cache.Native.Tests evidence=trx executed=1\n";
const EMPTY: &str = "TEST_EVIDENCE_FAILED dotnet test executed zero tests\n";

fn elan() {
    let mode = env::var("MODE").unwrap();
    let args: Vec<_> = env::args().skip(1).collect();
    let lib = Path::new(".lake/build/lib/lean");
    let ir = Path::new(".lake/build/ir");
    let again = lib.exists();
    let mut expected = vec!["run", "caller:pin", "lake", "build"];
    if again {
        expected.push("--no-build");
    }
    assert_eq!(args, expected);
    assert_eq!(env::var("GITHUB_EVENT_NAME").unwrap(), "");
    assert_eq!(env::var("CANDIDATE_SHA").unwrap(), "");
    assert_eq!(env::var("CI_WORKFLOW_INPUTS").unwrap(), "null");
    assert!(env::var_os("STRATALINT_CACHE_WRITES").is_none());
    assert_eq!(
        fs::read_to_string("lean-toolchain").unwrap(),
        "caller:pin\n"
    );
    assert_eq!(
        fs::read_to_string("lakefile.toml").unwrap(),
        "name = \"cacheFixture\"\ndefaultTargets = [\"Fixture\"]\n[[lean_lib]]\nname = \"Fixture\""
    );
    assert_eq!(
        fs::read_to_string("Fixture/Dependency.lean").unwrap(),
        "def fixtureValue : Nat := 3\n"
    );
    assert_eq!(
        fs::read_to_string("Fixture.lean").unwrap(),
        "import Fixture.Dependency\ntheorem fixture_result : fixtureValue = 3 := rfl\n"
    );
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(env::var_os("LOG").unwrap())
        .unwrap();
    writeln!(log, "{}", args.join(" ")).unwrap();
    if (!again && mode == "build") || (again && mode == "reuse") {
        print!("lake out");
        eprint!("lake err");
        process::exit(51);
    }
    if !again && ["stdout", "stderr", "limit"].contains(&mode.as_str()) {
        let bytes = vec![b'a'; 1024 * 1024 + usize::from(mode != "limit")];
        if mode != "stderr" {
            std::io::stdout().write_all(&bytes).unwrap();
        }
        if mode != "stdout" {
            std::io::stderr().write_all(&bytes).unwrap();
        }
    }
    if !again {
        fs::create_dir_all(lib.join("Fixture")).unwrap();
        fs::create_dir_all(ir.join("Fixture")).unwrap();
        for stem in ["Fixture", "Fixture/Dependency"] {
            fs::write(lib.join(format!("{stem}.olean")), stem).unwrap();
            fs::write(ir.join(format!("{stem}.setup.json")), []).unwrap();
        }
        fs::write(ir.join("keep.json"), b"keep").unwrap();
        match mode.as_str() {
            "dirlib" => symlink("Fixture", lib.join("Other")).unwrap(),
            "dirir" => symlink("Fixture", ir.join("Other")).unwrap(),
            "shared-setup" => {
                fs::remove_file(ir.join("Fixture.setup.json")).unwrap();
                symlink("Fixture", ir.join("Other")).unwrap();
            }
            "dirpair" | "dirswap" => {
                fs::rename(lib.join("Fixture"), ".lake/build/original").unwrap();
                symlink("../../original", lib.join("Fixture")).unwrap();
            }
            "irpair" => {
                fs::rename(ir.join("Fixture"), ".lake/build/setup").unwrap();
                symlink("../setup", ir.join("Fixture")).unwrap();
            }
            "cycle" => symlink("..", lib.join("Fixture/loop")).unwrap(),
            "outside" => {
                fs::remove_dir_all(ir.join("Fixture")).unwrap();
                symlink(env::var_os("SENTINEL").unwrap(), ir.join("Fixture")).unwrap();
            }
            "alias" => symlink("Fixture.olean", lib.join("Third.olean")).unwrap(),
            "broken" => symlink("missing", lib.join("Third.olean")).unwrap(),
            "setup-alias" => symlink("Fixture.setup.json", ir.join("Third.setup.json")).unwrap(),
            "pair" | "retarget" => {
                fs::rename(lib.join("Fixture.olean"), lib.join("real")).unwrap();
                symlink("real", lib.join("Fixture.olean")).unwrap();
            }
            "setup-pair" => {
                fs::rename(ir.join("Fixture.setup.json"), ir.join("real")).unwrap();
                symlink("real", ir.join("Fixture.setup.json")).unwrap();
            }
            "few" => fs::remove_file(lib.join("Fixture.olean")).unwrap(),
            "many" => fs::write(lib.join("third.olean"), []).unwrap(),
            "ir" => fs::remove_file(ir.join("Fixture.setup.json")).unwrap(),
            "extra" => fs::write(ir.join("third.setup.json"), []).unwrap(),
            _ => {}
        }
    } else {
        assert_eq!(fs::read(ir.join("keep.json")).unwrap(), b"keep");
        for stem in ["Fixture", "Fixture/Dependency"] {
            assert!(!ir.join(format!("{stem}.setup.json")).exists());
            let file = lib.join(format!("{stem}.olean"));
            assert_eq!(fs::read_to_string(&file).unwrap(), stem);
            if mode == stem {
                fs::write(file, b"changed").unwrap();
            }
        }
        if mode == "dirswap" {
            fs::create_dir(lib.join("alternate")).unwrap();
            fs::write(lib.join("alternate/Dependency.olean"), b"changed").unwrap();
            fs::remove_file(lib.join("Fixture")).unwrap();
            symlink("alternate", lib.join("Fixture")).unwrap();
        }
        if mode == "setup-pair" {
            assert!(ir.join("real").is_file());
            assert!(!ir.join("Fixture.setup.json").is_symlink());
        }
        if mode == "retarget" {
            let link = lib.join("Fixture.olean");
            fs::remove_file(&link).unwrap();
            symlink("Fixture/Dependency.olean", link).unwrap();
        }
        if mode == "gone" {
            fs::remove_file(lib.join("Fixture.olean")).unwrap();
        }
    }
}

fn main() {
    if Path::new(&env::args_os().next().unwrap())
        .file_name()
        .unwrap()
        == "elan"
    {
        return elan();
    }
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    for sub in ["bin", "scratch", "out", "host"] {
        fs::create_dir(root.join(sub)).unwrap();
    }
    fs::copy(env::current_exe().unwrap(), root.join("bin/elan")).unwrap();
    let pin = root.join("host/lean-toolchain");
    let log = root.join("log");
    let reports = root.join("out");
    let outside = root.join("external");
    fs::create_dir(&outside).unwrap();
    let marker = outside.join("Dependency.setup.json");
    fs::write(&marker, b"intact").unwrap();
    let invoke = |mode: &str, args: &[&str], code: i32, calls: usize, expected: Option<&str>| {
        fs::write(&log, []).unwrap();
        let prior = fs::read_dir(&reports)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>();
        let result = Command::new(env!("CARGO_BIN_EXE_trureturing-admission"))
            .current_dir(root.join("host"))
            .env("PATH", root.join("bin"))
            .env("TMPDIR", root.join("scratch"))
            .env("MODE", mode)
            .env("SENTINEL", &outside)
            .env("LOG", &log)
            .env(
                "TRURETURING_NATIVE_CACHE_TEST_CHECKOUT",
                root.join("unused"),
            )
            .env("GITHUB_EVENT_NAME", "push")
            .env("CANDIDATE_SHA", "sha")
            .env("CI_WORKFLOW_INPUTS", "{}")
            .env("STRATALINT_CACHE_WRITES", "1")
            .env_remove("JUDGE_SEED_EVIDENCE")
            .env("TEST_RESULTS_DIRECTORY", "../out")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(code),
            "{mode} {args:?}: {result:?}"
        );
        assert_eq!(
            fs::read_to_string(&log).unwrap().lines().count(),
            calls,
            "{mode}"
        );
        assert_eq!(fs::read_dir(root.join("scratch")).unwrap().count(), 0);
        if code == 0 {
            assert_eq!(result.stdout, ACCEPT.as_bytes());
            assert!(result.stderr.is_empty());
        } else {
            assert!(result.stdout.is_empty());
            assert!(!result.stderr.is_empty());
        }
        let new = fs::read_dir(&reports)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|d| !prior.contains(d))
            .collect::<Vec<_>>();
        if expected.is_none() {
            assert!(new.is_empty());
            return String::new();
        }
        assert_eq!(new.len(), 1);
        assert!(
            new[0]
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("invocation.")
        );
        let file = fs::read_dir(&new[0])
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let xml = fs::read_to_string(file).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let rows = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "UnitTestResult")
            .collect::<Vec<_>>();
        if expected == Some("empty") {
            assert!(rows.is_empty());
            assert_eq!(result.stderr, EMPTY.as_bytes());
        } else {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].attribute("testName"), Some(NAME));
            assert_eq!(rows[0].attribute("outcome"), expected);
            let method = doc
                .descendants()
                .find(|n| n.tag_name().name() == "TestMethod")
                .unwrap();
            assert_eq!(
                method.attribute("codeBase"),
                Some("StrataLint.Cache.Native.Tests.dll")
            );
        }
        xml
    };
    let project = ["project-test", PROJECT];
    fs::write(reports.join("stale.trx"), b"stale").unwrap();
    let missing = invoke("", &project, 1, 0, Some("Failed"));
    assert!(missing.contains(pin.to_str().unwrap()));
    fs::write(&pin, "\u{feff} caller:pin \r\n").unwrap();
    invoke("", &project, 0, 2, Some("Passed"));
    for filter in [
        format!("FullyQualifiedName={NAME}"),
        "transientsetup".into(),
        "(DisplayName~Fixture|FullyQualifiedName~nativecache)&Category!=slow".into(),
    ] {
        invoke(
            "",
            &["project-test", PROJECT, "--filter", &filter],
            0,
            2,
            Some("Passed"),
        );
    }
    invoke(
        "",
        &[
            "project-test",
            PROJECT,
            "--filter",
            "FullyQualifiedName=Documented.Missing.Scenario",
        ],
        2,
        0,
        Some("empty"),
    );
    for args in [
        &["project-test", &format!("./{PROJECT}")][..],
        &["project-test", "StrataLint.Cache.Native.Tests"],
        &["project-test", &format!("/{PROJECT}")],
        &[
            "project-test",
            "tools/tests/StrataLint.Cache.Tests/StrataLint.Cache.Tests.csproj",
        ],
        &[
            "project-test",
            "tools/tests/StrataLint.ArchitectureTests/StrataLint.ArchitectureTests.csproj",
        ],
        &["project-test", PROJECT, "--filter", "FullyQualifiedName~"],
        &["project-test", PROJECT, "--filter", "((a)"],
        &["project-test", PROJECT, "--filter", "a|b", "--filter", "c"],
        &["project-test", PROJECT, "--filter", " "],
        &["project-test", PROJECT, "--filter", "("],
        &[
            "project-test",
            "--built-assembly",
            "StrataLint.Cache.Native.Tests.dll",
        ],
        &["project-test", PROJECT, "extra"],
        &["other", PROJECT],
    ] {
        invoke("", args, 2, 0, None);
    }
    for mode in [
        "build",
        "few",
        "many",
        "alias",
        "broken",
        "setup-alias",
        "dirlib",
        "dirir",
        "dirswap",
        "cycle",
        "outside",
        "retarget",
        "ir",
        "extra",
        "reuse",
        "Fixture",
        "Fixture/Dependency",
        "gone",
        "stdout",
        "stderr",
    ] {
        let second = [
            "reuse",
            "Fixture",
            "Fixture/Dependency",
            "gone",
            "retarget",
            "dirswap",
        ]
        .contains(&mode);
        let report = invoke(mode, &project, 1, 1 + usize::from(second), Some("Failed"));
        if mode == "build" || mode == "reuse" {
            assert!(report.contains("lake outlake err"));
        }
        if mode == "stdout" || mode == "stderr" {
            assert!(report.contains("process output exceeded 1048576 bytes"));
        }
    }
    assert_eq!(fs::read(marker).unwrap(), b"intact");
    invoke("dirpair", &project, 0, 2, Some("Passed"));
    invoke("shared-setup", &project, 0, 2, Some("Passed"));
    invoke("irpair", &project, 0, 2, Some("Passed"));
    invoke("pair", &project, 0, 2, Some("Passed"));
    invoke("setup-pair", &project, 0, 2, Some("Passed"));
    invoke("limit", &project, 0, 2, Some("Passed"));
    invoke("", &project, 0, 2, Some("Passed"));

    assert_eq!(fs::read(reports.join("stale.trx")).unwrap(), b"stale");
    let evidence = root.join("processes");
    let mut plain = Command::new(env!("CARGO_BIN_EXE_trureturing-admission"));
    plain
        .current_dir(root.join("host"))
        .env("TMPDIR", root.join("scratch"))
        .env("JUDGE_SEED_EVIDENCE", &evidence)
        .env("PATH", root.join("bin"))
        .env("MODE", "reuse")
        .env("LOG", &log)
        .env_remove("TEST_RESULTS_DIRECTORY")
        .args(project);
    let failed = plain.output().unwrap();
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        String::from_utf8(failed.stderr)
            .unwrap()
            .contains("lake outlake err")
    );
    assert_eq!(fs::read_dir(root.join("scratch")).unwrap().count(), 0);
    let mut codes = vec![];
    for entry in fs::read_dir(&evidence).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().unwrap() != "json" {
            continue;
        }
        let actual: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let code = actual["child_exit"].as_i64().unwrap();
        assert_eq!(actual["executable"], "elan");
        assert_eq!(actual["guard_expired"], false);
        assert_eq!(actual["phase"], "output-drain");
        assert!(!Path::new(actual["working_directory"].as_str().unwrap()).exists());
        if code == 51 {
            assert_eq!(actual["arguments"][4], "--no-build");
            assert_eq!(
                fs::read(path.with_extension("stdout.log")).unwrap(),
                b"lake out"
            );
            assert_eq!(
                fs::read(path.with_extension("stderr.log")).unwrap(),
                b"lake err"
            );
        }
        codes.push(code);
    }
    codes.sort();
    assert_eq!(codes, [0, 51]);
    let retry = plain
        .env("MODE", "")
        .env("TEST_RESULTS_DIRECTORY", "")
        .env_remove("JUDGE_SEED_EVIDENCE")
        .output()
        .unwrap();
    assert!(retry.status.success());
    assert_eq!(retry.stdout, ACCEPT.as_bytes());
    assert_eq!(fs::read_dir(root.join("scratch")).unwrap().count(), 0);
    assert_eq!(fs::read_dir(root.join("host")).unwrap().count(), 1);
}
