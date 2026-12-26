//! The only program on PATH is this test's dotnet double.
use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process::{self, Command, Stdio},
    time::{Duration, Instant},
};

const CAP: &str = "capability-proof";
const BAN: &str = "banned-api-proof";
const CAP_PROJECT: &str = "tools/tests/CompileFailProof/CompileFailProof.csproj";
const BAN_PROJECT: &str = "tools/tests/BannedApiCompileFailProof/BannedApiCompileFailProof.csproj";
const ENGINE: &str = "tools/StrataLint.Engine/StrataLint.Engine.csproj";
const SOURCE: &str = "tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs";
const CAP_ERROR: &str = "MissingCapability.cs(13,27): error CS7036: missing 'metaClear'\n";
const BAN_ERROR: &str = "BannedApiViolations.cs(2,4): error RS0030: banned\n";
const OVERFLOW: &str =
    "INFRASTRUCTURE_FAILURE compile-proof: process output exceeded 16777216 bytes\n";
const LIMIT: usize = 16 * 1024 * 1024;
const RESTORE: &str = "out\nerr\n";

fn main() {
    if env::current_exe().unwrap().file_name().unwrap() == "resolve-framework" {
        let root = env::var("BASE").unwrap();
        assert_eq!(Path::new(&env::args_os().nth(1).unwrap()), Path::new(&root));
        let case = env::var("CASE").unwrap();
        assert!(!case.starts_with("opaque") && !case.starts_with("unknown route"));
        assert!(!matches!(
            case.as_str(),
            "other tagged call" | "shifted exec" | "waiting shifted"
        ));
        #[cfg(target_os = "linux")]
        check_roll_forward(&case);
        if env::args().nth(2).as_deref() == Some("--list-runtimes") {
            // The first resolver runs successfully, then the same path
            // is absent when the driver checks the framework.
            if case == "waiting second resolver failure tail" {
                let resolver = env::current_exe().unwrap();
                fs::rename(&resolver, resolver.with_extension("saved")).unwrap();
            }
            if case.starts_with("missing library") {
                std::io::stderr().write_all(b"resolver\xfe").unwrap();
                process::exit(2);
            }
            if !case.starts_with("no framework") {
                print!("{}", inventory(&root));
            }
            process::exit(0);
        }
        if case == "waiting cancelled resolver failure tail" {
            fs::write(Path::new(&root).join("resolver.ready"), "").unwrap();
            std::thread::sleep(Duration::from_secs(3));
        }
        if case.starts_with("no framework") {
            std::io::stdout().write_all(b"resolver stdout\xff").unwrap();
            std::io::stderr().write_all(b"resolver stderr\xfe").unwrap();
            process::exit(74);
        }
        process::exit(0);
    }
    if Path::new(&env::args_os().next().unwrap())
        .file_name()
        .is_some_and(|name| name == "dotnet" || name == "dispatcher")
    {
        mock_compiler();
    }
    launcher_prefix_memory();
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp
        .path()
        .canonicalize()
        .unwrap()
        .join("installed [release]");
    let host = tmp.path().join("host");
    let scratch = tmp.path().join("scratch");
    for dir in [&bin, &host, &scratch] {
        fs::create_dir(dir).unwrap();
    }
    let cli = bin.join("trureturing-admission");
    fs::copy(env!("CARGO_BIN_EXE_trureturing-admission"), &cli).unwrap();
    fs::copy(env::current_exe().unwrap(), bin.join("dotnet")).unwrap();
    fs::create_dir(bin.join("native")).unwrap();
    fs::copy(
        env::current_exe().unwrap(),
        bin.join("native/resolve-framework"),
    )
    .unwrap();
    let fixtures = bin.join("compile-proof");
    for path in [
        "Directory.Build.props",
        "Directory.Packages.props",
        "global.json",
        "tools/tests/Directory.Build.props",
        "tools/Architecture/BannedSymbols.Determinism.txt",
        "tools/Architecture/BannedSymbols.txt",
        "tools/Architecture/BannedSymbols.Guid.txt",
        "tools/tests/BannedApiCompileFailProof/packages.lock.json",
        "tools/tests/CompileFailProof/MissingCapability.cs",
        BAN_PROJECT,
    ] {
        put(&fixtures, path, path);
    }
    let reference =
        r#"<ProjectReference Include="../../StrataLint.Engine/StrataLint.Engine.csproj" />"#;
    put(
        &fixtures,
        CAP_PROJECT,
        &format!("<Project>{reference}</Project>"),
    );
    put(&fixtures, SOURCE, "blank\ncall // banned-api-proof\n");
    blocked_delivery(&cli, &bin, &host, &scratch);
    let fallback = bin.join("fallback");
    let run = |proof: &str, case: &str, code, out: &str, err: &str| {
        let path = if case.starts_with("fallback") {
            env::join_paths([&bin, &fallback]).unwrap()
        } else {
            bin.as_os_str().to_owned()
        };
        let result = Command::new(&cli)
            .args(["compile-proof", proof])
            .current_dir(&host)
            .env_clear()
            .env("PATH", path)
            .env("TMPDIR", &scratch)
            .env("CASE", case)
            .env("BASE", &bin)
            .env("PROOF", proof)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{case}: {result:?}");
        assert_eq!(String::from_utf8(result.stdout).unwrap(), out, "{case}");
        assert_eq!(String::from_utf8(result.stderr).unwrap(), err, "{case}");
        assert_eq!(scratch.read_dir().unwrap().count(), 0);
    };
    run(
        "unknown",
        "invalid",
        2,
        "",
        "INFRASTRUCTURE_FAILURE compile-proof: USAGE: StrataLint compile-proof capability-proof|banned-api-proof\n",
    );
    for (proof, diagnostic, error) in [(CAP, "CS7036", CAP_ERROR), (BAN, "RS0030", BAN_ERROR)] {
        let expected = format!(
            "EXPECTED_DIAGNOSTIC {{\"proof\":\"{proof}\",\"diagnostic\":\"{diagnostic}\",\"status\":\"matched\",\"raw_exit\":1}}\n"
        );
        let rejected = format!("COMPILATION_PROOF_FAILED {proof}\n");
        run(
            proof,
            "restore",
            2,
            RESTORE,
            "INFRASTRUCTURE_FAILURE compile-proof restore failed\n",
        );
        run(
            proof,
            "failed",
            2,
            RESTORE,
            "INFRASTRUCTURE_FAILURE compile-proof build failed\n",
        );
        run(proof, "compiled", 1, RESTORE, &rejected);
        run(
            proof,
            "restore diagnostic",
            1,
            &format!("{RESTORE}{error}"),
            &rejected,
        );
        run(
            proof,
            "unexpected success",
            1,
            &format!("{RESTORE}{error}"),
            &rejected,
        );
        run(proof, "empty", 1, RESTORE, &rejected);
        run(
            proof,
            "mixed",
            1,
            &format!("{RESTORE}{error}unexpected: error CS1029: unrelated\n"),
            &rejected,
        );
        run(
            proof,
            "success",
            0,
            &format!("{RESTORE}{error}{error}{expected}"),
            "",
        );
    }
    run(
        CAP,
        "wrong argument",
        1,
        &format!("{RESTORE}MissingCapability.cs(13,27): error CS7036: missing 'metaClearer'\n"),
        "COMPILATION_PROOF_FAILED capability-proof\n",
    );
    put(&host, SOURCE, "call // banned-api-proof\n");
    run(
        BAN,
        "changed",
        1,
        &format!("{RESTORE}{BAN_ERROR}{BAN_ERROR}"),
        "COMPILATION_PROOF_FAILED banned-api-proof\n",
    );
    put(&host, SOURCE, "");
    run(
        BAN,
        "empty markers",
        1,
        &format!("{RESTORE}{BAN_ERROR}{BAN_ERROR}"),
        "COMPILATION_PROOF_FAILED banned-api-proof\n",
    );
    put(&host, CAP_PROJECT, "<Project/>");
    run(
        CAP,
        "missing",
        2,
        "",
        "INFRASTRUCTURE_FAILURE compile-proof: missing registered capability Engine project reference\n",
    );
    put(
        &host,
        CAP_PROJECT,
        &format!("<Project>{reference}{reference}</Project>"),
    );
    run(
        CAP,
        "ambiguous",
        2,
        "",
        "INFRASTRUCTURE_FAILURE compile-proof: ambiguous capability Engine project reference\n",
    );
    for stream in ["stdout", "stderr"] {
        run(BAN, &format!("over-{stream}"), 2, RESTORE, OVERFLOW);
        run(
            BAN,
            &format!("exact-{stream}"),
            1,
            &format!("{RESTORE}{}", "x".repeat(LIMIT)),
            "COMPILATION_PROOF_FAILED banned-api-proof\n",
        );
    }
    put(&host, ENGINE, "");
    run(CAP, "over-engine", 2, RESTORE, OVERFLOW);
    run(
        CAP,
        "over-stderr",
        2,
        &format!("{RESTORE}engine\n"),
        OVERFLOW,
    );
    run(
        CAP,
        "prerequisite",
        2,
        &format!("{RESTORE}engine\n"),
        "INFRASTRUCTURE_FAILURE compile-proof prerequisite build failed\n",
    );
    run(
        CAP,
        "full",
        1,
        &format!("{RESTORE}engine\n"),
        "COMPILATION_PROOF_FAILED capability-proof\n",
    );
    put(&host, BAN_PROJECT, "");
    fs::remove_file(host.join(SOURCE)).unwrap();
    // A check after reading the file would wait for a writer forever.
    let fifo = std::ffi::CString::new(host.join(SOURCE).as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: fifo is a live, NUL-terminated pathname in this test's private tree.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    for (path, code, out, err) in [
        (
            Path::new(""),
            2,
            &b""[..],
            &b"INFRASTRUCTURE_FAILURE compile-proof: No such file or directory (os error 2)\n"[..],
        ),
        (
            bin.as_path(),
            73,
            b"launcher stdout\xff",
            b"launcher stderr\xfe",
        ),
    ] {
        let mut child = Command::new(&cli)
            .args(["compile-proof", BAN])
            .current_dir(&host)
            .env_clear()
            .env("PATH", path)
            .env("BASE", &bin)
            .env("PROOF", BAN)
            .env("CASE", "launcher failure")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("source open blocked before SDK launch");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(code));
        assert_eq!(output.stdout, out);
        assert_eq!(output.stderr, err);
    }
    forwarded(&cli, &bin, &host, &scratch);
    full_project_fifo(&cli, &bin, &host, &scratch);
    // Without the project file this same FIFO is an override copied before launch.
    fs::remove_file(host.join(BAN_PROJECT)).unwrap();
    projected_fifo(&cli, &host, &scratch);
    put(&host, BAN_PROJECT, "");
    fs::remove_file(host.join(SOURCE)).unwrap();
    for path in [Path::new(""), scratch.as_path()] {
        let result = Command::new(&cli)
            .args(["compile-proof", BAN])
            .current_dir(&host)
            .env_clear()
            .env("PATH", path)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert_eq!(result.stdout, b"");
        assert_eq!(
            result.stderr,
            b"INFRASTRUCTURE_FAILURE compile-proof: No such file or directory (os error 2)\n"
        );
    }
    let denied = tmp.path().join("denied");
    put(&denied, "dotnet", "");
    for (dirs, diagnostic) in [
        (
            vec![&denied, &scratch],
            "Permission denied (os error 13)".to_owned(),
        ),
        (
            vec![&denied, &bin],
            format!(
                "Could not find file '{}'.",
                host.canonicalize().unwrap().join(SOURCE).display()
            ),
        ),
    ] {
        let result = Command::new(&cli)
            .args(["compile-proof", BAN])
            .current_dir(&host)
            .env_clear()
            .env("PATH", env::join_paths(dirs).unwrap())
            .env("BASE", &bin)
            .env("PROOF", BAN)
            .env("CASE", "missing source")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert_eq!(
            String::from_utf8(result.stderr).unwrap(),
            format!("INFRASTRUCTURE_FAILURE compile-proof: {diagnostic}\n")
        );
    }
    run(
        BAN,
        "missing source",
        2,
        "",
        &format!(
            "INFRASTRUCTURE_FAILURE compile-proof: Could not find file '{}'.\n",
            host.canonicalize().unwrap().join(SOURCE).display()
        ),
    );
    put(&host, SOURCE, "blank\ncall // banned-api-proof\n");
    let marker = "blank\ncall // banned-api-proof\n";
    for (bom, width, big) in [
        (&[0xfe, 0xff][..], 2, true),
        (&[0xff, 0xfe][..], 2, false),
        (&[0, 0, 0xfe, 0xff][..], 4, true),
        (&[0xff, 0xfe, 0, 0][..], 4, false),
        (&[0xef, 0xbb, 0xbf][..], 1, false),
    ] {
        let mut bytes = bom.to_vec();
        for c in marker.bytes() {
            let mut unit = vec![0; width];
            unit[if big { width - 1 } else { 0 }] = c;
            bytes.extend(unit);
        }
        fs::write(host.join(SOURCE), bytes).unwrap();
        run(
            BAN,
            "success",
            0,
            &format!(
                "{RESTORE}{BAN_ERROR}{BAN_ERROR}EXPECTED_DIAGNOSTIC {{\"proof\":\"{BAN}\",\"diagnostic\":\"RS0030\",\"status\":\"matched\",\"raw_exit\":1}}\n"
            ),
            "",
        );
    }
    put(&host, SOURCE, marker);
    let locked = fs::File::open(host.join(SOURCE)).unwrap();
    locked.lock().unwrap();
    run(
        BAN,
        "locked",
        2,
        "",
        &format!(
            "INFRASTRUCTURE_FAILURE compile-proof: The process cannot access the file '{}' because it is being used by another process.\n",
            host.canonicalize().unwrap().join(SOURCE).display()
        ),
    );
    drop(locked);
    run(
        BAN,
        "redirect",
        2,
        "",
        "INFRASTRUCTURE_FAILURE compile-proof: compiler working directory mismatch\n",
    );
    fs::remove_dir(&host).unwrap();
    fs::rename(host.with_file_name("original"), &host).unwrap();
    run(
        BAN,
        "withdraw SDK",
        2,
        RESTORE,
        &format!(
            "INFRASTRUCTURE_FAILURE compile-proof: An error occurred trying to start process 'dotnet' with working directory '{}'. No such file or directory\n",
            host.canonicalize().unwrap().display()
        ),
    );
    fs::rename(bin.join("withdrawn"), bin.join("dotnet")).unwrap();
    // The host goes away between restore and build. Observe the winner
    // with and without a working-directory executable ahead of PATH.
    fs::create_dir(&fallback).unwrap();
    for dir in [&fallback, &host] {
        fs::copy(env::current_exe().unwrap(), dir.join("dotnet")).unwrap();
    }
    for case in ["fallback local", "fallback path"] {
        run(
            BAN,
            case,
            0,
            &format!(
                "{RESTORE}{BAN_ERROR}{BAN_ERROR}EXPECTED_DIAGNOSTIC {{\"proof\":\"{BAN}\",\"diagnostic\":\"RS0030\",\"status\":\"matched\",\"raw_exit\":1}}\n"
            ),
            "",
        );
        fs::rename(bin.join("withdrawn"), bin.join("dotnet")).unwrap();
        if case == "fallback local" {
            fs::remove_file(host.join("dotnet")).unwrap();
        }
    }
    run(
        BAN,
        "restore",
        2,
        RESTORE,
        "INFRASTRUCTURE_FAILURE compile-proof restore failed\n",
    );
    run(
        BAN,
        "overflow",
        2,
        "",
        "INFRASTRUCTURE_FAILURE compile-proof: process output exceeded 16777216 bytes\n",
    );
}

