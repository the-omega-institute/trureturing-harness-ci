//! Rust observations at the process and subject boundaries. Never execute the
//! caller, the supplied Python modules, tracing tools or privilege helpers here.
use super::*;
use serde_json::json;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};

fn result(status: i32, out: &[u8], err: &[u8]) -> Output {
    Output {
        status: ExitStatus::from_raw(status << 8),
        stdout: out.into(),
        stderr: err.into(),
    }
}

#[test]
fn names_are_distinct_and_in_discovery_order() {
    assert_eq!(NAMED.len(), 13);
    assert!(NAMED.windows(2).all(|pair| pair[0].0 < pair[1].0));
    for (index, (name, case)) in NAMED.iter().enumerate() {
        assert!(name.starts_with("test_"));
        assert!(!NAMED[..index].iter().any(|(_, prior)| prior == case));
    }
}

#[test]
fn missing_option_values_stop_before_dispatch() {
    for key in ["--case", "--repository"] {
        for wrong in ["--repository", "-h=two words", "--=x y"] {
            let mut out = vec![];
            let args = [
                "runner-diagnostics",
                key,
                wrong,
                "--repository",
                "no-such-dir",
                "--case",
                NAMED[0].0,
            ];
            assert_eq!(run(args.map(OsString::from), &mut out), 2);
            assert!(
                String::from_utf8(out)
                    .unwrap()
                    .contains(&format!("{key}: expected one argument"))
            );
        }
    }
    assert!(is_value(OsStr::new("-two words")));
}

#[test]
fn cases_cannot_select_another_suite() {
    for args in [
        vec!["build-work", "--repository", "."],
        vec!["runner-diagnostics", "--fixture=."],
        vec!["runner-diagnostics", "--repository=.", "--case=no"],
    ] {
        assert_eq!(run(args.into_iter().map(OsString::from), &mut vec![]), 2);
    }
}

#[test]
fn skip_boundaries_do_not_hide_a_missing_linux_capability() {
    for (_, case) in NAMED {
        assert_eq!(
            fixture::skip(case, false, false).is_some(),
            matches!(case, Case::Signal | Case::Sudo)
        );
        assert_eq!(
            fixture::skip(case, true, true).is_some(),
            case == Case::Sudo
        );
        assert!(fixture::skip(case, true, false).is_none());
    }
}

#[test]
fn disabled_exec_requires_pid_literals_status_and_silence() {
    let line = br#"[81, ["literal space", "$(literal)"]]"#;
    for code in [0, 7] {
        let good = result(code, line, b"");
        assert!(fixture::verify_wrapper(81, code, false, &good).is_ok());
        assert!(fixture::verify_wrapper(82, code, false, &good).is_err());
        assert!(fixture::verify_wrapper(81, 7 - code, false, &good).is_err());
        assert!(fixture::verify_wrapper(81, code, false, &result(code, line, b"warning")).is_err());
    }
    for args in [
        json!(["literal", "space", "$(literal)"]),
        json!(["literal space", ""]),
        json!(["literal space", "$(literal)", ""]),
    ] {
        assert!(
            fixture::verify_wrapper(
                81,
                0,
                false,
                &result(0, &serde_json::to_vec(&json!([81, args])).unwrap(), b"")
            )
            .is_err()
        );
    }
}

