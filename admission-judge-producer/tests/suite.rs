use super::*;
use std::{
    fs,
    os::unix::process::ExitStatusExt,
    process::{Command, ExitStatus, Output},
};

fn output(code: i32, stdout: &[u8], stderr: &[u8]) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: stdout.to_vec(),
        stderr: stderr.to_vec(),
    }
}

fn variable<'a>(cmd: &'a Command, name: &str) -> Option<&'a OsStr> {
    cmd.get_envs()
        .find(|(key, _)| *key == name)
        .and_then(|(_, v)| v)
}

fn invoke(mut mock: impl FnMut(usize, &mut Command) -> io::Result<Output>) -> (u8, String, usize) {
    let repo = tempfile::tempdir().unwrap();
    let mut calls = 0;
    let args = [
        "judge-producer".into(),
        "--repository".into(),
        repo.path().to_owned().into_os_string(),
    ];
    let mut log = Vec::new();
    let code = run(
        args,
        &mut |command| {
            calls += 1;
            mock(calls, command)
        },
        &mut log,
    );
    (code, String::from_utf8(log).unwrap(), calls)
}

fn good(n: usize, cmd: &mut Command) -> io::Result<Output> {
    assert_eq!(cmd.get_program(), "bash");
    let args: Vec<_> = cmd.get_args().map(Path::new).collect();
    assert_eq!(
        args[0],
        cmd.get_current_dir()
            .unwrap()
            .join("tools/scripts/workflow/judge-lean-producer.sh")
    );
    assert_eq!(args.len(), if n == 3 { 1 } else { 2 });
    if n == 3 {
        return Ok(output(2, b"ignored", b"ignored"));
    }
    if n == 1 {
        assert!(!args[1].exists());
        assert_eq!(args[1].file_name().unwrap(), "absent bundle");
        return Ok(output(
            0,
            b"",
            b"JUDGE_LEAN_PRODUCER fallback reason=bundle-absent\n",
        ));
    }
    let dir = args[1];
    assert_eq!(dir.file_name().unwrap(), "judge output");
    let root = dir.parent().unwrap();
    let log = root.join("dotnet-arguments");
    assert_eq!(variable(cmd, "PROBE_ARGUMENTS").unwrap(), log);
    assert_eq!(
        env::split_paths(variable(cmd, "PATH").unwrap())
            .next()
            .unwrap(),
        root
    );
    assert_eq!(fs::read_link(root.join("dotnet"))?, env::current_exe()?);
    let mode = match n {
        2 => "diagnostic",
        7 => "nonrunnable",
        _ => "runnable",
    };
    assert_eq!(
        variable(cmd, "TRURETURING_JUDGE_PRODUCER_DOUBLE").unwrap(),
        mode
    );
    for (index, suffix) in ["dll", "deps.json", "runtimeconfig.json"]
        .iter()
        .enumerate()
    {
        let path = dir.join(format!("StrataLint.Lean.{suffix}"));
        if n == 4 + index {
            assert!(!path.exists())
        } else {
            assert_eq!(fs::read(path)?, b"fixture")
        }
    }
    let line = format!("{}/StrataLint.Lean.dll\n", dir.canonicalize()?.display());
    match n {
        2 => Ok(output(
            0,
            b"",
            b"prefix JUDGE_LEAN_PRODUCER fallback reason=bundle-not-runnable suffix",
        )),
        4..=7 => Ok(output(
            0,
            b"",
            b"prefix JUDGE_LEAN_PRODUCER fallback suffix",
        )),
        8 => {
            fs::write(log, line)?;
            Ok(output(0, b"ignored", b""))
        }
        9 => Ok(output(0, line.as_bytes(), b"ignored")),
        _ => panic!("unexpected call {n}"),
    }
}

#[test]
fn discovery_and_all_nine_invocations_preserve_the_pinned_assertions() {
    let (code, log, n) = invoke(good);
    assert_eq!(code, 0, "{log}");
    assert_eq!(n, 9);
    let cases: Vec<_> = log
        .lines()
        .filter_map(|s| {
            s.split_once(" (judge_producer_contract.JudgeProducerContracts.")
                .map(|p| p.0)
        })
        .collect();
    assert_eq!(
        cases,
        [
            "test_absent_bundle_directory_reports_fallback_and_exits_zero",
            "test_exit_two_without_exact_diagnostic_keeps_fallback",
            "test_invalid_selector_invocation_has_distinct_input_failure",
            "test_missing_or_nonrunnable_bundle_keeps_the_standalone_fallback",
            "test_probe_invokes_only_the_exact_producer_dll",
            "test_runnable_cached_or_newly_built_bundle_supplies_absolute_producer",
        ]
    );
    assert!(log.contains("Ran 6 tests in ") && log.ends_with("\nOK\n"));
}