#[cfg(target_os = "linux")]
fn hand_off(job: process::Child, bin: &str) {
    // The private subreaper in forwarded() takes responsibility for this
    // exact child after the forwarder exits, including after a final exec.
    fs::write(Path::new(bin).join("unjoined.pid"), job.id().to_string()).unwrap();
}

#[cfg(target_os = "linux")]
fn collect_orphan(pid: i32, deadline: Instant, expected: i32) {
    use std::os::unix::process::ExitStatusExt;

    loop {
        let mut status = 0;
        // SAFETY: only the child launched by this case, with writable status.
        let result = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        if result == pid {
            let result = process::ExitStatus::from_raw(status);
            if expected < 0 {
                assert_eq!(result.signal(), Some(-expected));
            } else {
                assert_eq!(result.code(), Some(expected));
            }
            return;
        }
        assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
        assert!(Instant::now() < deadline, "unjoined muxer did not exit");
        std::thread::sleep(Duration::from_millis(1));
    }
}

// The forwarder precedes the muxer. The resolver and proof driver must
// agree on the actual installation even with an empty inventory.
fn forwarded(cli: &Path, bin: &Path, host: &Path, scratch: &Path) {
    let proxy = bin.join("forwarder");
    fs::create_dir(&proxy).unwrap();
    // A forwarder is not the muxer merely because this directory exists.
    fs::create_dir_all(proxy.join("host/fxr")).unwrap();
    fs::copy(env::current_exe().unwrap(), proxy.join("dotnet")).unwrap();
    let opaque = proxy.join("opaque");
    fs::create_dir(&opaque).unwrap();
    fs::copy(env::current_exe().unwrap(), opaque.join("dotnet")).unwrap();
    #[cfg(target_os = "linux")]
    fs::copy(env::current_exe().unwrap(), proxy.join("dispatcher")).unwrap();
    let log = proxy.join("log");
    let run = |case: &str, code: i32, stdout: &[u8], stderr: &[u8], steps: &str| {
        #[cfg(target_os = "linux")]
        if case.contains("unjoined") {
            // SAFETY: adopt the orphan in this single-threaded test driver.
            assert_eq!(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) }, 0);
        }
        fs::write(&log, "").unwrap();
        let path = if case.ends_with(" cwd") {
            env::join_paths([Path::new(""), bin]).unwrap()
        } else if case.starts_with("opaque") || case.contains("waiting") {
            opaque.clone().into_os_string()
        } else {
            proxy.clone().into_os_string()
        };
        let mut child = command_with_signals(cli, None)
            .args(["compile-proof", BAN])
            .current_dir(host)
            .env_clear()
            .env("PATH", path)
            .env("BASE", bin)
            .env("LOG", &log)
            .env("DOTNET_ROLL_FORWARD", "Disable")
            .env("DOTNET_ROLL_FORWARD_ON_NO_CANDIDATE_FX", "1")
            .env("DOTNET_ROLL_FORWARD_TO_PRERELEASE", "0")
            .env("TMPDIR", scratch)
            .env("PROOF", BAN)
            .env("CASE", case)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("forwarded {case} did not finish");
            }
            if case == "waiting cancelled resolver failure tail"
                && bin.join("resolver.ready").exists()
            {
                fs::remove_file(bin.join("resolver.ready")).unwrap();
                // SAFETY: signal only the live test driver, not the resolver.
                assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let result = child.wait_with_output().unwrap();
        #[cfg(target_os = "linux")]
        if case.contains("unjoined") {
            let pid = fs::read_to_string(bin.join("unjoined.pid")).unwrap();
            collect_orphan(
                pid.parse().unwrap(),
                deadline,
                match case {
                    "unjoined stalled" => -libc::SIGKILL,
                    "unjoined failed" | "unjoined nested failed" | "unjoined late failed" => 73,
                    _ => 0,
                },
            );
            // SAFETY: restore ordinary adoption after this private child.
            assert_eq!(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 0) }, 0);
        }
        if code < 0 {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(result.status.signal(), Some(-code), "{case}: {result:?}");
        } else {
            assert_eq!(result.status.code(), Some(code), "{case}: {result:?}");
        }
        assert_eq!(result.stdout, stdout, "{case}");
        assert_eq!(result.stderr, stderr, "{case}");
        if case == "missing interpreter cwd" {
            assert_eq!(
                fs::read_to_string(&log).unwrap(),
                format!("--list-runtimes\n{steps}")
            );
        } else {
            assert_eq!(
                fs::read_to_string(&log).unwrap(),
                format!("proxy\n--list-runtimes\n{steps}")
            );
        }
        assert_eq!(scratch.read_dir().unwrap().count(), 0);
    };
    let unavailable = || {
        run(
            "no framework",
            74,
            b"outer\xffresolver stdout\xff",
            b"proxy\nresolver stderr\xfe",
            "",
        )
    };
    unavailable(); // full project with a FIFO and no writer
    #[cfg(target_os = "linux")]
    run(
        "no framework waiting",
        74,
        b"resolver stdout\xff",
        b"proxy\nresolver stderr\xfe",
        "",
    );
    #[cfg(target_os = "linux")]
    run(
        "no framework merged",
        74,
        b"resolver stdout\xffresolver stderr\xfe",
        b"proxy\n",
        "",
    );
    let unknown = b"proxy\nINFRASTRUCTURE_FAILURE compile-proof: could not verify the forwarded dotnet output and runtime settings\n";
    run("unknown route", 2, b"", unknown, "");
    #[cfg(target_os = "linux")]
    {
        // A trace naming the later PATH candidate must not make the actual
        // project-local launcher direct or cause the FIFO to be opened.
        fs::copy(proxy.join("dotnet"), host.join("dotnet")).unwrap();
        run("unknown route cwd", 2, b"", unknown, "");
    }
    run("no trace", 2, b"", b"proxy\nINFRASTRUCTURE_FAILURE compile-proof: could not identify the launched dotnet installation\n", "");
    let unidentified = b"proxy\nINFRASTRUCTURE_FAILURE compile-proof: could not identify the launched dotnet installation\n";
    #[cfg(target_os = "linux")]
    {
        run(
            "no framework unjoined",
            74,
            b"resolver stdout\xff",
            b"proxy\nresolver stderr\xfe",
            "",
        );
        for case in ["unjoined failed", "unjoined nested failed"] {
            run(
                case,
                2,
                b"out\0\xff",
                &[
                    b"proxy\nerr\xfe".as_slice(),
                    &unidentified[b"proxy\n".len()..],
                ]
                .concat(),
                "",
            );
        }
    }
    for (case, message) in [
        ("opaque child", unidentified.as_slice()),
        ("unknown route stderr", unknown.as_slice()),
        ("opaque stdout", unidentified.as_slice()),
        ("opaque no evidence", unidentified.as_slice()),
    ] {
        let mut diagnostics = b"proxy\nbefore\x00\xffafter\xfe\n".to_vec();
        diagnostics.extend_from_slice(message.strip_prefix(b"proxy\n").unwrap());
        run(case, 2, b"out\xff\x00tail", &diagnostics, "");
    }
    run("unobserved FIFO", 2, b"", unidentified, "");
    run("shifted exec", 2, b"", unidentified, "");
    // No job interval identifies which of two tagged traces owns this copy.
    run(
        "other tagged call",
        2,
        inventory(bin.to_str().unwrap()).as_bytes(),
        unidentified,
        "",
    );
    #[cfg(target_os = "linux")]
    run("waiting shifted", 2, b"", unidentified, "");
    let library_error = b"proxy\nresolver\xfe";
    let list = inventory(bin.to_str().unwrap());
    let resolver = bin.join("native/resolve-framework");
    let saved = resolver.with_extension("saved");
    let start_error = |errno| {
        format!(
            "proxy\nINFRASTRUCTURE_FAILURE compile-proof: {}\n",
            std::io::Error::from_raw_os_error(errno)
        )
    };
    fs::rename(&resolver, &saved).unwrap();
    run(
        "missing source",
        2,
        b"outer\xff",
        start_error(libc::ENOENT).as_bytes(),
        "",
    );
    #[cfg(target_os = "linux")]
    run(
        "stderr to stdout",
        2,
        start_error(libc::ENOENT)
            .strip_prefix("proxy\n")
            .unwrap()
            .as_bytes(),
        b"proxy\n",
        "",
    );
    fs::rename(&saved, &resolver).unwrap();
    run("missing library", 2, b"", library_error, "");
    run(
        "missing library prefix",
        2,
        // Without a stopped exec boundary both identical copies are
        // ambiguous. Neither may be removed from the public stream.
        &[
            b"public\0\xff".as_slice(),
            list.repeat(if cfg!(target_os = "linux") { 1 } else { 2 })
                .as_bytes(),
        ]
        .concat(),
        library_error,
        "",
    );
    run(
        "missing library ambiguous",
        2,
        list.repeat(2).as_bytes(),
        library_error,
        "",
    );
    #[cfg(target_os = "linux")]
    for case in [
        "waiting two requests",
        "waiting parallel requests",
        "waiting then exec",
    ] {
        run(case, 2, b"", unidentified, "--list-runtimes\n");
    }
    #[cfg(target_os = "linux")]
    {
        let list = inventory(bin.to_str().unwrap());
        let middle = [b"left\xff".as_slice(), list.as_bytes(), b"right\0"].concat();
        run(
            "waiting gap",
            2,
            &middle,
            unidentified,
            "--list-runtimes\n--list-runtimes\n",
        );
    }
    #[cfg(target_os = "linux")]
    run("waiting static", 2, b"", unidentified, "");
    #[cfg(target_os = "linux")]
    run("exec static", 2, b"", unknown, "");
    run("truncated", 2, b"", unidentified, "");
    let fifo = host.join(SOURCE).with_extension("fifo");
    fs::rename(host.join(SOURCE), &fifo).unwrap();
    run("unobserved source", 2, b"", unidentified, "");
    #[cfg(target_os = "linux")]
    {
        fs::create_dir_all(bin.join("host/fxr")).unwrap();
        run(
            "missing library untraced",
            2,
            list.as_bytes(),
            library_error,
            "",
        );
        run(
            "waiting parallel untraced",
            2,
            b"",
            unidentified,
            "--list-runtimes\n",
        );
        run(
            "clear environment",
            2,
            b"",
            format!(
                "proxy\nINFRASTRUCTURE_FAILURE compile-proof: Could not find file '{}'.\n",
                host.canonicalize().unwrap().join(SOURCE).display()
            )
            .as_bytes(),
            "",
        );
    }
    let list = inventory(bin.to_str().unwrap());
    #[cfg(target_os = "linux")]
    {
        let missing = format!(
            "INFRASTRUCTURE_FAILURE compile-proof: Could not find file '{}'.\n",
            host.canonicalize().unwrap().join(SOURCE).display()
        );
        run("stderr to stdout", 2, missing.as_bytes(), b"proxy\n", "");
        run(
            "waiting missing",
            2,
            b"",
            format!("proxy\n{missing}").as_bytes(),
            "",
        );
        for case in ["unjoined untraced", "unjoined untraced stderr"] {
            run(
                case,
                2,
                b"before\x00\xff",
                format!("proxy\n{missing}").as_bytes(),
                "",
            );
        }
        run("waiting merged", 2, missing.as_bytes(), b"proxy\n", "");
        // Only the second muxer received this invocation. A separate
        // inventory on the other pipe belongs to the launcher.
        run(
            "waiting split",
            2,
            list.as_bytes(),
            format!("proxy\n{missing}").as_bytes(),
            "--list-runtimes\n",
        );
        run(
            "waiting split untraced",
            2,
            list.as_bytes(),
            format!("proxy\n{missing}").as_bytes(),
            "--list-runtimes\n",
        );
        for case in ["waiting failure tail", "waiting untraced failure tail"] {
            run(
                case,
                37,
                b"before\xffafter\0\xfe",
                format!("proxy\n{missing}").as_bytes(),
                "",
            );
        }
        let surrounding = [b"before\xffafter\0\xfe".as_slice(), list.as_bytes()].concat();
        run(
            "waiting identical tail",
            2,
            &surrounding,
            format!("proxy\n{missing}").as_bytes(),
            "",
        );
        run(
            "waiting stdout to stderr",
            2,
            b"",
            format!("proxy\n{missing}").as_bytes(),
            "",
        );
        for (case, out, err) in [
            (
                "waiting tail",
                b"before\xffafter\0\xfe".as_slice(),
                b"".as_slice(),
            ),
            (
                "waiting merged tail",
                b"".as_slice(),
                b"before\xffafter\0\xfe".as_slice(),
            ),
        ] {
            let mut message = b"proxy\n".to_vec();
            message.extend_from_slice(err);
            message.extend_from_slice(missing.as_bytes());
            run(case, 2, out, &message, "");
        }
        run(
            "stdout to stderr",
            2,
            b"",
            format!("proxy\n{missing}").as_bytes(),
            "",
        );
        run("discard stderr", 2, b"", b"proxy\n", "");
        run(
            "full missing",
            2,
            b"",
            format!("proxy\n{missing}").as_bytes(),
            "",
        );
    }
    #[cfg(target_os = "linux")]
    run(
        "closed missing cwd",
        2,
        list.as_bytes(),
        format!(
            "proxy\nINFRASTRUCTURE_FAILURE compile-proof: Could not find file '{}'.\n",
            host.canonicalize().unwrap().join(SOURCE).display()
        )
        .as_bytes(),
        "",
    );
    #[cfg(target_os = "linux")]
    run(
        "masked missing",
        2,
        list.as_bytes(),
        format!(
            "proxy\nINFRASTRUCTURE_FAILURE compile-proof: Could not find file '{}'.\n",
            host.canonicalize().unwrap().join(SOURCE).display()
        )
        .as_bytes(),
        "",
    );
    run(
        "repeated missing",
        2,
        list.as_bytes(),
        format!(
            "proxy\nINFRASTRUCTURE_FAILURE compile-proof: Could not find file '{}'.\n",
            host.canonicalize().unwrap().join(SOURCE).display()
        )
        .as_bytes(),
        "",
    );
    unavailable(); // missing source
    run(
        "missing source",
        2,
        b"outer\xff",
        format!(
            "proxy\nINFRASTRUCTURE_FAILURE compile-proof: Could not find file '{}'.\n",
            host.canonicalize().unwrap().join(SOURCE).display()
        )
        .as_bytes(),
        "",
    );
    put(host, SOURCE, "blank\ncall // banned-api-proof\n");
    run("unknown route", 2, b"", unknown, "");
    #[cfg(target_os = "linux")]
    {
        run("unjoined late failed", 2, b"", unidentified, "");
        run("unjoined stalled", 41, b"outer\0\xff", b"proxy\n", "");
        // Keep the outer failure and both binary tails even when the
        // native resolver never starts. A second failure must not consume
        // a public copy of the same inventory.
        use std::os::unix::fs::PermissionsExt;
        let check = |case, errno, out: &[u8]| {
            let err = [start_error(errno).as_bytes(), b"tail\0\xfe"].concat();
            run(case, 37, out, &err, "");
        };
        let public = b"before\xffafter\0\xfe";
        fs::rename(&resolver, &saved).unwrap();
        check("waiting resolver failure tail", libc::ENOENT, public);
        let with_list = [b"before\xff".as_slice(), list.as_bytes(), b"after\0\xfe"].concat();
        // No trace and no reference list can establish ownership.
        run(
            "waiting untraced failure tail",
            37,
            &with_list,
            start_error(libc::ENOENT).as_bytes(),
            "",
        );
        fs::rename(&saved, &resolver).unwrap();
        let mode = resolver.metadata().unwrap().permissions();
        fs::set_permissions(&resolver, fs::Permissions::from_mode(0o644)).unwrap();
        check("waiting resolver failure tail", libc::EACCES, public);
        fs::set_permissions(&resolver, mode).unwrap();
        check(
            "waiting second resolver failure tail",
            libc::ENOENT,
            &with_list,
        );
        fs::rename(&saved, &resolver).unwrap();
        run(
            "waiting cancelled resolver failure tail",
            -libc::SIGTERM,
            b"",
            b"",
            "",
        );
        // A late shell failure forwards the real inner observation,
        // including the complete transcript, without a success record.
        let json = format!(
            "{{\"raw_exit\":1,\"transcript\":{:?},\"diagnostics\":{:?},\"source\":{:?}}}",
            format!("{RESTORE}{BAN_ERROR}{BAN_ERROR}"),
            format!("{BAN_ERROR}{BAN_ERROR}"),
            "blank\ncall // banned-api-proof\n"
        );
        let expected = [b"before\xff".as_slice(), json.as_bytes(), b"after\0\xfe"].concat();
        run(
            "waiting failure tail",
            37,
            &expected,
            b"proxy\n",
            "restore\nbuild\n",
        );
        run(
            "waiting untraced failure tail",
            37,
            &expected,
            b"proxy\n",
            "restore\nbuild\n",
        );
        run(
            "waiting redirected failure tail",
            37,
            b"before\xffafter\0\xfe",
            format!("proxy\n{json}").as_bytes(),
            "restore\nbuild\n",
        );
        for case in [
            "waiting incomplete exec",
            "waiting nested",
            "waiting sibling chain",
            "waiting failed chain",
            "unjoined pending exec",
        ] {
            run(case, 2, b"", unidentified, "");
        }
        for case in [
            "waiting",
            "unjoined",
            "waiting chain",
            "waiting script chain",
        ] {
            run(case, 0, format!(
                "{RESTORE}{BAN_ERROR}{BAN_ERROR}EXPECTED_DIAGNOSTIC {{\"proof\":\"{BAN}\",\"diagnostic\":\"RS0030\",\"status\":\"matched\",\"raw_exit\":1}}\n"
            ).as_bytes(), b"", "restore\nbuild\n");
        }
        run("waiting concurrent", 0, format!(
            "{RESTORE}{BAN_ERROR}{BAN_ERROR}EXPECTED_DIAGNOSTIC {{\"proof\":\"{BAN}\",\"diagnostic\":\"RS0030\",\"status\":\"matched\",\"raw_exit\":1}}\n"
        ).as_bytes(), b"", "--list-runtimes\nrestore\nbuild\n");
        run(
            "waiting hidden",
            2,
            b"",
            b"INFRASTRUCTURE_FAILURE compile-proof: EOF while parsing a value at line 1 column 0\n",
            "restore\nbuild\n",
        );
    }
    run(
        "restore",
        2,
        RESTORE.as_bytes(),
        b"proxy\nINFRASTRUCTURE_FAILURE compile-proof restore failed\n",
        "restore\n",
    );
    run("success", 0, format!(
        "{RESTORE}{BAN_ERROR}{BAN_ERROR}EXPECTED_DIAGNOSTIC {{\"proof\":\"{BAN}\",\"diagnostic\":\"RS0030\",\"status\":\"matched\",\"raw_exit\":1}}\n"
    ).as_bytes(), b"", "restore\nbuild\n");
    run(
        "noisy",
        2,
        b"",
        b"INFRASTRUCTURE_FAILURE compile-proof: expected ident at line 1 column 2\n",
        "restore\nbuild\n",
    );
    run(
        "repeated",
        2,
        b"",
        b"INFRASTRUCTURE_FAILURE compile-proof: expected value at line 1 column 1\n",
        "restore\nbuild\n",
    );
    run(
        "repeated restore",
        2,
        format!("{list}{RESTORE}").as_bytes(),
        b"proxy\nINFRASTRUCTURE_FAILURE compile-proof restore failed\n",
        "restore\n",
    );
    #[cfg(target_os = "linux")]
    {
        run("unknown route cwd", 2, b"", unknown, "");
        let denied = b"proxy\nINFRASTRUCTURE_FAILURE output: Access to the path is denied.\n";
        run("closed cwd", 2, list.as_bytes(), denied, "restore\nbuild\n");
        run(
            "closed restore cwd",
            2,
            list.as_bytes(),
            denied,
            "restore\n",
        );
        run(
            "masked cwd",
            2,
            b"",
            b"INFRASTRUCTURE_FAILURE compile-proof: expected value at line 1 column 1\n",
            "restore\nbuild\n",
        );
        fs::remove_file(host.join("dotnet")).unwrap();
        // The executable bit alone cannot establish which image ran.
        use std::os::unix::fs::PermissionsExt;
        let bad = host.join("dotnet");
        fs::write(&bad, "#!/missing/dotnet-interpreter\n").unwrap();
        fs::set_permissions(&bad, fs::Permissions::from_mode(0o700)).unwrap();
        run(
            "missing interpreter cwd",
            0,
            format!(
                "{RESTORE}{BAN_ERROR}{BAN_ERROR}EXPECTED_DIAGNOSTIC {{\"proof\":\"{BAN}\",\"diagnostic\":\"RS0030\",\"status\":\"matched\",\"raw_exit\":1}}\n"
            ).as_bytes(),
            b"",
            "restore\nbuild\n",
        );
        fs::remove_file(bad).unwrap();
        let full = b"proxy\nINFRASTRUCTURE_FAILURE output: No space left on device\n";
        run("full restore", 2, b"", full, "restore\n");
        run("full observation", 2, b"", full, "restore\nbuild\n");
        run(
            "masked",
            2,
            b"",
            b"INFRASTRUCTURE_FAILURE compile-proof: expected value at line 1 column 1\n",
            "restore\nbuild\n",
        );
        run(
            "quiet",
            2,
            b"",
            b"INFRASTRUCTURE_FAILURE compile-proof: EOF while parsing a value at line 1 column 0\n",
            "restore\nbuild\n",
        );
        run(
            "masked restore",
            2,
            list.as_bytes(),
            b"proxy\nINFRASTRUCTURE_FAILURE compile-proof restore failed\n",
            "restore\n",
        );
        run(
            "override",
            0,
            format!(
                "{RESTORE}{BAN_ERROR}{BAN_ERROR}EXPECTED_DIAGNOSTIC {{\"proof\":\"{BAN}\",\"diagnostic\":\"RS0030\",\"status\":\"matched\",\"raw_exit\":1}}\n"
            ).as_bytes(),
            b"",
            "restore\nbuild\n",
        );
    }
    fs::rename(fifo, host.join(SOURCE)).unwrap();
}

