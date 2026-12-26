//! The driver and make double share this Rust executable. Real source pins
//! are checked separately when the production package is prepared.
use repository_contract_project::{
    execute,
    inputs::{HANDLERS, Inputs},
};
use std::{
    env, fs,
    io::Write,
    os::unix::fs::symlink,
    path::Path,
    process::{self, Command},
    time::{Duration, Instant},
};

const PROJECT: &str =
    "tools/tests/StrataLint.RepositoryContract.Tests/StrataLint.RepositoryContract.Tests.csproj";
const CLASS: &str = "StrataLint.RepositoryContract.Tests.CliVerbLinkageTests";
const DEPOSIT: &str = "DepositWorkflowInvokesRegisteredFreezeCommands";
const EMIT: &str = "ScribeEmissionRemainsVisibleToTheExtractor";
const LINK: &str = "EveryCliVerbTheRepositoryInvokesIsImplemented";
const RELEASE: &str = "ReleaseCommandsRemainVisibleToTheExtractor";

fn fixture() -> Inputs {
    [
        (
            HANDLERS,
            "capacity-audit\nselftest\ndeposit-header-check\nledger-frozen\nledger-align",
        ),
        (
            "tools/Makefile",
            "dotnet run $CLI_PROJECT -- wrapper -- capacity-audit",
        ),
        (
            "tools/scripts/stratalint-selftest.sh",
            "run_cli selftest\nlocal args=(\n selftest\n)\nrun_cli \"${args[@]}\"",
        ),
        (
            "tools/scripts/scribe.sh",
            "PROJECT=StrataLint.Scribe.csproj\ndotnet run $PROJECT -- emit",
        ),
        (
            "tools/scripts/scribe-release.sh",
            "dotnet \"$SCRIBE_DLL\" resources release\ndotnet $SCRIBE_DLL resources verify-release",
        ),
    ]
    .into_iter()
    .map(|(p, t)| (p.to_owned(), t.to_owned()))
    .collect()
}

