use super::*;

#[test]
fn timing_requires_two_durations_and_an_explicit_unknown() {
    use policy::{Phase::*, Reading::*};
    for (phase, value) in [
        (Inspect, Integer(40_000_000)),
        (Materials, Integer(23)),
        (Constant, Null),
    ] {
        assert!(policy::timing(phase, value));
        assert!(!policy::timing(phase, Integer(0)));
        assert!(!policy::timing(phase, Other));
    }
}

#[test]
fn replacement_has_a_live_precondition_and_an_exact_count() {
    assert!(policy::prior(true, b"old", b"old"));
    assert!(!policy::prior(false, b"old", b"old"));
    assert!(!policy::prior(true, b"old", b"new"));
    assert!(!policy::one_replace(0));
    assert!(policy::one_replace(1));
    assert!(!policy::one_replace(2));
}

use serde_json::{Value, json};
use std::{
    fs,
    os::unix::{
        fs::{MetadataExt, symlink},
        process::ExitStatusExt,
    },
    path::Path,
    process::{ExitStatus, Output},
};

const OLD: &[u8] = br#"{"report":999,"programs":999}"#;
const TIMES: &str = concat!(
    "LEAN_INSPECTOR_TIMING ",
    r#"{"native-inspect":{"elapsed_ns":40000000},"native-materials":{"elapsed_ns":23},"native-constant-check":{"elapsed_ns":null}}"#,
    "\n"
);

fn mock_input() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let dir = repo.path().join("tools/lean-inspector");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("build_work.py"), b"opaque subject data").unwrap();
    repo
}

fn output(status: i32, stdout: &str, stderr: &str) -> Observation {
    Observation::Completed(Output {
        status: ExitStatus::from_raw(status << 8),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    })
}

fn suite(
    mut simulate: impl FnMut(usize, &Path, Observation) -> io::Result<Observation>,
) -> (u8, String, usize) {
    let repo = mock_input();
    let mut roots = Vec::new();
    let mut log = Vec::new();
    let mut recorder = |request: Request<'_>| {
        let n = roots.len() + 1;
        let root = match &request {
            Request::Command(cmd) => {
                PathBuf::from(cmd.get_args().nth(2).unwrap()).canonicalize()?
            }
            Request::Direct { root, .. } => root.canonicalize()?,
        };
        assert!(!roots.contains(&root));
        if (4..=6).contains(&n) || (9..=18).contains(&n) || (22..=23).contains(&n) {
            assert!(roots.last().unwrap().exists());
        } else {
            assert!(roots.iter().all(|p| !p.exists()));
        }
        roots.push(root.clone());
        let result = respond(n, request, &root, repo.path())?;
        simulate(n, &root, result)
    };
    let args = [
        "build-work".into(),
        "--repository".into(),
        repo.path().as_os_str().to_owned(),
    ];
    let code = run(args, &mut recorder, &mut log);
    assert!(roots.iter().all(|r| !r.exists()));
    (code, String::from_utf8(log).unwrap(), roots.len())
}