#[test]
fn disabled_exec_compares_json_numbers_without_coercing_strings() {
    let check = |pid, token: &str| {
        let line = format!(r#"[{token}, ["literal space", "$(literal)"]]"#);
        fixture::verify_wrapper(pid, 7, false, &result(7, line.as_bytes(), b"")).is_ok()
    };
    for token in ["123", "123.0", "1.23e2", "123.000000000000001"] {
        assert!(check(123, token), "{token}");
    }
    for token in [
        "123.00000000000001",
        "123.25",
        "9007199254740993",
        "18446744073709551615",
        "true",
        "null",
        r#""123""#,
    ] {
        assert!(!check(123, token), "{token}");
    }
    assert!(check(1, "true"));
    assert!(check(0, "false"));
    assert!(check(0, "-0.0"));
    assert!(!check(0, "-0.5"));
    assert!(check(u32::MAX, "4294967295.0"));
    assert!(!check(u32::MAX, "4294967296.0"));
    assert!(!check(u32::MAX, "18446744073709551615"));
}

#[test]
fn first_status_failure_precedes_invalid_record() {
    let out = result(2, b"RUNNER_DIAGNOSTICS {", b"");
    assert!(matches!(
        fixture::verify_wrapper(10, 7, true, &out),
        Err(fixture::Problem::Fail(_))
    ));
    assert!(matches!(
        fixture::verify_wrapper(10, 2, true, &out),
        Err(fixture::Problem::Error(_))
    ));
}

#[test]
fn enabled_accepts_any_record_but_no_traceback() {
    let lines = b"application\nRUNNER_DIAGNOSTICS {\"kind\":\"unavailable\"}\n";
    assert!(fixture::verify_wrapper(1, 7, true, &result(7, lines, b"warning")).is_ok());
    for out in [
        result(7, lines, b"Traceback"),
        result(0, lines, b""),
        result(7, b" RUNNER_DIAGNOSTICS {}", b""),
    ] {
        assert!(fixture::verify_wrapper(1, 7, true, &out).is_err());
    }
}

#[test]
fn record_boundaries_and_malformed_payloads() {
    assert_eq!(
        fixture::records(b"RUNNER_DIAGNOSTICS {}\r\nnoise\nRUNNER_DIAGNOSTICS null").unwrap(),
        vec![json!({}), json!(null)]
    );
    assert!(fixture::records(b"RUNNER_DIAGNOSTICS {}\nRUNNER_DIAGNOSTICS {").is_err());
    assert!(fixture::records(b"\xff").is_err());
}

#[test]
fn dispatch_requires_exact_source_and_literal_opt_in() {
    for setting in ["false", "true", "1", "True"] {
        let literal = policy::exact(setting.as_bytes(), b"true");
        let n = if setting == "true" { 5 } else { 4 };
        let check = |count, keys: [bool; 4], flag| {
            policy::dispatch(literal, count, keys[0], keys[1], keys[2], keys[3], flag)
        };
        assert!(check(n, [true; 4], literal));
        assert!(!check(n, [true; 4], !literal));
        assert!(!check(n + 1, [true; 4], literal));
        for index in 0..4 {
            let mut keys = [true; 4];
            keys[index] = false;
            assert!(!check(n, keys, literal));
        }
    }
}

#[test]
fn memory_compares_values_without_rounding_integers_or_parsing_strings() {
    use pyo3::prelude::*;
    Python::attach(|py| {
        let check = |expected, value: Bound<'_, PyAny>| {
            api::integer_match(expected, &value).unwrap() == Some(expected)
        };
        for n in [1234, 12, 2, 1, 5] {
            assert!(check(n, n.into_pyobject(py).unwrap().into_any()));
            assert!(check(n, (n as f64).into_pyobject(py).unwrap().into_any()));
            assert!(!check(
                n,
                (n as f64 + 0.25).into_pyobject(py).unwrap().into_any()
            ));
            assert!(!check(
                n,
                n.to_string().into_pyobject(py).unwrap().into_any()
            ));
        }
        let truth = true.into_pyobject(py).unwrap().to_owned().into_any();
        assert!(check(1, truth.clone()));
        assert!(!check(2, truth));
        assert!(check(
            0,
            false.into_pyobject(py).unwrap().to_owned().into_any()
        ));
        assert!(!check(1, py.None().into_bound(py)));
        for other in [f64::NAN, f64::INFINITY, 5.0_f64.next_up()] {
            assert!(!check(5, other.into_pyobject(py).unwrap().into_any()));
        }
        let big = (1_i64 << 53) + 1;
        let integer = big.into_pyobject(py).unwrap().into_any();
        assert!(check(big, integer.clone()));
        assert!(!check(big - 1, integer));
        assert!(!check(
            big,
            (big as f64).into_pyobject(py).unwrap().into_any()
        ));
        assert!(!check(
            i64::MAX,
            u128::MAX.into_pyobject(py).unwrap().into_any()
        ));
    });
}

#[test]
fn memory_checks_both_pressures_and_both_oom_counts() {
    let check = |v: [i64; 8]| {
        policy::memory(
            Some(v[0]),
            v[1] == 1,
            Some(v[2]),
            Some(v[3]),
            Some(v[4]),
            v[5] == 1,
            v[6] == 1,
            Some(v[7]),
        )
    };
    let sample = [1234, 1, 12, 2, 1, 1, 1, 5];
    assert!(check(sample));
    for i in 0..8 {
        let mut bad = sample;
        bad[i] += 1;
        assert!(!check(bad));
    }
}