fn make() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    assert_eq!(args.len(), 2);
    assert_eq!(args[0], "-n");
    let root = env::current_dir().unwrap();
    assert_eq!(
        root,
        Path::new(&env::var_os("TRURETURING_REPOSITORY_CONTRACT_CHECKOUT").unwrap())
    );
    let target = &args[1];
    writeln!(
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("calls")
            .unwrap(),
        "{target}"
    )
    .unwrap();
    let mode = env::var("SCENARIO").unwrap();
    match mode.as_str() {
        "exit" if target == "emit" => {
            eprintln!("real failure");
            process::exit(39);
        }
        "sleep" => {
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        "stderr" => std::io::stderr().write_all(&vec![b'x'; 65537]).unwrap(),
        "stdout" => std::io::stdout().write_all(&vec![b'x'; 65537]).unwrap(),
        "limit" => std::io::stderr().write_all(&vec![b'x'; 65536]).unwrap(),
        "wrong" => {
            println!("echo mise exec http:trureturing-scribe -- trureturing-scribe release");
            return;
        }
        _ => (),
    }
    match target.as_str() {
        "deposit" if mode.starts_with("legacy") => {
            let profile = if mode == "legacy-pin" {
                "lean-deposit"
            } else {
                "lean-deposit-standalone"
            };
            println!(
                r#"mise -C Meta/{profile} exec http:trureturing-lean-deposit -- /usr/bin/env -C "{}" trureturing-lean-deposit "deposit" "$DEPOSIT_BASE" "$DEPOSIT_GID""#,
                root.display()
            );
        }
        "deposit" => {
            if mode != "no-query" {
                println!(
                    r#"mise --quiet config get --file Meta/lean-deposit-standalone/mise.toml 'tools."http:trureturing-lean-deposit".version'"#
                );
            }
            println!(
                r#"MISE_ACTIVATE_AGGRESSIVE=1 mise -C Meta/lean-deposit-standalone exec "http:trureturing-lean-deposit@$version" -- /bin/sh -c 'CDPATH= cd "$1" && shift && exec /usr/bin/env "$@"' env-in-directory "{}" trureturing-lean-deposit --packaged "deposit" "$DEPOSIT_BASE" "$DEPOSIT_GID""#,
                root.display()
            );
        }
        "emit" => println!(
            "mise -C Meta/scribe-emit exec http:trureturing-scribe -- trureturing-scribe emit"
        ),
        "scribe-release" => {
            println!("mise exec http:trureturing-scribe -- trureturing-scribe release")
        }
        _ => unreachable!(),
    }
}
fn profile(tool: &str, owner: &str) -> String {
    format!(
        "[tools.\"http:{tool}\"]\nurl='https://github.com/the-omega-institute/trureturing-harness-{owner}/releases/download/tag/bin'\nchecksum='sha256:{}'\n",
        "a".repeat(64)
    )
}
fn write(path: &Path, data: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn main() {
    if env::args().next().unwrap().ends_with("make") {
        return make();
    }
    if env::args().nth(1).is_some() {
        let result = execute(|| {
            let mut data = fixture();
            if env::var("SCENARIO").unwrap() == "missing-key" {
                data.insert(HANDLERS.into(), "deposit-header-check".into());
            }
            Ok(data)
        });
        process::exit(match result {
            Ok(code) => code.into(),
            Err(e) => {
                eprintln!("{e}");
                2
            }
        });
    }
    let sandbox = tempfile::tempdir().unwrap();
    let bin = sandbox.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let exe = env::current_exe().unwrap();
    symlink(&exe, bin.join("make")).unwrap();
    let dir = sandbox.path().join("private checkout");
    let lean = profile("trureturing-lean-deposit", "lean");
    let scribe = profile("trureturing-scribe", "scribe");
    let emit = dir.join("Meta/scribe-emit/mise.toml");
    for p in ["lean-deposit", "lean-deposit-standalone"] {
        write(&dir.join(format!("Meta/{p}/mise.toml")), &lean);
    }
    write(&emit, &scribe);
    write(&dir.join(".config/mise/conf.d/scribe.toml"), &scribe);
    write(
        &dir.join("Makefile"),
        "trureturing-lean-deposit --packaged ",
    );
    for args in [
        vec![
            "project-test",
            "./tools/tests/StrataLint.RepositoryContract.Tests/StrataLint.RepositoryContract.Tests.csproj",
        ],
        vec!["project-test", "StrataLint.RepositoryContract.Tests.dll"],
        vec!["project-test", PROJECT, "--filter", ""],
        vec!["project-test", PROJECT, "--filter", "("],
        vec![
            "project-test",
            PROJECT,
            "--filter",
            "FullyQualifiedName~NoMatchingTest",
        ],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_trureturing-admission"))
            .current_dir(&dir)
            .args(args)
            .env("PATH", &bin)
            .env_remove("TEST_RESULTS_DIRECTORY")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty() && !out.stderr.is_empty());
        assert!(!dir.join("calls").exists());
    }
    let mut runs = 0;
    let mut run = |mode: &str,
                   filter: &str,
                   exit: i32,
                   expected: &[(&str, &str)],
                   calls: &str,
                   reason: &str| {
        runs += 1;
        fs::write(dir.join("calls"), "").unwrap();
        let base = dir.join(format!("reports/{runs}"));
        let mut cmd = Command::new(&exe);
        cmd.current_dir(&dir)
            .args(["project-test", PROJECT])
            .env("PATH", &bin)
            .env("SCENARIO", mode)
            .env("TRURETURING_REPOSITORY_CONTRACT_CHECKOUT", "wrong")
            .env("TEST_RESULTS_DIRECTORY", &base);
        if !filter.is_empty() {
            cmd.args(["--filter", filter]);
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(exit), "{mode}: {out:?}");
        assert_eq!(fs::read_to_string(dir.join("calls")).unwrap(), calls);
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(reason),
            "{mode}: {out:?}"
        );
        if exit == 0 {
            assert!(out.stderr.is_empty());
            assert_eq!(
                String::from_utf8(out.stdout).unwrap(),
                format!(
                    "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly=StrataLint.RepositoryContract.Tests evidence=trx executed={}\n",
                    expected.len()
                )
            );
        } else {
            assert!(out.stdout.is_empty());
        }
        let files = fs::read_dir(&base)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(files.len(), 1);
        let text = fs::read_to_string(files[0].path().join("canonical.trx")).unwrap();
        let doc = roxmltree::Document::parse(&text).unwrap();
        let rows = doc
            .descendants()
            .filter(|node| node.tag_name().name() == "UnitTestResult")
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), expected.len());
        for (method, outcome) in expected {
            let name = format!("{CLASS}.{method}");
            let row = rows
                .iter()
                .find(|r| r.attribute("testName") == Some(&name))
                .unwrap();
            assert_eq!(row.attribute("outcome"), Some(*outcome));
            let definition = doc
                .descendants()
                .find(|d| {
                    d.tag_name().name() == "UnitTest"
                        && d.attribute("id") == row.attribute("testId")
                })
                .unwrap();
            let test = definition
                .descendants()
                .find(|n| n.tag_name().name() == "TestMethod")
                .unwrap();
            assert_eq!(
                test.attribute("codeBase"),
                Some("StrataLint.RepositoryContract.Tests.dll")
            );
        }
    };
    let all = [
        (DEPOSIT, "Passed"),
        (LINK, "Passed"),
        (EMIT, "Passed"),
        (RELEASE, "Passed"),
    ];
    let commands = "deposit\nemit\nscribe-release\n";
    run("pass", "", 0, &all, commands, "");
    run(
        "pass",
        "FullyQualifiedName~DepositWorkflowInvokesRegisteredFreezeCommands",
        0,
        &all[..1],
        "deposit\n",
        "",
    );
    run(
        "pass",
        "(DisplayName~Deposit|FullyQualifiedName~Emission)&Name!=unrelated",
        0,
        &[all[0], all[2]],
        "deposit\nemit\n",
        "",
    );
    run(
        "pass",
        "NoMatchingTest",
        2,
        &[],
        "",
        "TEST_EVIDENCE_FAILED dotnet test executed zero tests",
    );
    let mut mixed = all;
    mixed[2].1 = "Failed";
    run(
        "exit",
        "",
        1,
        &mixed,
        commands,
        "make -n emit exited 39: real failure",
    );
    run(
        "missing-key",
        DEPOSIT,
        1,
        &[(DEPOSIT, "Failed")],
        "deposit\n",
        "ledger-frozen",
    );
    run(
        "no-query",
        DEPOSIT,
        1,
        &[(DEPOSIT, "Failed")],
        "deposit\n",
        "config get",
    );
    run(
        "wrong",
        RELEASE,
        1,
        &[(RELEASE, "Failed")],
        "scribe-release\n",
        "expected mise exec",
    );
    for mode in ["stdout", "stderr"] {
        run(
            mode,
            EMIT,
            1,
            &[(EMIT, "Failed")],
            "emit\n",
            "exceeded 65536",
        );
    }
    run("limit", EMIT, 0, &all[2..3], "emit\n", "");
    let then = Instant::now();
    run(
        "sleep",
        EMIT,
        1,
        &[(EMIT, "Failed")],
        "emit\n",
        "timed out after 10 seconds",
    );
    assert!((10..30).contains(&then.elapsed().as_secs()));
    fs::remove_file(&emit).unwrap();
    run("pass", "", 1, &mixed, commands, "Meta/scribe-emit");
    let variants = scribe.replace("\"]", "\".platforms.x]");
    for invalid in [
        scribe.replace("harness-scribe", "harness-lean"),
        scribe.replace(&"a".repeat(64), &"A".repeat(64)),
        "[tools.\"http:trureturing-scribe\".platforms]".into(),
        format!(
            "{variants}{}",
            variants.replace(".x]", ".y]").replace("sha256", "sha1")
        ),
    ] {
        write(&emit, &invalid);
        run(
            "pass",
            EMIT,
            1,
            &[(EMIT, "Failed")],
            "emit\n",
            "invalid issued asset",
        );
    }
    write(&emit, &variants);
    run("pass", "", 0, &all, commands, "");
    let host = dir.join(".github/scripts/next.sh");
    write(&host, "# run_cli ignored\nrun_cli \\\n  absent-verb\n");
    run(
        "pass",
        LINK,
        1,
        &[(LINK, "Failed")],
        "",
        ".github/scripts/next.sh:2  StrataLint:absent-verb",
    );
    fs::remove_file(&host).unwrap();
    write(&dir.join("tools/Makefile"), "");
    run("pass", LINK, 1, &[(LINK, "Failed")], "", "capacity-audit");
    fs::remove_file(dir.join("tools/Makefile")).unwrap();
    fs::create_dir_all(dir.join("tools/scripts")).unwrap();
    run(
        "pass",
        EMIT,
        1,
        &[(EMIT, "Failed")],
        "emit\n",
        "Scribe:emit",
    );
    for (path, text) in fixture() {
        if path != HANDLERS {
            write(&dir.join(path), &text);
        }
    }
    run("pass", "", 0, &all, commands, "");
    write(
        &dir.join("tools/scripts/scribe-release.sh"),
        "dotnet $SCRIBE_DLL resources",
    );
    run(
        "pass",
        RELEASE,
        1,
        &[(RELEASE, "Failed")],
        "scribe-release\n",
        "found 1 of 1",
    );
    write(&dir.join("Makefile"), "");
    run("legacy", DEPOSIT, 0, &all[..1], "deposit\n", "");
    write(&dir.join("Meta/tools-release.json"), "{}");
    run("legacy-pin", DEPOSIT, 0, &all[..1], "deposit\n", "");
}