#[test]
fn every_wrong_status_is_one_failure_and_the_suite_continues() {
    for step in 1..=9 {
        let (code, log, n) = invoke(|i, cmd| {
            if i == step {
                Ok(output(23, b"wrong stdout", b"bad status"))
            } else {
                good(i, cmd)
            }
        });
        assert_eq!((code, n), (1, 9), "{step}: {log}");
        assert!(log.contains("23") && log.contains("bad status"));
        assert!(log.ends_with("FAILED (failures=1)\n"));
    }
}

#[test]
fn missing_argument_log_is_an_error_only_after_success() {
    for exit in [0, 9] {
        let (code, log, count) = invoke(|i, c| {
            if i == 8 {
                Ok(output(exit, b"", b""))
            } else {
                good(i, c)
            }
        });
        assert_eq!((code, count), (1, 9));
        assert_eq!(log.contains("FileNotFoundError"), exit == 0);
        assert_eq!(log.contains("dotnet-arguments"), exit == 0);
        assert!(log.ends_with(if exit == 0 {
            "FAILED (errors=1)\n"
        } else {
            "FAILED (failures=1)\n"
        }));
    }
}

#[test]
fn argument_log_is_split_into_lines_without_dropping_blank_arguments() {
    for tail in [
        "",
        "\n",
        "\r\n",
        "\r",
        "\x0b",
        "\u{2028}",
        "\n\n",
        "\nextra",
        "\x0bother",
        " ",
    ] {
        let (code, log, n) = invoke(|i, c| {
            let result = good(i, c)?;
            if i == 8 {
                let file = Path::new(variable(c, "PROBE_ARGUMENTS").unwrap());
                let mut text = fs::read_to_string(file)?;
                assert_eq!(text.pop(), Some('\n'));
                text.push_str(tail);
                fs::write(file, text)?;
            }
            Ok(result)
        });
        let invalid = matches!(tail, "\n\n" | "\nextra" | "\x0bother" | " ");
        assert_eq!((code, n), (u8::from(invalid), 9), "{tail:?}: {log}");
        assert_eq!(log.contains("Lists differ:"), invalid);
    }
}

#[test]
fn fallback_subtests_keep_separate_diagnostics_and_private_roots() {
    let mut dirs = Vec::new();
    let (code, log, n) = invoke(|i, c| {
        let mut result = good(i, c)?;
        if (4..=7).contains(&i) {
            assert!(dirs.iter().all(|d: &PathBuf| d.exists()));
            let root = PathBuf::from(variable(c, "PROBE_ARGUMENTS").unwrap())
                .parent()
                .unwrap()
                .to_owned();
            assert!(!dirs.contains(&root));
            dirs.push(root);
            result.stderr.clear();
        }
        Ok(result)
    });
    assert_eq!((code, n, dirs.len()), (1, 9, 4));
    assert!(dirs.iter().all(|d| !d.exists()));
    assert!(log.ends_with("FAILED (failures=4)\n"));
    for label in [
        "missing='dll'",
        "missing='deps.json'",
        "missing='runtimeconfig.json'",
        "missing=None, runnable=False",
    ] {
        assert!(log.contains(label), "{log}");
    }
}

#[test]
fn rejects_near_misses_and_tests_stdout_before_the_fallback_diagnostic() {
    for i in [1, 2, 4, 5, 6, 7, 9] {
        let (status, log, n) = invoke(|j, c| {
            let mut result = good(j, c)?;
            if i == j {
                result.stdout.push(b' ');
                result.stderr.clear();
            }
            Ok(result)
        });
        assert_eq!((status, n), (1, 9));
        assert!(log.contains(" != ") && !log.contains("not found in"));
        assert!(log.ends_with("FAILED (failures=1)\n"));
    }
    for (i, msg) in [
        (1, "JUDGE_LEAN_PRODUCER fallback reason=bundle-absent"),
        (1, "JUDGE_LEAN_PRODUCER fallback reason=bundle-absent\nmore"),
        (2, "JUDGE_LEAN_PRODUCER fallback reason=bundle-absent"),
        (4, "JUDGE_LEAN_PRODUCER fallbac"),
    ] {
        let (status, log, n) = invoke(|j, c| {
            if i == j {
                Ok(output(0, b"", msg.as_bytes()))
            } else {
                good(j, c)
            }
        });
        assert_eq!((status, n), (1, 9), "{log}");
        assert!(log.contains(&msg.replace('\n', "\\n")));
    }
}