fn respond(n: usize, request: Request<'_>, root: &Path, repo: &Path) -> io::Result<Observation> {
    let fact = root.join("work/build-work.json");
    let logs = root.join("logs");
    assert_eq!(
        fs::read(root.join("build_work.py"))?,
        b"opaque subject data"
    );
    assert_eq!(fs::read(&fact)?, OLD);
    assert_eq!(
        fs::read(root.join(".lake/build/lib/lean/Probe.olean"))?,
        b"project artifact"
    );
    assert_eq!(fs::read(logs.join("report.exit.log"))?, b"0");
    assert_eq!(fs::read(logs.join("report.stderr.log"))?, b"");
    if let Request::Direct {
        repo: selected,
        root: address,
        logs: log_dir,
        fact: dest,
        previous,
    } = request
    {
        assert_eq!(n, 24);
        assert_eq!(selected, repo.canonicalize()?);
        assert_eq!(address.canonicalize()?, root);
        assert_eq!(log_dir.canonicalize()?, logs);
        assert_eq!(dest.canonicalize()?, fact);
        assert_eq!(previous, OLD);
        fs::write(dest, br#"{"report":0}"#)?;
        return Ok(Observation::Replaced(1));
    }
    let Request::Command(cmd) = request else {
        unreachable!()
    };
    let args = cmd.get_args().map(Path::new).collect::<Vec<_>>();
    assert_eq!(cmd.get_program(), "python3");
    assert_eq!(cmd.get_current_dir().unwrap(), repo.canonicalize()?);
    assert_eq!(args.len(), 6);
    assert_eq!(args[0], Path::new("-B"));
    assert_eq!(args[1], args[2].join("build_work.py"));
    assert_eq!(args[2].is_symlink(), n == 20);
    assert_eq!(args[3].canonicalize()?, logs);
    assert_eq!(args[5], Path::new("report"));
    if !matches!(n, 21 | 22) {
        assert_eq!(args[4].canonicalize()?, fact);
    }
    let rows = fs::read_to_string(logs.join("native-work.jsonl"))?;
    let out = fs::read_to_string(logs.join("report.stdout.log"));
    match n {
        1 => {
            assert_eq!(
                out?,
                "✔ [1/1] Built Probe\nBuild completed successfully (1 jobs).\n"
            );
            assert_eq!(
                rows,
                "{\"kind\": \"aggregate\", \"count\": 2}\n{\"kind\": \"extract\", \"count\": 3}\n{\"kind\": \"aggregate\", \"count\": 0}\n"
            );
            fs::write(fact, br#"{"report":6,"programs":0}"#)?;
        }
        2 => {
            let text = fs::read_to_string(logs.join("native-phases.jsonl"))?;
            let times: Vec<Value> = text
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(
                times,
                vec![
                    json!({"phase":"native-inspect","boundary":"start","monotonic_ms":100}),
                    json!({"phase":"native-inspect","boundary":"finish","monotonic_ms":140}),
                    json!({"phase":"native-materials","boundary":"duration","elapsed_ns":23}),
                    json!({"phase":"native-constant-check","boundary":"start","monotonic_ms":150})
                ]
            );
            return Ok(output(0, TIMES, ""));
        }
        3..=6 => {
            let caption = [
                "projectProbe",
                "fixture/projectProbe:exe",
                "packageProbe",
                "dependency/packageProbe:exe",
            ][n - 3];
            assert_eq!(
                out?,
                format!("✔ [1/1] Built {caption}\nBuild completed successfully (1 jobs).\n")
            );
            for name in [
                ".lake/build/bin/projectProbe",
                ".lake/packages/dependency/.lake/build/bin/packageProbe",
            ] {
                assert_eq!(fs::metadata(root.join(name))?.mode() & 0o777, 0o755);
                assert_eq!(fs::read(root.join(name))?, b"#!/bin/sh\nexit 0\n");
            }
            fs::write(fact, json!({"report":u8::from(n<=4)}).to_string())?;
        }
        7 => {
            assert_eq!(
                out?,
                "✔ [1/2] Built Probe\n✔ [2/2] Built UnknownTarget\nBuild completed successfully (2 jobs).\n"
            );
            fs::write(fact, br#"{"report":1}"#)?;
        }
        8..=18 => {
            let malformed = json!([{"kind":"other","count":1},{"count":1},{"kind":"extract","count":true},{"kind":"aggregate","count":-1},{"kind":"aggregate","count":"1"},{"kind":"extract","count":1.5},{"kind":"extract","count":null},{"kind":"extract"},[],null,"activity"]);
            assert_eq!(
                serde_json::from_str::<Value>(&rows).unwrap(),
                malformed[n - 8]
            );
            return Ok(output(
                2,
                "timing\n",
                "prefix LEAN_BUILD_WORK_UNKNOWN invalid native build activity suffix",
            ));
        }
        19 => {
            assert_eq!(rows, "{\"kind\": \"aggregate\", \"count\": 2}\n");
            assert_eq!(
                fs::metadata(&fact)?.ino(),
                fs::metadata(root.join("work/previous-work.json"))?.ino()
            );
            let temp = root.join("work/.build-work-new");
            fs::write(&temp, br#"{"report":2}"#)?;
            fs::rename(temp, fact)?;
        }
        20 => fs::write(fact, json!({"repository":root}).to_string())?,
        21..=23 => {
            match n {
                21 => {
                    assert!(args[4].ends_with("blocked/build-work.json"));
                    assert!(root.join("blocked").is_file());
                }
                22 => {
                    assert!(args[4].ends_with("work/blocked"));
                    assert_eq!(fs::read(args[4].join("keep"))?, OLD);
                }
                _ => assert_eq!(out.unwrap_err().kind(), io::ErrorKind::NotFound),
            }
            return Ok(output(2, "", "LEAN_BUILD_WORK_UNKNOWN filesystem"));
        }
        _ => panic!("unexpected call {n}"),
    }
    Ok(output(0, "", "ignored"))
}

fn failure(
    n: usize,
    mut change: impl FnMut(&Path, Observation) -> io::Result<Observation>,
) -> String {
    let (code, log, total) = suite(|i, r, o| if i == n { change(r, o) } else { Ok(o) });
    assert_eq!((code, total), (1, 24), "{n}: {log}");
    log
}

#[test]
fn exact_fixture_protocol_and_nine_methods_complete_in_order() {
    let (code, log, n) = suite(|_, _, o| Ok(o));
    assert_eq!((code, n), (0, 24), "{log}");
    let methods = log
        .lines()
        .filter_map(|s| {
            s.split_once(" (build_work_contract.BuildWorkContracts.")
                .map(|p| p.0)
        })
        .collect::<Vec<_>>();
    assert_eq!(methods.len(), 9);
    assert!(methods.is_sorted());
    assert!(log.contains("Ran 9 tests in ") && log.ends_with("OK\n"));
}

#[test]
fn wrong_status_precedes_fact_read_and_markers_in_every_cli_case() {
    let (code, log, n) = suite(|_, r, o| {
        if matches!(o, Observation::Completed(_)) {
            fs::remove_file(r.join("work/build-work.json"))?;
            Ok(output(9, "LEAN_BUILD_WORK ", "wrong status"))
        } else {
            Ok(o)
        }
    });
    assert_eq!((code, n), (1, 24));
    assert_eq!(log.matches("wrong status").count(), 23);
    assert!(log.ends_with("FAILED (failures=23)\n"));
}

#[test]
fn invalid_rows_and_io_errors_have_different_markers_and_reject_success_output() {
    let (code, log, n) = suite(|i, _, o| {
        Ok(match i {
            8..=18 => output(2, "", "LEAN_BUILD_WORK_UNKNOWN "),
            21..=23 => output(
                2,
                "x LEAN_BUILD_WORK 2",
                "LEAN_BUILD_WORK_UNKNOWN invalid native build activity",
            ),
            _ => o,
        })
    });
    assert_eq!((code, n), (1, 24));
    assert_eq!(log.matches("not found in").count(), 11);
    assert_eq!(log.matches("unexpectedly found").count(), 3);
    assert!(log.contains("(row={'kind': 'extract', 'count': True})"));
    assert!(log.contains("(defect='parent-file')"));
    assert!(log.ends_with("FAILED (failures=14)\n"));
}

#[test]
fn aggregate_requires_both_fields_and_a_missing_key_is_an_error() {
    for (text, detail) in [
        (r#"{"report":6,"programs":1}"#, "FAIL:"),
        (r#"{"report":5,"programs":0}"#, "FAIL:"),
        (r#"{"report":6}"#, "KeyError: 'programs'"),
        ("bad", "JSONDecodeError:"),
    ] {
        let log = failure(1, |r, o| {
            fs::write(r.join("work/build-work.json"), text)?;
            Ok(o)
        });
        assert!(log.contains(detail), "{log}");
    }
}

#[test]
fn first_timing_line_and_first_wrong_field_control_the_verdict() {
    for (text, problem) in [
        ("LEAN_INSPECTOR_TIMING_UNAVAILABLE".into(), "StopIteration"),
        (
            format!("LEAN_INSPECTOR_TIMING bad\n{TIMES}"),
            "JSONDecodeError",
        ),
        (
            TIMES
                .replace("40000000", "40")
                .replace("native-materials", "other"),
            "native-inspect elapsed_ns",
        ),
        (TIMES.replace(":23", ":24"), "native-materials elapsed_ns"),
        (
            TIMES.replace(":null", ":0"),
            "native-constant-check elapsed_ns",
        ),
        (TIMES.replace("native-constant-check", "other"), "KeyError"),
    ] {
        let log = failure(2, |_, _| Ok(output(0, &text, "")));
        assert!(log.contains(problem), "{log}");
    }
}

#[test]
fn caption_lower_bound_canonical_address_and_atomic_count_are_checked_individually() {
    for i in [3, 4, 5, 6, 7, 19, 20, 24] {
        let log = failure(i, |r, o| {
            fs::write(
                r.join("work/build-work.json"),
                br#"{"report":99,"repository":"repository-link"}"#,
            )?;
            Ok(o)
        });
        assert!(log.ends_with("FAILED (failures=1)\n"), "{log}");
    }
}

#[test]
fn numeric_equivalence_is_preserved_without_accepting_numeric_strings() {
    let (code, log, n) = suite(|i, r, o| {
        if i == 1 {
            fs::write(
                r.join("work/build-work.json"),
                br#"{"report":6.0,"programs":false}"#,
            )?;
        }
        if i == 7 {
            fs::write(r.join("work/build-work.json"), br#"{"report":true}"#)?;
        }
        Ok(o)
    });
    assert_eq!((code, n), (0, 24), "{log}");
    assert!(
        failure(7, |r, o| {
            fs::write(r.join("work/build-work.json"), br#"{"report":"1"}"#)?;
            Ok(o)
        })
        .contains("unexpected report count")
    );
}

#[test]
fn malformed_activity_preserves_the_exact_previous_bytes_without_a_residue_assertion() {
    let (code, log, n) = suite(|i, r, o| {
        if (8..=18).contains(&i) {
            fs::write(r.join("work/.build-work-ignored"), "")?;
        }
        Ok(o)
    });
    assert_eq!((code, n), (0, 24), "{log}");
    let log = failure(8, |r, o| {
        fs::write(r.join("work/build-work.json"), [OLD, b"\n"].concat())?;
        Ok(o)
    });
    assert!(log.contains("previous bytes changed"));
}

#[test]
fn retained_link_old_fact_and_directory_sentinel_cannot_be_overwritten() {
    for (i, name) in [
        (19, "work/previous-work.json"),
        (21, "work/build-work.json"),
        (22, "work/blocked/keep"),
        (23, "work/build-work.json"),
    ] {
        assert!(
            failure(i, |r, o| {
                fs::write(r.join(name), "lost")?;
                Ok(o)
            })
            .contains("previous bytes changed")
        );
    }
}

#[test]
fn residue_including_a_dangling_link_is_rejected_for_atomic_and_io_cases() {
    for i in [19, 21, 22, 23] {
        let log = failure(i, |r, o| {
            symlink("absent", r.join("work/.build-work-old"))?;
            Ok(o)
        });
        assert!(log.contains(".build-work-old"));
    }
}

#[test]
fn replacement_assertion_or_wrong_count_precedes_reading_new_json() {
    for count in [0, 2] {
        let log = failure(24, |r, _| {
            fs::remove_file(r.join("work/build-work.json"))?;
            Ok(Observation::Replaced(count))
        });
        assert!(log.contains("called once") && log.ends_with("FAILED (failures=1)\n"));
    }
    let log = failure(24, |_, _| {
        Ok(Observation::Assertion(
            "work fact disappeared before replacement".into(),
        ))
    });
    assert!(log.contains("disappeared") && log.ends_with("FAILED (failures=1)\n"));
}

#[test]
fn mixed_failures_continue_and_report_errors_first() {
    let (code, log, n) = suite(|i, _, o| match i {
        1 => Ok(output(4, "", "wrong status")),
        3 => Err(io::Error::from_raw_os_error(libc::ENOEXEC)),
        9 => Ok(output(2, "", "")),
        _ => Ok(o),
    });
    assert_eq!((code, n), (1, 24));
    assert!(log.find("ERROR: ").unwrap() < log.find("FAIL: ").unwrap());
    assert!(log.ends_with("FAILED (failures=2, errors=1)\n"));
}

#[test]
fn malformed_streams_are_errors_before_status() {
    let log = failure(1, |_, _| {
        Ok(Observation::Completed(Output {
            status: ExitStatus::from_raw(1 << 8),
            stdout: vec![0xff],
            stderr: vec![],
        }))
    });
    assert!(log.contains("UnicodeDecodeError") && log.ends_with("FAILED (errors=1)\n"));
}

#[test]
fn missing_input_directory_and_fifo_do_not_launch_the_recorder() {
    use nix::sys::stat::Mode;
    use nix::unistd::mkfifo;
    for defect in ["absent", "directory", "fifo", "linked-fifo"] {
        let repo = mock_input();
        let source = repo.path().join("tools/lean-inspector/build_work.py");
        fs::remove_file(&source).unwrap();
        let expected = match defect {
            "directory" => {
                fs::create_dir(&source).unwrap();
                "IsADirectoryError"
            }
            "fifo" => {
                mkfifo(&source, Mode::S_IRWXU).unwrap();
                "SpecialFileError"
            }
            "linked-fifo" => {
                let pipe = repo.path().join("pipe");
                mkfifo(&pipe, Mode::S_IRWXU).unwrap();
                symlink(pipe, &source).unwrap();
                "SpecialFileError"
            }
            _ => "FileNotFoundError",
        };
        let mut log = Vec::new();
        let args = [
            "build-work".into(),
            "--repository".into(),
            repo.path().as_os_str().to_owned(),
        ];
        assert_eq!(run(args, &mut |_| panic!("unexpected launch"), &mut log), 1);
        let text = String::from_utf8(log).unwrap();
        assert!(text.ends_with("FAILED (errors=24)\n"));
        assert_eq!(text.matches(expected).count(), 24);
    }
}

#[test]
fn invalid_cli_never_reaches_the_recorder() {
    for args in [
        vec!["build-work"],
        vec!["build-work", "--repository", ".", "--case=test_bad"],
        vec!["build-work", "--repository", "--case", "--repository", "."],
        vec!["build-work", "--repo", "-h=two words", "--repo", "."],
        vec!["build-work", "--repo", ".", "--fixture=x"],
        vec!["judge-producer", "--repository", "."],
    ] {
        let mut log = Vec::new();
        assert_eq!(
            run(
                args.into_iter().map(OsString::from),
                &mut |_| panic!("unexpected launch"),
                &mut log
            ),
            2
        );
        assert!(String::from_utf8(log).unwrap().contains(": error: "));
    }
}

#[test]
fn closed_diagnostic_pipe_stops_before_first_or_next_case_and_removes_fixtures() {
    for stop in [0, 1, 3, 10] {
        let (read, mut write) = io::pipe().unwrap();
        let mut reader = Some(read);
        if stop == 0 {
            reader.take();
        }
        let repo = mock_input();
        let mut roots = Vec::new();
        let args = [
            "build-work".into(),
            "--repository".into(),
            repo.path().as_os_str().to_owned(),
        ];
        let code = run(
            args,
            &mut |request| {
                let Request::Command(ref cmd) = request else {
                    panic!("unexpected direct call")
                };
                let root = PathBuf::from(cmd.get_args().nth(2).unwrap()).canonicalize()?;
                roots.push(root.clone());
                if roots.len() == stop {
                    reader.take();
                    return Ok(output(42, "", "bad status"));
                }
                respond(roots.len(), request, &root, repo.path())
            },
            &mut write,
        );
        assert_eq!((code, roots.len()), (120, stop));
        assert!(roots.iter().all(|d| !d.exists()));
    }
}

#[test]
fn read_only_subdirectories_are_cleaned_without_touching_external_targets() {
    use std::os::unix::fs::PermissionsExt;
    let outside = tempfile::tempdir().unwrap();
    let sentinel = outside.path().join("keep");
    fs::write(&sentinel, b"unchanged").unwrap();
    let (code, log, count) = suite(|i, r, o| {
        if i == 8 {
            let child = r.join("nested");
            fs::create_dir(&child)?;
            fs::write(child.join("orphan"), b"")?;
            symlink(outside.path(), child.join("other"))?;
            fs::set_permissions(child, fs::Permissions::from_mode(0o555))?;
        }
        Ok(o)
    });
    assert_eq!((code, count), (0, 24), "{log}");
    assert_eq!(fs::read(&sentinel).unwrap(), b"unchanged");
}

#[test]
fn escaped_surrogates_do_not_hide_counts_or_timing() {
    let (code, log, calls) = suite(|i, root, result| {
        match i {
            2 => {
                let timing = TIMES.replace(r#""elapsed_ns""#, r#""path":"\udcff","elapsed_ns""#);
                return Ok(output(0, &timing, ""));
            }
            1 | 3..=7 | 19 | 20 | 24 => {
                let fact = root.join("work/build-work.json");
                let text = fs::read_to_string(&fact)?;
                fs::write(
                    fact,
                    text.replacen('{', r#"{"\udcff":[{"path":"\udcfe"}],"report":99,"#, 1),
                )?;
            }
            _ => {}
        }
        Ok(result)
    });
    assert_eq!((code, calls), (0, 24), "{log}");
    for value in [r#""\udcff""#, "5", "[]"] {
        let log = failure(1, |root, result| {
            fs::write(
                root.join("work/build-work.json"),
                format!(r#"{{"repository":"\udcff","programs":0,"report":{value}}}"#),
            )?;
            Ok(result)
        });
        assert!(log.ends_with("FAILED (failures=1)\n"), "{log}");
    }
}

#[test]
fn malformed_json_in_unused_fields_is_still_an_error() {
    for invalid in [
        r#""\udcg0""#,
        r#""\udc""#,
        r#""\q""#,
        "\"\u{1}\"",
        "[1,]",
        "01",
        "1e",
        r#""incomplete"#,
    ] {
        let log = failure(1, |root, result| {
            fs::write(
                root.join("work/build-work.json"),
                format!(r#"{{"report":6,"programs":0,"extra":{invalid}}}"#),
            )?;
            Ok(result)
        });
        assert!(
            log.contains("JSONDecodeError:") && log.ends_with("FAILED (errors=1)\n"),
            "{log}"
        );
    }
}

// Linux permits arbitrary non-NUL, non-slash bytes in a directory name.
#[cfg(target_os = "linux")]
#[test]
fn ascii_alias_resolves_to_exact_surrogateescaped_unix_path() {
    use std::os::unix::ffi::OsStrExt;
    let parent = tempfile::tempdir().unwrap();
    let prefix = serde_json::to_string(&parent.path().canonicalize().unwrap()).unwrap();
    let prefix = prefix.strip_suffix('"').unwrap();
    let alias = parent.path().join("ascii-link");
    for (name, expected, wrong) in [
        (&b"path-\xff"[..], r"path-\uDCff", r"path-\udcfe"),
        (b"path-\xfe", r"path-\udcfe", r"path-\udcff"),
        (b"path-\\udcff", r"path-\\udcff", r"path-\udcff"),
        ("�".as_bytes(), r"\ufffd", r"\udcff"),
        ("é".as_bytes(), r"\u00e9", r"\udcc3\udca9"),
        ("😀".as_bytes(), r"\ud83d\ude00", r"\ud83d\ude01"),
        (
            b"\xed\xa0\x80\xe2\x82",
            r"\udced\udca0\udc80\udce2\udc82",
            r"\ud800\udce2\udc82",
        ),
    ] {
        let target = parent.path().join(OsStr::from_bytes(name));
        fs::create_dir(&target).unwrap();
        symlink(&target, &alias).unwrap();
        for (suffix, matches) in [(expected, true), (wrong, false)] {
            let fact = format!(r#"{{"repository":{prefix}/{suffix}"}}"#);
            let problem = fixture::check_repository(&alias, &fact).unwrap();
            assert_eq!(problem.is_none(), matches, "{fact} {problem:?}");
        }
        fs::remove_file(&alias).unwrap();
    }
}

#[test]
fn every_surrogateescaped_byte_remains_distinct_from_unicode() {
    for byte in 128..=255u8 {
        let (a, b, c) = policy::escaped_byte(byte);
        assert_eq!(a, 0xed);
        assert!((0xb2..=0xb3).contains(&b));
        assert!((0x80..=0xbf).contains(&c));
        assert_eq!((b - 0xb0) * 64 + (c - 0x80), byte);
    }
}

#[test]
fn escaped_bytes_do_not_relax_document_or_path_validation() {
    for (bytes, detail) in [
        (&b"{\"repository\":\"\xff\"}"[..], "UnicodeDecodeError:"),
        (
            b"{\"repository\":\"\\udcff\",\"\x01\":0}",
            "JSONDecodeError:",
        ),
        (br#"{"repository":"\udcff"} false"#, "JSONDecodeError:"),
        (br#"{"other":"\udcff"}"#, "KeyError: 'repository'"),
        (br#"{"repository":["\udcff"]}"#, "FAIL:"),
        (br#"{"repository":"\udcff"}"#, "FAIL:"),
    ] {
        let log = failure(20, |root, result| {
            fs::write(root.join("work/build-work.json"), bytes)?;
            Ok(result)
        });
        assert!(log.contains(detail), "{log}");
    }
}