fn blocked_delivery(cli: &Path, bin: &Path, host: &Path, scratch: &Path) {
    for ignored in [
        None,
        Some(libc::SIGHUP),
        Some(libc::SIGINT),
        Some(libc::SIGTERM),
    ] {
        check_delivery(cli, bin, host, scratch, ignored);
    }
}

fn command_with_signals(cli: &Path, ignored: Option<i32>) -> Command {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(cli);
    // SAFETY: only async-signal-safe calls run between fork and exec. Alter
    // dispositions solely in this child, independently of the test runner.
    unsafe {
        command.pre_exec(move || {
            for sig in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
                let action = if Some(sig) == ignored {
                    libc::SIG_IGN
                } else {
                    libc::SIG_DFL
                };
                if libc::signal(sig, action) == libc::SIG_ERR {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    command
}

fn check_delivery(cli: &Path, bin: &Path, host: &Path, scratch: &Path, ignored: Option<i32>) {
    use std::os::{fd::AsRawFd, unix::process::ExitStatusExt};
    let mut child = command_with_signals(cli, ignored)
        .args(["compile-proof", BAN])
        .current_dir(host)
        .env_clear()
        .env("PATH", bin)
        .env("TMPDIR", scratch)
        .env("BASE", bin)
        .env("PROOF", BAN)
        .env("CASE", "blocked stdout")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Wait for transcript bytes without consuming any pipe capacity.
    let mut ready = libc::pollfd {
        fd: child.stdout.as_ref().unwrap().as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: ready describes one live descriptor owned by the direct child handle.
    if unsafe { libc::poll(&mut ready, 1, 10_000) } != 1 || ready.revents & libc::POLLIN == 0 {
        let _ = child.kill();
        panic!(
            "missing transcript: {:?}",
            child.wait_with_output().unwrap()
        );
    }
    if let Some(sig) = ignored {
        // SAFETY: this direct child is still unreaped.
        assert_eq!(unsafe { libc::kill(child.id() as i32, sig) }, 0);
        let mut stdout = child.stdout.take().unwrap();
        let drain = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).unwrap();
            bytes
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("delivery did not recover after ignored signal {sig}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        let bytes = drain.join().unwrap();
        assert_eq!(output.status.code(), Some(0), "ignored signal {sig}");
        assert!(output.stderr.is_empty());
        assert!(bytes.starts_with(RESTORE.as_bytes()));
        assert_eq!(
            String::from_utf8(bytes)
                .unwrap()
                .matches("EXPECTED_DIAGNOSTIC ")
                .count(),
            1
        );
        assert_eq!(scratch.read_dir().unwrap().count(), 0);
        return;
    }
    // SAFETY: the child has not been reaped.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    let deadline = Instant::now() + Duration::from_secs(2);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("transcript delivery ignored SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.signal(), Some(libc::SIGTERM));
    assert!(output.stdout.starts_with(RESTORE.as_bytes()));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("EXPECTED_DIAGNOSTIC"));
    assert!(output.stderr.is_empty());
    assert_eq!(scratch.read_dir().unwrap().count(), 0);
}

// Keep the writer open after delivering a partial line, so a blocking
// read cannot complete until the command handles the pending signal.
fn full_project_fifo(cli: &Path, bin: &Path, host: &Path, scratch: &Path) {
    use std::os::unix::{fs::OpenOptionsExt, process::ExitStatusExt};
    for (ignored, signal) in [
        (libc::SIGHUP, libc::SIGTERM),
        (libc::SIGINT, libc::SIGHUP),
        (libc::SIGTERM, libc::SIGINT),
    ] {
        let mut child = command_with_signals(cli, Some(ignored))
            .args(["compile-proof", BAN])
            .current_dir(host)
            .env_clear()
            .env("PATH", bin)
            .env("BASE", bin)
            .env("TMPDIR", scratch)
            .env("PROOF", BAN)
            .env("CASE", "source FIFO")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut writer = loop {
            assert!(child.try_wait().unwrap().is_none());
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("source reader did not open FIFO");
            }
            match fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(host.join(SOURCE))
            {
                Ok(f) => break f,
                Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(e) => panic!("{e}"),
            }
        };
        writer.write_all(b"partial").unwrap();
        // SAFETY: the direct child is unreaped for both signals.
        assert_eq!(unsafe { libc::kill(child.id() as i32, ignored) }, 0);
        std::thread::sleep(Duration::from_millis(100));
        assert!(child.try_wait().unwrap().is_none());
        assert_eq!(unsafe { libc::kill(child.id() as i32, signal) }, 0);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("signal did not interrupt source read");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.signal(), Some(signal));
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
        assert_eq!(scratch.read_dir().unwrap().count(), 0);
    }
}

fn projected_fifo(cli: &Path, host: &Path, scratch: &Path) {
    use std::os::unix::{fs::OpenOptionsExt, process::ExitStatusExt};

    for signal in [Some(libc::SIGTERM), None] {
        let mut child = command_with_signals(cli, None)
            .args(["compile-proof", BAN])
            .current_dir(host)
            .env_clear()
            .env("PATH", "")
            .env("TMPDIR", scratch)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut acted = false;
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("projected FIFO did not settle after {signal:?}");
            }
            if !acted {
                if let Some(sig) = signal {
                    // The previous input is copied before opening SOURCE.
                    if scratch.read_dir().unwrap().any(|entry| {
                        entry
                            .unwrap()
                            .path()
                            .join("tools/Architecture/BannedSymbols.Determinism.txt")
                            .is_file()
                    }) {
                        std::thread::sleep(Duration::from_millis(50));
                        // SAFETY: this direct child has not been reaped.
                        assert_eq!(unsafe { libc::kill(child.id() as i32, sig) }, 0);
                        acted = true;
                    }
                } else {
                    match fs::OpenOptions::new()
                        .write(true)
                        .custom_flags(libc::O_NONBLOCK)
                        .open(host.join(SOURCE))
                    {
                        Ok(_) => acted = true,
                        Err(e) if e.raw_os_error() == Some(libc::ENXIO) => (),
                        Err(e) => panic!("{e}"),
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        assert!(acted, "projection stopped before FIFO: {output:?}");
        assert!(output.stdout.is_empty());
        if let Some(sig) = signal {
            assert_eq!(output.status.signal(), Some(sig));
            assert!(output.stderr.is_empty());
        } else {
            assert_eq!(output.status.code(), Some(2));
            let expected = fs::copy(host, scratch.join("unused")).unwrap_err();
            assert_eq!(
                output.stderr,
                format!("INFRASTRUCTURE_FAILURE compile-proof: {expected}\n").as_bytes()
            );
        }
        assert_eq!(scratch.read_dir().unwrap().count(), 0);
    }
}

fn put(root: &Path, path: &str, text: &str) {
    let p = root.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn launcher_prefix_memory() {
    use trureturing_admission::pipe_route;
    use trureturing_admission::{OutputRoute::*, launch_observed};
    assert!(pipe_route(true, false) == Visible);
    assert!(pipe_route(false, true) == Stderr);
    assert!(pipe_route(false, false) == Redirected);
    assert!(pipe_route(true, true) == Unknown);
    for route in [Visible, Stderr, Redirected, Unwritable, Full, Unknown] {
        assert!(!launch_observed(route, false));
        assert_eq!(launch_observed(route, true), route != Unknown);
        assert!(!trureturing_admission::output_denied(route, false));
        assert_eq!(
            trureturing_admission::output_denied(route, true),
            route == Unwritable
        );
    }
    let inventory = b"Microsoft.NETCore.App 10.0.3 [/sdk/shared/Microsoft.NETCore.App]\n";
    assert_eq!(inventory.len(), 65);
    assert_eq!(
        trureturing_admission::launcher_prefix(inventory, inventory),
        Some(0)
    );
    let prefixed = [b"test\n".as_slice(), inventory].concat();
    assert_eq!(prefixed.len(), 70);
    assert_eq!(
        trureturing_admission::launcher_prefix(&prefixed, inventory),
        Some(5)
    );
    let repeated = [inventory.as_slice(), inventory].concat();
    assert_eq!(
        trureturing_admission::visible_prefix(inventory, inventory, true),
        Some(65)
    );
    assert_eq!(
        trureturing_admission::visible_prefix(inventory, inventory, false),
        Some(0)
    );
    assert_eq!(repeated.len(), 130);
    assert_eq!(
        trureturing_admission::launcher_prefix(&repeated, inventory),
        Some(65)
    );
}

fn inventory(root: &str) -> String {
    format!("Microsoft.NETCore.App 10.0.3 [{root}/shared/Microsoft.NETCore.App]\n")
}

fn inventory_trace(root: &str) -> String {
    format!(
        "Host path: [{root}/dotnet]\nDotnet path: [{root}/]\n\
         Application '--list-runtimes' is not a managed executable.\n\
         Gathering FX locations in [{root}/shared/Microsoft.NETCore.App]\n\
         Found FX version [10.0.3]\n"
    )
}

#[cfg(target_os = "linux")]
fn check_roll_forward(case: &str) {
    let expected = match case {
        "clear environment" => [None, None, None],
        "override" => [Some("LatestPatch"), None, Some("1")],
        _ => return,
    };
    let keys = [
        "DOTNET_ROLL_FORWARD",
        "DOTNET_ROLL_FORWARD_ON_NO_CANDIDATE_FX",
        "DOTNET_ROLL_FORWARD_TO_PRERELEASE",
    ];
    for (key, value) in keys.into_iter().zip(expected) {
        assert_eq!(env::var(key).ok().as_deref(), value, "{case}: {key}");
    }
}

fn probe_args(args: &[String]) -> &[String] {
    if let [flag, tag] = args
        && flag == "--list-runtimes"
    {
        assert!(tag.strip_prefix("proof-").unwrap().parse::<u32>().unwrap() > 0);
        return &args[..1];
    }
    args
}

fn mock_compiler() -> ! {
    #[cfg(target_os = "linux")]
    use std::os::fd::AsFd;
    #[cfg(target_os = "linux")]
    if env::var_os("BASE").is_none() {
        let exe = env::current_exe().unwrap();
        let dir = exe.parent().unwrap();
        assert!(dir.join("host/fxr").is_dir());
        assert!(env::var_os("DOTNET_HOST_TRACEFILE").is_none());
        assert_eq!(
            probe_args(&env::args().skip(1).collect::<Vec<_>>()),
            ["--list-runtimes"]
        );
        print!("{}", inventory(dir.to_str().unwrap()));
        process::exit(0);
    }
    let bin = env::var("BASE").unwrap();
    assert_eq!(
        env::var("ProofEngineAssembly").unwrap(),
        format!("{bin}/managed/StrataLint.Engine.dll")
    );
    assert_eq!(std::io::stdin().read(&mut [0; 1]).unwrap(), 0);
    let case = env::var("CASE").unwrap();
    let cap = env::var("PROOF").unwrap() == CAP;
    let project = if cap { CAP_PROJECT } else { BAN_PROJECT };
    let args: Vec<_> = env::args().skip(1).collect();
    #[cfg(target_os = "linux")]
    if env::current_exe().unwrap().ends_with("dispatcher") {
        let mut target = Command::new(Path::new(&bin).join("dotnet"));
        if case == "waiting sibling chain" {
            process::exit(0);
        }
        target.args(args.strip_prefix(&["relay.sh".into()]).unwrap_or(&args));
        let code = target.status().unwrap().code().unwrap();
        process::exit(if case == "waiting failed chain" {
            73
        } else {
            code
        });
    }
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|arg| arg == "dispatch") {
        // An independent Rust dispatcher may defer or wait for a request.
        let mut next = Command::new(Path::new(&bin).join("dotnet"));
        next.arg("--list-runtimes")
            .arg(env::var_os("REQUEST").unwrap());
        if case == "unjoined nested failed" {
            let status = next.env("CASE", "unjoined failed").status().unwrap();
            process::exit(status.code().unwrap());
        }
        if case == "unjoined pending exec" {
            std::thread::sleep(Duration::from_millis(125));
        }
        if case != "waiting incomplete exec" {
            assert!(next.status().unwrap().success());
        }
        process::exit(0);
    }
    if let Some(log) = env::var_os("LOG") {
        use std::os::unix::process::CommandExt;
        let mut log = fs::OpenOptions::new().append(true).open(log).unwrap();
        if env::current_exe().unwrap().parent().unwrap() != Path::new(&bin) {
            writeln!(log, "proxy").unwrap();
            eprintln!("proxy");
            if case.starts_with("opaque") || case == "unknown route stderr" {
                writeln!(log, "{}", args[0]).unwrap();
                let pid = if case == "unknown route stderr" {
                    process::id()
                } else {
                    1
                };
                let dir = env::var_os("DOTNET_HOST_TRACEFILE").unwrap();
                let mut stdout = std::io::stdout().lock();
                let mut stderr = std::io::stderr().lock();
                stdout.write_all(b"out\xff\x00").unwrap();
                stderr.write_all(b"before\x00\xff").unwrap();
                if case != "opaque no evidence" {
                    fs::write(
                        Path::new(&dir).join(format!("dotnet.{pid}.log")),
                        inventory_trace(&bin),
                    )
                    .unwrap();
                    if case == "opaque stdout" {
                        stdout.write_all(inventory(&bin).as_bytes()).unwrap();
                    } else {
                        stderr.write_all(inventory(&bin).as_bytes()).unwrap();
                    }
                }
                stdout.write_all(b"tail").unwrap();
                stdout.flush().unwrap();
                stderr.write_all(b"after\xfe\n").unwrap();
                process::exit(0);
            }
            if matches!(case.as_str(), "unknown route" | "unknown route cwd") {
                // A claimed root and an exact list, but no target exec.
                writeln!(log, "{}", args[0]).unwrap();
                let dir = env::var_os("DOTNET_HOST_TRACEFILE").unwrap();
                fs::write(
                    Path::new(&dir).join(format!("dotnet.{}.log", process::id())),
                    inventory_trace(&bin),
                )
                .unwrap();
                print!("{}", inventory(&bin));
                process::exit(0);
            }
            let mut target = Command::new(Path::new(&bin).join("dotnet"));
            if matches!(case.as_str(), "shifted exec" | "waiting shifted") {
                target.current_dir(&bin);
            }
            #[cfg(target_os = "linux")]
            if case.ends_with(" chain") {
                target = Command::new(Path::new(&bin).join("forwarder/dispatcher"));
                if case == "waiting script chain" {
                    target.arg("relay.sh");
                }
                if case == "waiting sibling chain" {
                    assert!(target.args(&args).status().unwrap().success());
                    target = Command::new(Path::new(&bin).join("dotnet"));
                }
                if case == "waiting failed chain" {
                    assert_eq!(target.args(&args).status().unwrap().code(), Some(73));
                    process::exit(0);
                }
            }
            if case == "other tagged call" {
                let dir = env::var_os("DOTNET_HOST_TRACEFILE").unwrap();
                fs::write(
                    Path::new(&dir).join("dotnet.1.log"),
                    format!("--- Invoked dotnet [version: 10] main = {{\ndotnet\n--list-runtimes\n{}\n}}\n{}", args[1], inventory_trace(&bin)),
                ).unwrap();
                // The earlier request used a hidden pipe. A complete public
                // inventory from the final exec must still not authorize work.
            }
            if case == "missing library prefix" {
                std::io::stdout().write_all(b"public\0\xff").unwrap();
                std::io::stdout()
                    .write_all(inventory(&bin).as_bytes())
                    .unwrap();
                std::io::stdout().flush().unwrap();
            }
            if matches!(case.as_str(), "waiting static" | "exec static") {
                // An independent inventory command ignores the forwarded request.
                target.arg("--list-runtimes");
            } else {
                target.args(&args);
            }
            #[cfg(target_os = "linux")]
            if case == "clear environment" {
                writeln!(log, "{}", args[0]).unwrap();
                target.env_clear();
            } else if matches!(
                case.as_str(),
                "no framework merged" | "stderr to stdout" | "waiting merged"
            ) {
                target.stderr(Stdio::from(
                    std::io::stdout().as_fd().try_clone_to_owned().unwrap(),
                ));
            } else if matches!(
                case.as_str(),
                "stdout to stderr"
                    | "unjoined untraced stderr"
                    | "waiting stdout to stderr"
                    | "waiting merged tail"
                    | "waiting redirected failure tail"
            ) {
                target.stdout(Stdio::from(
                    std::io::stderr().as_fd().try_clone_to_owned().unwrap(),
                ));
            } else if case == "discard stderr" {
                target.stderr(Stdio::null());
            } else if case.starts_with("full ") {
                target.stdout(
                    fs::OpenOptions::new()
                        .write(true)
                        .open("/dev/full")
                        .unwrap(),
                );
            } else if case.starts_with("closed ") {
                print!("{}", inventory(&bin));
                std::io::stdout().flush().unwrap();
                // SAFETY: close only this double's own stdout before exec.
                unsafe {
                    target.pre_exec(|| {
                        if libc::close(1) < 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        Ok(())
                    });
                }
            } else if case.starts_with("masked") || case == "quiet" {
                if case != "quiet" {
                    print!("{}", inventory(&bin));
                    std::io::stdout().flush().unwrap();
                }
                target.stdout(Stdio::null());
            } else if case == "override" {
                target
                    .env("DOTNET_ROLL_FORWARD", "LatestPatch")
                    .env_remove("DOTNET_ROLL_FORWARD_ON_NO_CANDIDATE_FX")
                    .env("DOTNET_ROLL_FORWARD_TO_PRERELEASE", "1");
            }
            if case.starts_with("repeated") {
                print!("{}", inventory(&bin));
            }
            if case == "noisy" {
                println!("test");
            }
            #[cfg(target_os = "linux")]
            if matches!(
                case.as_str(),
                "waiting incomplete exec" | "waiting nested" | "unjoined pending exec"
            ) {
                let mut dispatch = Command::new(Path::new(&bin).join("dotnet"));
                dispatch
                    .arg("dispatch")
                    .env("REQUEST", &args[1])
                    .env_remove("LOG")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                if case == "waiting incomplete exec" {
                    dispatch.arg(&args[1]);
                }
                if case == "unjoined pending exec" {
                    hand_off(dispatch.spawn().unwrap(), &bin);
                } else {
                    assert!(dispatch.status().unwrap().success());
                }
                panic!("{}", target.exec());
            }
            #[cfg(target_os = "linux")]
            if case.contains("unjoined") {
                if case == "unjoined nested failed" {
                    target = Command::new(Path::new(&bin).join("dotnet"));
                    target.arg("dispatch").env("REQUEST", &args[1]);
                }
                if matches!(case.as_str(), "unjoined late failed" | "unjoined stalled") {
                    target.stdout(Stdio::null()).stderr(Stdio::null());
                }
                if case.contains("untraced") {
                    std::io::stdout().write_all(b"before\x00\xff").unwrap();
                    std::io::stdout().flush().unwrap();
                }
                // The test driver adopts and waits for this child. The
                // launcher's exit 0 says nothing about the target's status.
                hand_off(target.spawn().unwrap(), &bin);
                if case == "unjoined stalled" {
                    std::io::stdout().write_all(b"outer\0\xff").unwrap();
                    process::exit(41);
                }
                process::exit(0);
            }
            if case.contains("waiting") {
                #[cfg(target_os = "linux")]
                if case == "waiting gap" {
                    assert!(target.status().unwrap().success());
                    let mut out = std::io::stdout();
                    out.write_all(b"left\xff").unwrap();
                    out.flush().unwrap();
                    assert!(
                        Command::new(Path::new(&bin).join("dotnet"))
                            .arg("--list-runtimes")
                            .status()
                            .unwrap()
                            .success()
                    );
                    out.write_all(b"right\0").unwrap();
                    out.flush().unwrap();
                }
                #[cfg(target_os = "linux")]
                if case == "waiting then exec" {
                    assert!(
                        Command::new(Path::new(&bin).join("dotnet"))
                            .args(&args)
                            .stdout(Stdio::null())
                            .status()
                            .unwrap()
                            .success()
                    );
                    panic!("{}", target.exec());
                }
                #[cfg(target_os = "linux")]
                if case.starts_with("waiting split") || case == "waiting two requests" {
                    let mut first = Command::new(Path::new(&bin).join("dotnet"));
                    if case == "waiting two requests" {
                        first.args(&args);
                    } else {
                        first.arg("--list-runtimes");
                    }
                    assert!(first.status().unwrap().success());
                    target.stdout(Stdio::from(
                        std::io::stderr().as_fd().try_clone_to_owned().unwrap(),
                    ));
                }
                #[cfg(target_os = "linux")]
                if case == "waiting concurrent" || case.starts_with("waiting parallel") {
                    let mut other = Command::new(Path::new(&bin).join("dotnet"));
                    if case == "waiting concurrent" {
                        other.arg("--list-runtimes").stdout(Stdio::from(
                            std::io::stderr().as_fd().try_clone_to_owned().unwrap(),
                        ));
                    } else {
                        other.args(&args);
                    }
                    let mut helper = other.spawn().unwrap();
                    let status = target.status().unwrap();
                    assert!(helper.wait().unwrap().success());
                    process::exit(status.code().unwrap());
                }
                if case.ends_with(" tail") {
                    let mut pipe: Box<dyn Write> = if case != "waiting merged tail" {
                        Box::new(std::io::stdout())
                    } else {
                        Box::new(std::io::stderr())
                    };
                    pipe.write_all(b"before\xff").unwrap();
                    if case == "waiting second resolver failure tail" {
                        pipe.write_all(inventory(&bin).as_bytes()).unwrap();
                    }
                    pipe.flush().unwrap();
                    let status = target.status().unwrap();
                    if case.ends_with(" resolver failure tail") {
                        std::io::stderr().write_all(b"tail\0\xfe").unwrap();
                    }
                    pipe.write_all(b"after\0\xfe").unwrap();
                    if case == "waiting identical tail" {
                        pipe.write_all(inventory(&bin).as_bytes()).unwrap();
                    }
                    pipe.flush().unwrap();
                    if case.ends_with(" failure tail") && status.success() {
                        process::exit(37);
                    }
                    process::exit(status.code().unwrap());
                }
                if case == "waiting hidden" {
                    target.stdout(Stdio::null());
                }
                process::exit(target.status().unwrap().code().unwrap());
            }
            if case == "no framework" || case == "missing source" {
                std::io::stdout().write_all(b"outer\xff").unwrap();
                std::io::stdout().flush().unwrap();
            }
            panic!("{}", target.exec());
        }
        log.write_all(format!("{}\n", args[0]).as_bytes()).unwrap();
    }
    if probe_args(&args) == ["--list-runtimes"] {
        // The Darwin sampler needs a live target. Keep the double alive
        // across a poll interval, still within the five-second test bound.
        #[cfg(target_os = "macos")]
        if env::var_os("LOG").is_some() {
            std::thread::sleep(Duration::from_millis(50));
        }
        if case == "no trace" {
            process::exit(0);
        }
        if case == "launcher failure" {
            std::io::stdout().write_all(b"launcher stdout\xff").unwrap();
            std::io::stderr().write_all(b"launcher stderr\xfe").unwrap();
            process::exit(73)
        }
        let dir = env::var_os("DOTNET_HOST_TRACEFILE").unwrap();
        #[cfg(target_os = "linux")]
        if case == "unjoined stalled" {
            std::thread::sleep(Duration::from_secs(8));
            process::exit(73);
        }
        #[cfg(target_os = "linux")]
        if case == "unjoined late failed"
            || (case == "unjoined pending exec" && env::var_os("LOG").is_none())
        {
            // As in .NET, a directory selects a per-process log. A missing
            // path is a file destination. Check scratch after the last writer.
            if case == "unjoined late failed" {
                std::thread::sleep(Duration::from_millis(125));
            }
            let path = Path::new(&dir);
            let log = if path.is_dir() {
                path.join(format!("dotnet.{}.log", process::id()))
            } else {
                path.to_owned()
            };
            if let Err(e) = fs::write(log, inventory_trace(&bin)) {
                assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
            }
            process::exit(if case == "unjoined late failed" {
                73
            } else {
                0
            });
        }
        let pid = if case.starts_with("unobserved") {
            0
        } else {
            process::id()
        };
        if !matches!(
            case.as_str(),
            "waiting untraced failure tail"
                | "waiting parallel untraced"
                | "missing library untraced"
        ) && !case.starts_with("unjoined untraced")
            && !(case == "waiting split untraced" && args.len() == 2)
        {
            fs::write(
                Path::new(&dir).join(format!("dotnet.{pid}.log")),
                inventory_trace(&bin),
            )
            .unwrap();
        }
        if case.starts_with("full ") {
            // The real muxer returns success even if its inventory write
            // fails. Assert the device error before the CLI handles output.
            let error = std::io::stdout()
                .write_all(inventory(&bin).as_bytes())
                .unwrap_err();
            assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
        } else if !case.starts_with("no framework") && case != "truncated" {
            print!("{}", inventory(&bin));
        }
        if case == "missing library ambiguous" {
            print!("{}", inventory(&bin));
        }
        if case == "unjoined failed" {
            std::io::stdout().write_all(b"out\0\xff").unwrap();
            std::io::stderr().write_all(b"err\xfe").unwrap();
            process::exit(73);
        }
        if case == "redirect" {
            let root = env::current_dir().unwrap();
            fs::rename(&root, root.with_file_name("original")).unwrap();
            fs::create_dir(&root).unwrap();
        }
        process::exit(0)
    }
    #[cfg(target_os = "linux")]
    check_roll_forward(&case);
    let error = if cap { CAP_ERROR } else { BAN_ERROR };
    if args == ["restore", project, "--locked-mode", "-nr:false"] {
        if cap && !Path::new(ENGINE).is_file() {
            let body = fs::read_to_string(CAP_PROJECT).unwrap();
            assert!(body.contains("<HintPath>$(ProofEngineAssembly)</HintPath>"));
            assert!(!body.contains("ProjectReference"));
            assert_eq!(
                fs::read_to_string("tools/tests/CompileFailProof/packages.lock.json").unwrap(),
                "tools/tests/BannedApiCompileFailProof/packages.lock.json"
            );
        }
        if case == "overflow" {
            std::io::stderr()
                .write_all(&vec![b'x'; 16 * 1024 * 1024 + 1])
                .unwrap();
        }
        if case == "withdraw SDK" || case.starts_with("fallback") {
            assert_eq!(env::current_exe().unwrap(), Path::new(&bin).join("dotnet"));
            fs::rename(
                Path::new(&bin).join("dotnet"),
                Path::new(&bin).join("withdrawn"),
            )
            .unwrap();
        }
        println!("out");
        eprintln!("err");
        if case == "restore diagnostic" {
            eprint!("{error}");
        }
        process::exit(i32::from(matches!(
            case.as_str(),
            "restore"
                | "repeated restore"
                | "masked restore"
                | "closed restore cwd"
                | "full restore"
        )));
    }
    if args
        == [
            "build",
            ENGINE,
            "--no-restore",
            "--configuration",
            "Release",
            "-nr:false",
        ]
    {
        assert!(cap && Path::new(ENGINE).is_file());
        if case == "over-engine" {
            std::io::stdout().write_all(&vec![b'x'; LIMIT + 1]).unwrap();
        }
        println!("engine");
        process::exit(i32::from(case == "prerequisite"));
    }
    assert_eq!(
        args,
        [
            "build",
            project,
            "--no-restore",
            "--no-dependencies",
            "--configuration",
            "Release",
            "-nr:false"
        ]
    );
    if case == "fallback local" {
        assert_eq!(
            env::current_exe().unwrap(),
            env::current_dir().unwrap().join("dotnet")
        );
    } else if case == "fallback path" {
        assert_eq!(
            env::current_exe().unwrap(),
            Path::new(&bin).join("fallback/dotnet")
        );
    }
    if case.starts_with("over-") || case.starts_with("exact-") {
        let mut pipe: Box<dyn Write> = if case.ends_with("stdout") {
            Box::new(std::io::stdout())
        } else {
            Box::new(std::io::stderr())
        };
        pipe.write_all(&vec![b'x'; LIMIT + usize::from(case.starts_with("over-"))])
            .unwrap();
        process::exit(0);
    }
    if case == "blocked stdout" {
        std::io::stdout()
            .write_all(&vec![b'\n'; 2 * 1024 * 1024])
            .unwrap();
    }
    match case.as_str() {
        "compiled" => process::exit(0),
        "failed" => process::exit(2),
        "empty" | "full" | "restore diagnostic" => process::exit(1),
        "unexpected success" => {
            print!("{error}");
            process::exit(0);
        }
        "wrong argument" => {
            print!("{}", error.replace("metaClear", "metaClearer"));
            process::exit(1);
        }
        _ => {}
    }
    print!("{error}");
    if case == "mixed" {
        eprintln!("unexpected: error CS1029: unrelated");
    } else {
        eprint!("{error}");
    }
    process::exit(1)
}