#[test]
fn normalizes_both_streams_and_rejects_invalid_text_even_on_ignored_output() {
    let (code, log, _) = invoke(|i, c| {
        let mut r = good(i, c)?;
        if i == 1 {
            r.stderr.pop();
            r.stderr.extend(b"\r\n");
        }
        if i == 9 {
            r.stdout.pop();
            r.stdout.push(b'\r');
        }
        Ok(r)
    });
    assert_eq!(code, 0, "{log}");
    let (code, log, n) = invoke(|i, c| {
        let mut r = good(i, c)?;
        match i {
            3 => r.stdout.push(0xff),
            4 => r.stdout.push(b'!'),
            8 => fs::write(variable(c, "PROBE_ARGUMENTS").unwrap(), [0xed, 0xa0])?,
            9 => r.stderr.push(0xc2),
            _ => {}
        }
        Ok(r)
    });
    assert_eq!((code, n), (1, 9));
    assert_eq!(log.matches("UnicodeDecodeError").count(), 3);
    assert!(log.ends_with("FAILED (failures=1, errors=3)\n"));
    assert!(log.find("ERROR: ").unwrap() < log.find("FAIL: ").unwrap());
}

#[test]
fn process_error_and_signal_are_distinct_and_neither_stops_later_cases() {
    let (code, log, n) = invoke(|i, c| {
        if i == 2 {
            return Err(io::Error::from_raw_os_error(libc::ENOEXEC));
        }
        let mut r = good(i, c)?;
        if i == 3 {
            r.status = ExitStatus::from_raw(libc::SIGTERM);
        }
        Ok(r)
    });
    assert_eq!((code, n), (1, 9));
    assert!(log.contains("OSError: [Errno 8]") && log.contains("'bash'"));
    assert!(log.contains("2 != -15"));
    assert!(log.ends_with("FAILED (failures=1, errors=1)\n"));
}

#[test]
fn invalid_invocations_and_missing_repositories_do_not_dispatch() {
    for (args, expected, diagnostic) in [
        (vec!["judge-producer"], 2, "required: --repository"),
        (
            vec![
                "judge-producer",
                "--repository",
                "--case",
                "--repository",
                ".",
            ],
            2,
            "expected one argument",
        ),
        (
            vec!["judge-producer", "--repo", "--=x y", "--repository", "."],
            2,
            "expected one argument",
        ),
        (
            vec![
                "judge-producer",
                "--repo",
                "-h=two words",
                "--repository",
                ".",
            ],
            2,
            "expected one argument",
        ),
        (
            vec![
                "judge-producer",
                "--repository",
                ".",
                "--case",
                "test_invalid",
            ],
            2,
            "requires a named",
        ),
        (
            vec!["judge-producer", "--repository", ".", "--fixture=x"],
            2,
            "--fixture is required",
        ),
        (
            vec!["judge-producer", "--repository", ".", "--bogus"],
            2,
            "unrecognized arguments",
        ),
        (
            vec!["judge-producer", "--repository", "Cargo.toml"],
            1,
            "NotADirectoryError",
        ),
        (
            vec![
                "judge-producer",
                "--repository",
                "Cargo.toml-does-not-exist",
            ],
            1,
            "FileNotFoundError",
        ),
    ] {
        let mut log = Vec::new();
        let result = run(
            args.into_iter().map(OsString::from),
            &mut |_| panic!("dispatched"),
            &mut log,
        );
        assert_eq!(result, expected);
        assert!(String::from_utf8(log).unwrap().contains(diagnostic));
    }
}

#[test]
fn report_failures_prevent_further_dispatch_and_release_current_directories() {
    struct Sink(usize);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if self.0 == 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0 = self.0.checked_sub(1).ok_or(io::ErrorKind::BrokenPipe)?;
            Ok(())
        }
    }
    for (budget, count) in [(0, 0), (1, 1), (7, 4), (12, 9)] {
        let mut calls = 0;
        let mut dirs = vec![];
        let rc = run(
            ["judge-producer", "--repo=.", "--case="].map(OsString::from),
            &mut |cmd| {
                calls += 1;
                if let Some(record) = variable(cmd, "PROBE_ARGUMENTS") {
                    dirs.push(PathBuf::from(record).parent().unwrap().to_owned());
                }
                if calls == 4 && budget == 7 {
                    return Ok(output(1, b"", b""));
                }
                good(calls, cmd)
            },
            &mut Sink(budget),
        );
        assert_eq!((rc, calls), (120, count));
        assert!(dirs.iter().all(|dir| !dir.exists()));
    }
}