#[test]
fn redaction_and_cleanup_have_distinct_requirements() {
    for (case, tag) in [
        (Case::Close, "observer-close"),
        (Case::Start, "observer-start"),
    ] {
        let line = format!(r#""reason": "{tag}""#);
        assert_eq!(
            api::diagnostics(case, false, line.as_bytes()),
            case == Case::Close
        );
        let text = format!("{line} \"sampler_alive\": false");
        assert!(api::diagnostics(case, false, text.as_bytes()));
        assert!(!api::diagnostics(
            case,
            false,
            format!("{text} PRIVATE_ENV").as_bytes()
        ));
    }
}
#[test]
fn denied_tool_requires_exit_reader_sampler_and_no_leak() {
    let missing = br#""reason": "strace-not-installed", "sampler_alive": false"#;
    assert!(api::diagnostics(Case::Missing, false, missing));
    assert!(!api::diagnostics(Case::Missing, true, missing));
    let line = r#""reason": "ptrace-or-strace-capability", "exit_code": 23, "reader_alive": false, "sampler_alive": false"#;
    assert!(api::diagnostics(Case::Missing, true, line.as_bytes()));
    for key in ["capability", "23", "reader_alive", "sampler_alive"] {
        assert!(!api::diagnostics(
            Case::Missing,
            true,
            line.replace(key, "PRIVATE").as_bytes()
        ));
    }
    assert!(!api::diagnostics(
        Case::Missing,
        true,
        format!("PRIVATE_ENV{line}").as_bytes()
    ));
}
#[test]
fn stale_group_and_pid_must_both_be_untouched() {
    assert!(policy::no_stale_signal(0, 0, 0));
    for (group, stopped, pid) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)] {
        assert!(!policy::no_stale_signal(group, stopped, pid));
    }
}
#[test]
fn partial_start_requires_exception_status_and_process_absence() {
    for bits in 0..8 {
        assert_eq!(
            policy::startup_rollback(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0),
            bits == 7
        );
    }
}
#[test]
fn console_requires_exact_sender_and_final_newline() {
    assert!(policy::console(7, 0, Some(123), true));
    assert!(!policy::console(7, 0, None, true));
    for (code, len, pid, end) in [
        (1, 0, 123, true),
        (7, 1, 123, true),
        (7, 0, 124, true),
        (7, 0, 123, false),
    ] {
        assert!(!policy::console(code, len, Some(pid), end));
    }
}
#[test]
fn console_compares_the_numeric_sender_in_the_first_record() {
    for (token, ok) in [
        ("123", true),
        ("123.0", true),
        ("123.00000000000001", false),
        ("123.5", false),
        ("true", false),
        (r#""123""#, false),
        ("null", false),
    ] {
        let line = format!("RUNNER_DIAGNOSTICS {{\"si_pid\":{token}}}\n");
        let records = fixture::records(line.as_bytes()).unwrap();
        let sender = fixture::reported_pid(&records[0]["si_pid"]);
        assert_eq!(policy::console(7, 0, sender, true), ok, "{token}");
    }
}
#[test]
fn termination_and_normal_release_have_distinct_exits() {
    for cancel in [false, true] {
        for code in [7, 19, 0, 143] {
            for flags in 0..32 {
                let ok = policy::business(
                    cancel,
                    code,
                    flags & 1 != 0,
                    flags & 2 != 0,
                    flags & 4 != 0,
                    flags & 8 != 0,
                    flags & 16 != 0,
                );
                assert_eq!(ok, code == if cancel { 19 } else { 7 } && flags == 31);
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn privileged_detach_demands_at_least_one_real_stop_and_checks_all_reported_pids() {
    let join = |pid, stopped: Vec<u32>| json!({"kind":"tracer_joined","pid":pid,"stopped_tracer_pids":stopped});
    let mem = json!({"kind":"memory","MemAvailable_kb":12});
    let plain = [join(2, vec![]), mem.clone()];
    assert!(linux::verify_joins(&plain, 9, false, |_| Ok(true)).is_ok());
    assert!(linux::verify_joins(&plain, 9, true, |_| Ok(true)).is_err());
    let rows = [join(2, vec![]), join(3, vec![4, 5]), mem];
    assert!(linux::verify_joins(&rows, 9, true, |_| Ok(true)).is_ok());
    for pid in 2..=5 {
        assert!(linux::verify_joins(&rows, 9, true, |p| Ok(p != pid)).is_err());
        assert!(linux::verify_joins(&rows, pid, true, |_| Ok(true)).is_err());
    }
    assert!(linux::verify_joins(&rows[..2], 9, true, |_| Ok(true)).is_err());
    assert!(linux::verify_joins(&rows[2..], 9, false, |_| Ok(true)).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn invalid_or_inaccessible_tracer_is_not_a_success() {
    let row = json!({"kind":"tracer_joined","pid":3,"stopped_tracer_pids":[4]});
    let memory = json!({"kind":"memory","MemAvailable_kb":1});
    for pid in [json!(3.0), json!(true), json!("3")] {
        let mut invalid = row.clone();
        invalid["pid"] = pid;
        assert!(
            linux::verify_joins(&[invalid, memory.clone()], 2, true, |_| {
                panic!("a non-integer cannot be probed")
            })
            .is_err()
        );
    }
    assert!(
        linux::verify_joins(&[row, memory.clone()], 2, true, |_| Err(
            io::ErrorKind::PermissionDenied.into()
        ))
        .is_err()
    );
    assert!(
        linux::verify_joins(
            &[json!({"kind":"tracer_joined","pid":3}), memory],
            2,
            false,
            |_| Ok(true)
        )
        .is_err()
    );
}

#[test]
fn summary_continues_and_lists_errors_first() {
    let mut out = vec![];
    let mut summary = Summary::default();
    for (label, report) in [
        (
            "a",
            Report {
                failure: Some("first".into()),
                errors: vec![],
            },
        ),
        (
            "b",
            Report {
                failure: None,
                errors: vec![io::Error::other("second")],
            },
        ),
        ("c", Report::default()),
    ] {
        summary.record(&mut out, label, report).unwrap();
    }
    assert_eq!(summary.finish(&mut out, Duration::ZERO).unwrap(), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.find("ERROR: b").unwrap() < text.find("FAIL: a").unwrap());
    assert!(text.contains("Ran 3 tests"));
    assert!(text.contains("FAILED (failures=1, errors=1)"));
}

#[test]
fn reporting_fault_overrides_regular_result() {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    assert_eq!(run([], &mut Broken), 120);
    for n in [0, 1, 2] {
        assert_eq!(policy::reported_exit(Some(n)), n);
    }
}

#[test]
fn wrapper_boundary_uses_only_supplied_subject_and_preserves_argv() {
    let root = Path::new("/private subject");
    for enabled in [false, true] {
        let mut seen = vec![];
        let outcome = fixture::wrapper_calls(
            root,
            Path::new("/isolated"),
            enabled,
            Path::new("subject-python"),
            |cmd| {
                let argv = cmd.get_args().collect::<Vec<_>>();
                assert_eq!(cmd.get_program(), "subject-python");
                assert_eq!(argv[0], "-B");
                assert_eq!(argv[1], root.join(fixture::WRAPPER));
                assert_eq!(argv[2], "--");
                assert_eq!(argv[3], env::current_exe()?);
                assert_eq!(argv[4], "--fixture-process");
                assert_eq!(argv[5], "echo");
                let code = argv[6].to_str().unwrap().parse::<i32>().unwrap();
                assert_eq!(argv[7..], ["literal space", "$(literal)"]);
                let setting = cmd
                    .get_envs()
                    .find(|(key, _)| *key == fixture::OPT)
                    .unwrap()
                    .1;
                seen.push((setting.map(|s| s.to_str().unwrap().to_owned()), code));
                let output: &[u8] = if enabled {
                    b"RUNNER_DIAGNOSTICS {}"
                } else {
                    br#"[51,["literal space","$(literal)"]]"#
                };
                Ok((51, result(code, output, b"")))
            },
        );
        assert!(outcome.is_ok());
        let expected = if enabled {
            vec![Some("true")]
        } else {
            vec![None, Some("false"), Some("1"), Some("True")]
        };
        assert_eq!(
            seen,
            expected
                .into_iter()
                .flat_map(|s| [0, 7].map(|code| (s.map(String::from), code)))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn failed_launch_and_first_mismatch_stop_the_current_method() {
    for launch in [false, true] {
        let mut calls = 0;
        let root = Path::new(".");
        let outcome = fixture::wrapper_calls(root, root, false, root, |_| {
            calls += 1;
            if launch {
                Err(io::ErrorKind::NotFound.into())
            } else {
                Ok((99, result(7, b"", b"")))
            }
        });
        assert_eq!(calls, 1);
        assert_eq!(matches!(outcome, Err(fixture::Problem::Error(_))), launch);
        assert_eq!(matches!(outcome, Err(fixture::Problem::Fail(_))), !launch);
    }
}