#[test]
fn real_closed_report_pipe_returns_120_before_launch() {
    let (reader, mut writer) = io::pipe().unwrap();
    drop(reader);
    let code = run(
        ["judge-producer", "--repository", "."].map(OsString::from),
        &mut |_| panic!("dispatched"),
        &mut writer,
    );
    assert_eq!(code, 120);
}

#[test]
fn read_only_children_are_removed_without_following_a_link_to_another_tree() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let outside = tempfile::tempdir().unwrap();
    let untouched = outside.path().join("untouched");
    fs::write(&untouched, b"test").unwrap();
    let mut roots = vec![];
    let (code, log, n) = invoke(|i, c| {
        let r = good(i, c)?;
        if let Some(record) = variable(c, "PROBE_ARGUMENTS") {
            let root = Path::new(record).parent().unwrap();
            roots.push(root.to_owned());
            let nested = root.join("nested");
            fs::create_dir(&nested)?;
            symlink(outside.path(), nested.join("external"))?;
            fs::write(nested.join("orphan"), b"test")?;
            fs::set_permissions(nested, fs::Permissions::from_mode(0o555))?;
        }
        Ok(r)
    });
    assert_eq!((code, n), (0, 9), "{log}");
    assert!(roots.iter().all(|d| !d.exists()));
    assert_eq!(fs::read(untouched).unwrap(), b"test");
}

#[test]
fn double_records_all_arguments_and_distinguishes_status_from_the_diagnostic() {
    for (args, record) in [
        (vec![], "\n"),
        (vec![""], "\n"),
        (
            vec!["judge output/test.dll", "", "more"],
            "judge output/test.dll\n\nmore\n",
        ),
    ] {
        let mut bytes = Vec::new();
        fixture::arguments(args.into_iter().map(OsString::from), &mut bytes).unwrap();
        assert_eq!(bytes, record.as_bytes());
    }
    assert_eq!(
        fixture::response("runnable".as_ref()),
        (
            "LEAN_PRODUCER_FAILED expected lean-utility-input, ensure-cache, with-cache-reader or with-cache-writer",
            2
        )
    );
    assert_eq!(
        fixture::response("diagnostic".as_ref()),
        ("host failure", 2)
    );
    assert_eq!(
        fixture::response("nonrunnable".as_ref()),
        ("host failure", 1)
    );
}

#[test]
fn a_missing_bundle_after_the_probe_does_not_add_an_assertion() {
    let (code, log, n) = invoke(|i, command| {
        let result = good(i, command)?;
        if i >= 8 {
            fs::remove_dir_all(command.get_args().nth(1).unwrap())?;
        }
        Ok(result)
    });
    assert_eq!((code, n), (0, 9), "{log}");
}

#[test]
fn restored_probe_only_needs_the_last_argument_record() {
    for extra in [true, false] {
        let (code, log, n) = invoke(|i, c| {
            if i == 8 {
                fs::write(variable(c, "PROBE_ARGUMENTS").unwrap(), b"previous call\n")?;
            }
            let result = good(i, c)?;
            if i == 8 && extra {
                let path = variable(c, "PROBE_ARGUMENTS").unwrap();
                let mut file = fs::OpenOptions::new().append(true).open(path)?;
                file.write_all(b"extra\n")?;
            }
            Ok(result)
        });
        assert_eq!((code, n), (u8::from(extra), 9), "{log}");
    }
}

#[test]
fn fallback_instead_of_reuse_fails_only_the_absolute_path_check() {
    let (code, log, n) = invoke(|i, c| {
        let mut result = good(i, c)?;
        if i >= 8 {
            result.stdout.clear();
            result.stderr = b"JUDGE_LEAN_PRODUCER fallback reason=bundle-not-runnable\n".to_vec();
        }
        Ok(result)
    });
    assert_eq!((code, n), (1, 9));
    assert!(log.contains("FAIL: test_runnable_cached_or_newly_built_bundle"));
    assert!(log.ends_with("FAILED (failures=1)\n"));
}

#[test]
fn empty_case_keeps_the_full_suite_and_accepts_an_abbreviated_repository() {
    let mut n = 0;
    let mut log = Vec::new();
    let code = run(
        ["judge-producer", "--repo=.", "--case="].map(OsString::from),
        &mut |cmd| {
            n += 1;
            good(n, cmd)
        },
        &mut log,
    );
    assert_eq!((code, n), (0, 9), "{}", String::from_utf8_lossy(&log));
}
