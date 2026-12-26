use chrono::{DateTime, Utc};
use roxmltree::{Document, Node};
use std::{
    fs,
    io::ErrorKind,
    time::{Instant, SystemTime},
};
use tempfile::tempdir;
use trx_writer::{FailureKind, Observation, Outcome, Output, Run};
use uuid::Uuid;

const A: &str = "abcdef01-0000-0000-1122-000000000001";
const B: &str = "abcdef01-0000-0000-1122-000000000002";
const C: &str = "abcdef01-0000-0000-1122-000000000003";
const HANG: &str = "infrastructure-hang-guard expired for git: git timed out after 300 seconds";
const THEORY: &str = "Example.Cases.Check(value: \"a<&>\t\r\n'🦀···\")";

fn example(id: &'static str, display: &str, outcome: Outcome) -> Observation<'static> {
    Observation {
        assembly: "Example.Tests",
        class_name: "Example.Cases",
        method_name: "Check",
        display_name: display.to_owned(),
        test_id: id,
        outcome,
        output: Output::default(),
    }
}

fn check(id: &'static str, value: i32) -> Observation<'static> {
    let outcome = if value > 0 {
        Outcome::Passed
    } else {
        Outcome::Failed {
            kind: FailureKind::Assertion,
            message: format!("expected > 0, got {value}\r\n<&>"),
        }
    };
    example(id, &format!("Example.Cases.Check(value: {value})"), outcome)
}

#[test]
fn refuses_empty_incomplete_and_overfull_invocations() {
    let dir = tempdir().unwrap();
    assert!(Run::start(0).is_err());
    assert!(Run::start(i32::MAX as usize + 1).is_err());
    let mut run = Run::start(2).unwrap();
    run.execute(|| check(A, 1)).unwrap();
    assert!(run.finish(dir.path()).is_err());
    let mut run = Run::start(1).unwrap();
    run.execute(|| check(A, 1)).unwrap();
    assert!(
        run.execute(|| panic!("extra test must not execute"))
            .is_err()
    );
    assert!(run.finish(dir.path()).is_err());
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[test]
fn rejects_invalid_or_inconsistent_identity_and_invalid_xml() {
    for bad in [
        Observation {
            assembly: "../Wrong",
            ..check(A, 1)
        },
        Observation {
            assembly: "Example.Tests.dll",
            ..check(A, 1)
        },
        Observation {
            class_name: "Example..Cases",
            ..check(A, 1)
        },
        Observation {
            method_name: " ",
            ..check(A, 1)
        },
        Observation {
            method_name: "Other",
            ..check(A, 1)
        },
        Observation {
            display_name: "Example.Cases.CheckMore".into(),
            ..check(A, 1)
        },
        Observation {
            display_name: "Example.Cases.Check(x".into(),
            ..check(A, 1)
        },
        Observation {
            display_name: "Example.Cases.Check(\0)".into(),
            ..check(A, 1)
        },
        Observation {
            display_name: "Example.Cases.Check(\u{ffff})".into(),
            ..check(A, 1)
        },
        Observation {
            output: Output {
                stack_trace: "unexpected".into(),
                ..Output::default()
            },
            ..check(A, 1)
        },
        Observation {
            display_name: "Example.Cases.Check(\u{1a})".into(),
            ..check(A, -1)
        },
        example(
            A,
            THEORY,
            Outcome::Failed {
                kind: FailureKind::SkipException,
                message: "  ".into(),
            },
        ),
        check("00000000-0000-0000-0000-000000000000", 1),
        check("abcdef01-0000-0000-1122-00000000000z", 1),
        check("abcdef01000000001122000000000001", 1),
        example(
            A,
            "Example.Cases.Check",
            Outcome::Error {
                message: " ".into(),
            },
        ),
    ] {
        let mut run = Run::start(1).unwrap();
        assert!(run.execute(|| bad).is_err());
    }
}

#[test]
fn duplicate_or_panicked_observation_poison_the_run() {
    let dir = tempdir().unwrap();
    for duplicate in [A, "ABCDEF01-0000-0000-1122-000000000001"] {
        let mut run = Run::start(2).unwrap();
        run.execute(|| check(A, 1)).unwrap();
        assert!(run.execute(|| check(duplicate, 2)).is_err());
        assert!(run.execute(|| check(B, 2)).is_err());
        assert!(run.finish(dir.path()).is_err());
    }
    let mut run = Run::start(1).unwrap();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run.execute(|| panic!("aborted case")).unwrap();
        }))
        .is_err()
    );
    assert!(run.execute(|| check(B, 2)).is_err());
    assert!(run.finish(dir.path()).is_err());
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

fn nodes<'a>(doc: &'a Document<'a>, tag: &str) -> Vec<Node<'a, 'a>> {
    doc.descendants().filter(|n| n.has_tag_name(tag)).collect()
}

#[test]
fn one_failure_or_one_execution_error_alone_fails_the_run() {
    for (case, state, nonzero) in [
        (check(A, -1), "Failed", "failed"),
        (
            example(
                B,
                THEORY,
                Outcome::Error {
                    message: "interrupted".to_owned(),
                },
            ),
            "Error",
            "error",
        ),
    ] {
        let dir = tempdir().unwrap();
        let mut run = Run::start(1).unwrap();
        run.execute(|| case).unwrap();
        assert!(!run.finish(dir.path()).unwrap().is_success());
        let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
        let doc = Document::parse(&xml).unwrap();
        assert_eq!(
            nodes(&doc, "ResultSummary")[0].attribute("outcome"),
            Some("Failed")
        );
        assert_eq!(
            nodes(&doc, "UnitTestResult")[0].attribute("outcome"),
            Some(state)
        );
        let counts = nodes(&doc, "Counters")[0];
        assert_eq!(counts.attribute(nonzero), Some("1"));
        assert_eq!(counts.attribute("passed"), Some("0"));
    }
}

#[test]
fn failure_and_fault_keep_output_and_do_not_mask_later_results() {
    let dir = tempdir().unwrap();
    let mut run = Run::start(3).unwrap();
    run.execute(|| Observation {
        output: Output {
            stdout: "stdout <&>".into(),
            stderr: "bad\r\nstderr".into(),
            stack_trace: "one\n two".into(),
        },
        ..check(A, -3)
    })
    .unwrap();
    run.execute(|| {
        example(
            B,
            THEORY,
            Outcome::Error {
                message: "read failed <&>".into(),
            },
        )
    })
    .unwrap();
    run.execute(|| check(C, 3)).unwrap();
    let result = run.finish(dir.path()).unwrap();
    assert!(!result.is_success());
    assert_eq!(
        (result.total, result.passed, result.failed, result.error),
        (3, 1, 1, 1)
    );
    let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
    let doc = Document::parse(&xml).unwrap();
    assert_eq!(
        nodes(&doc, "ResultSummary")[0].attribute("outcome"),
        Some("Failed")
    );
    let counts = nodes(&doc, "Counters")[0];
    for (name, expected) in [
        ("total", "3"),
        ("executed", "3"),
        ("passed", "1"),
        ("failed", "1"),
        ("error", "1"),
        ("aborted", "0"),
        ("notExecuted", "0"),
    ] {
        assert_eq!(counts.attribute(name), Some(expected));
    }
    let rows = nodes(&doc, "UnitTestResult");
    assert_eq!(
        rows.iter()
            .map(|n| n.attribute("outcome").unwrap())
            .collect::<Vec<_>>(),
        ["Failed", "Error", "Passed"]
    );
    assert_eq!(
        nodes(&doc, "Message")
            .iter()
            .map(|n| n.text().unwrap())
            .collect::<Vec<_>>(),
        ["expected > 0, got -3\r\n<&>", "read failed <&>"]
    );
    for (name, text) in [
        ("StdOut", "stdout <&>"),
        ("StdErr", "bad\r\nstderr"),
        ("StackTrace", "one\n two"),
    ] {
        assert_eq!(nodes(&doc, name)[0].text(), Some(text));
    }
}

#[test]
fn ordered_parameter_rows_link_to_fresh_definitions_and_real_times() {
    let mut ids = std::collections::HashSet::new();
    for _ in 0..2 {
        let dir = tempdir().unwrap();
        let before = DateTime::<Utc>::from(SystemTime::now());
        let mut run = Run::start(2).unwrap();
        let first = std::cell::Cell::new(false);
        let mut inner_ticks = 0;
        let outer = Instant::now();
        run.execute(|| {
            let inner = Instant::now();
            first.set(true);
            let output = check(B, 2);
            inner_ticks = inner.elapsed().as_nanos() / 100;
            Observation {
                display_name: THEORY.into(),
                ..output
            }
        })
        .unwrap();
        let outer_ticks = outer.elapsed().as_nanos() / 100;
        run.execute(|| {
            assert!(first.get());
            check(A, 1)
        })
        .unwrap();
        assert!(run.finish(dir.path()).unwrap().is_success());
        let after = DateTime::<Utc>::from(SystemTime::now());
        let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
        let doc = Document::parse(&xml).unwrap();
        let root = doc.root_element();
        assert!(root.has_tag_name((
            "http://microsoft.com/schemas/VisualStudio/TeamTest/2010",
            "TestRun"
        )));
        assert!(ids.insert(Uuid::parse_str(root.attribute("id").unwrap()).unwrap()));
        assert_eq!(
            nodes(&doc, "ResultSummary")[0].attribute("outcome"),
            Some("Completed")
        );
        assert_eq!(nodes(&doc, "Counters")[0].attribute("executed"), Some("2"));
        let times = nodes(&doc, "Times")[0];
        let start = DateTime::parse_from_rfc3339(times.attribute("start").unwrap()).unwrap();
        let finish = DateTime::parse_from_rfc3339(times.attribute("finish").unwrap()).unwrap();
        assert!(before.timestamp_micros() <= start.timestamp_micros() && finish <= after);
        for tag in [
            "UnitTestResult",
            "UnitTest",
            "TestEntry",
            "Execution",
            "TestMethod",
        ] {
            assert_eq!(nodes(&doc, tag).len(), 2);
        }
        for (i, id) in [B, A].into_iter().enumerate() {
            let row = nodes(&doc, "UnitTestResult")[i];
            let def = nodes(&doc, "UnitTest")[i];
            let method = nodes(&doc, "TestMethod")[i];
            let entry = nodes(&doc, "TestEntry")[i];
            let execution = row.attribute("executionId").unwrap();
            assert!(ids.insert(Uuid::parse_str(execution).unwrap()));
            assert_eq!(nodes(&doc, "Execution")[i].attribute("id"), Some(execution));
            assert_eq!(entry.attribute("executionId"), Some(execution));
            assert_eq!(entry.attribute("testId"), Some(id));
            assert_eq!(row.attribute("testId"), Some(id));
            assert_eq!(def.attribute("id"), Some(id));
            assert_eq!(def.attribute("storage"), Some("example.tests.dll"));
            assert_eq!(method.attribute("className"), Some("Example.Cases"));
            assert_eq!(method.attribute("name"), Some("Check"));
            assert_eq!(method.attribute("codeBase"), Some("Example.Tests.dll"));
            assert_eq!(row.attribute("testName"), def.attribute("name"));
            if i == 0 {
                assert_eq!(row.attribute("testName"), Some(THEORY));
                let elapsed = row.attribute("duration").unwrap();
                let (clock, ticks) = elapsed.split_once('.').unwrap();
                let seconds = clock
                    .split(':')
                    .fold(0u128, |n, v| 60 * n + v.parse::<u128>().unwrap());
                let ticks = seconds * 10_000_000 + ticks.parse::<u128>().unwrap();
                assert!((inner_ticks..=outer_ticks).contains(&ticks));
            }
            let a = DateTime::parse_from_rfc3339(row.attribute("startTime").unwrap()).unwrap();
            let b = DateTime::parse_from_rfc3339(row.attribute("endTime").unwrap()).unwrap();
            assert!(start <= a && a <= b && b <= finish);
            assert!(!row.attribute("computerName").unwrap().is_empty());
            assert_eq!(
                row.attribute("duration")
                    .unwrap()
                    .split_once('.')
                    .unwrap()
                    .1
                    .len(),
                7
            );
        }
    }
}

#[test]
fn never_clobbers_existing_evidence_or_leaks_partial_files() {
    let dir = tempdir().unwrap();
    let output = dir.path().join("canonical.trx");
    let mut missing = Run::start(1).unwrap();
    missing.execute(|| check(A, 1)).unwrap();
    assert_eq!(
        missing
            .finish(&dir.path().join("absent"))
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    let write = || {
        let mut run = Run::start(1).unwrap();
        run.execute(|| check(A, 1)).unwrap();
        run.finish(dir.path())
    };
    fs::write(&output, b"keep").unwrap();
    assert_eq!(write().unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&output).unwrap(), b"keep");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    fs::remove_file(&output).unwrap();
    assert!(write().unwrap().is_success());
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn publication_honors_the_callers_file_creation_mask() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().unwrap();
    let ordinary = dir.path().join("ordinary");
    fs::write(&ordinary, b"").unwrap();
    let mut run = Run::start(1).unwrap();
    run.execute(|| check(A, -1)).unwrap();
    assert!(!run.finish(dir.path()).unwrap().is_success());
    let report = dir.path().join("canonical.trx");
    assert_eq!(
        report.metadata().unwrap().permissions().mode() & 0o777,
        ordinary.metadata().unwrap().permissions().mode() & 0o777,
    );
}

#[test]
fn identical_reasons_only_get_the_adapter_prefix_for_a_skip_exception() {
    for (kind, expected) in [
        (FailureKind::Assertion, HANG.to_owned()),
        (
            FailureKind::SkipException,
            format!("Xunit.SkipException : {HANG}"),
        ),
    ] {
        let dir = tempdir().unwrap();
        let mut run = Run::start(1).unwrap();
        run.execute(|| {
            example(
                A,
                THEORY,
                Outcome::Failed {
                    kind,
                    message: HANG.into(),
                },
            )
        })
        .unwrap();
        let summary = run.finish(dir.path()).unwrap();
        assert!(!summary.is_success());
        assert_eq!(summary.failed, 1);
        let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
        let doc = Document::parse(&xml).unwrap();
        assert_eq!(nodes(&doc, "Message")[0].text(), Some(expected.as_str()));
    }
}

#[test]
fn a_hang_in_an_ordinary_fact_or_theory_is_an_executed_failure() {
    let hang = |message: &str| Outcome::Failed {
        kind: FailureKind::SkipException,
        message: message.to_owned(),
    };
    let dir = tempdir().unwrap();
    let mut run = Run::start(3).unwrap();
    run.execute(|| example(A, "Example.Cases.Check", hang(HANG)))
        .unwrap();
    run.execute(|| {
        example(
            B,
            THEORY,
            hang(&format!("{HANG}; <&> \u{1a} 🪄\nLine 2\r\nLine 3  ")),
        )
    })
    .unwrap();
    run.execute(|| check(C, 1)).unwrap();
    let summary = run.finish(dir.path()).unwrap();
    assert_eq!(
        (summary.total, summary.passed, summary.failed, summary.error),
        (3, 1, 2, 0)
    );
    assert!(!summary.is_success());
    let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
    let doc = Document::parse(&xml).unwrap();
    assert_eq!(
        nodes(&doc, "ResultSummary")[0].attribute("outcome"),
        Some("Failed")
    );
    let counts = nodes(&doc, "Counters")[0];
    for (name, expected) in [
        ("total", "3"),
        ("executed", "3"),
        ("passed", "1"),
        ("failed", "2"),
        ("error", "0"),
        ("timeout", "0"),
        ("notExecuted", "0"),
    ] {
        assert_eq!(counts.attribute(name), Some(expected), "{name}");
    }
    let rows = nodes(&doc, "UnitTestResult");
    assert_eq!(
        rows.iter()
            .map(|r| r.attribute("outcome").unwrap())
            .collect::<Vec<_>>(),
        ["Failed", "Failed", "Passed"]
    );
    assert_eq!(rows[1].attribute("testName"), Some(THEORY));
    let messages = nodes(&doc, "Message");
    assert_eq!(messages.len(), 2);
    let expected = format!("Xunit.SkipException : {HANG}");
    assert_eq!(messages[0].text().unwrap(), expected);
    assert_eq!(
        messages[1].text().unwrap(),
        format!("{expected}; <&> \\u001a \\ud83e\\ude84\nLine 2\r\nLine 3  ")
    );
    assert!(nodes(&doc, "StackTrace").is_empty());
}

#[test]
fn decoder_fallback_preserves_the_exception_as_a_failed_test() {
    let message = concat!(
        "System.Text.DecoderFallbackException : Unable to translate bytes [E2][82] ",
        "at index 3 from specified code page to Unicode."
    );
    let dir = tempdir().unwrap();
    let mut run = Run::start(1).unwrap();
    run.execute(|| {
        example(
            A,
            THEORY,
            Outcome::Failed {
                kind: FailureKind::DecoderFallback,
                message: message.into(),
            },
        )
    })
    .unwrap();
    let summary = run.finish(dir.path()).unwrap();
    assert_eq!((summary.failed, summary.error), (1, 0));
    let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
    let doc = Document::parse(&xml).unwrap();
    assert_eq!(
        nodes(&doc, "UnitTestResult")[0].attribute("outcome"),
        Some("Failed")
    );
    assert_eq!(nodes(&doc, "Message")[0].text(), Some(message));
}

#[test]
fn diagnostic_text_escapes_surrogate_pairs_without_changing_theory_identity() {
    let dir = tempdir().unwrap();
    let mut run = Run::start(2).unwrap();
    let diagnostic = "注<&>🪄中文\\n\\ud83e\\ude84\r\n\u{10000}\u{10ffff}";
    let expected = "注<&>\\ud83e\\ude84中文\\n\\ud83e\\ude84\r\n\\ud800\\udc00\\udbff\\udfff";
    run.execute(|| Observation {
        output: Output {
            stdout: diagnostic.into(),
            stderr: diagnostic.into(),
            stack_trace: diagnostic.into(),
        },
        ..example(
            A,
            THEORY,
            Outcome::Failed {
                kind: FailureKind::Assertion,
                message: diagnostic.into(),
            },
        )
    })
    .unwrap();
    run.execute(|| {
        example(
            B,
            "Example.Cases.Check",
            Outcome::Error {
                message: diagnostic.into(),
            },
        )
    })
    .unwrap();
    let result = run.finish(dir.path()).unwrap();
    assert_eq!((result.failed, result.error), (1, 1));
    let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
    let doc = Document::parse(&xml).unwrap();
    for tag in ["Message", "StdOut", "StdErr", "StackTrace"] {
        let fields = nodes(&doc, tag);
        assert_eq!(fields.len(), if tag == "Message" { 2 } else { 1 });
        for field in fields {
            assert_eq!(field.text(), Some(expected), "{tag}");
        }
    }
    assert_eq!(
        nodes(&doc, "UnitTestResult")[0].attribute("testName"),
        Some(THEORY)
    );
    assert_eq!(nodes(&doc, "UnitTest")[0].attribute("name"), Some(THEORY));
}

#[test]
fn diagnostics_escape_xml_forbidden_units_and_preserve_xunit_text() {
    let dir = tempdir().unwrap();
    let controls = (0u8..=31).map(char::from).collect::<String>();
    let raw = format!("{controls}\u{fffe}\u{ffff}🪄<&>中文\\x01\\x1a\\a\\v\\u001a");
    let expected = concat!(
        r"\u0000\u0001\u0002\u0003\u0004\u0005\u0006\u0007\u0008",
        "\t\n",
        r"\u000b\u000c",
        "\r",
        r"\u000e\u000f",
        r"\u0010\u0011\u0012\u0013\u0014\u0015\u0016\u0017",
        r"\u0018\u0019\u001a\u001b\u001c\u001d\u001e\u001f",
        r"\ufffe\uffff\ud83e\ude84<&>中文\x01\x1a\a\v\u001a"
    );
    let mut run = Run::start(2).unwrap();
    run.execute(|| Observation {
        output: Output {
            stdout: raw.clone(),
            stderr: "\u{ffff}".into(),
            stack_trace: "bad\0trace".into(),
        },
        ..example(
            A,
            THEORY,
            Outcome::Failed {
                kind: FailureKind::Assertion,
                message: raw.clone(),
            },
        )
    })
    .unwrap();
    run.execute(|| example(B, "Example.Cases.Check", Outcome::Error { message: raw }))
        .unwrap();
    let result = run.finish(dir.path()).unwrap();
    assert_eq!((result.failed, result.error), (1, 1));
    let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
    let doc = Document::parse(&xml).unwrap();
    assert_eq!(
        nodes(&doc, "Message")
            .iter()
            .map(|n| n.text())
            .collect::<Vec<_>>(),
        [Some(expected), Some(expected)]
    );
    assert_eq!(nodes(&doc, "StdOut")[0].text(), Some(expected));
    assert_eq!(nodes(&doc, "StdErr")[0].text(), Some(r"\uffff"));
    assert_eq!(nodes(&doc, "StackTrace")[0].text(), Some(r"bad\u0000trace"));
    assert_eq!(
        nodes(&doc, "UnitTestResult")[0].attribute("testName"),
        Some(THEORY)
    );
}

fn supplied(text: &str) -> Observation<'static> {
    example(
        A,
        "Example.Cases.Check",
        Outcome::Failed {
            kind: FailureKind::AssertTrueWithMessage,
            message: text.into(),
        },
    )
}

#[test]
fn only_explicit_assert_true_text_may_be_blank() {
    for text in ["", " ", "\t\r\n", "\u{00a0}\u{3000}"] {
        for kind in [
            Some(FailureKind::Assertion),
            Some(FailureKind::InvalidOperation),
            Some(FailureKind::ArgumentOutOfRange),
            Some(FailureKind::UnsupportedSyntax),
            Some(FailureKind::DecoderFallback),
            Some(FailureKind::Argument),
            Some(FailureKind::DirectoryNotFound),
            Some(FailureKind::FileNotFound),
            Some(FailureKind::UnauthorizedAccess),
            Some(FailureKind::Io),
            Some(FailureKind::InvalidData),
            Some(FailureKind::Json),
            Some(FailureKind::KeyNotFound),
            Some(FailureKind::SkipException),
            Some(FailureKind::Win32Exception),
            Some(FailureKind::TimeoutException),
            None,
        ] {
            let dir = tempdir().unwrap();
            let mut run = Run::start(1).unwrap();
            let mut case = supplied(text);
            case.output.stack_trace = "trace".into();
            case.outcome = match kind {
                Some(kind) => Outcome::Failed {
                    kind,
                    message: text.into(),
                },
                None => Outcome::Error {
                    message: text.into(),
                },
            };
            let error = run.execute(|| case).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidData);
            assert_eq!(error.to_string(), "missing TRX failure message");
            assert!(run.finish(dir.path()).is_err());
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
    }
}

#[test]
fn explicit_assert_true_messages_match_vstest_element_bytes() {
    for (text, expected) in [
        ("", ""),
        (" ", " "),
        ("   ", "   "),
        ("\t \t", "\t \t"),
        (" \t\r\n  ", " \t&#xD;\n  "),
        ("\u{00a0}\u{3000}", "\u{00a0}\u{3000}"),
        (
            "  工具/µ.py:1: cp -c café  \n",
            "  工具/µ.py:1: cp -c café  \n",
        ),
        (
            "\t<&>'\"\r\n  >]]> & \u{1a} \0 🪄 \\u0000  ",
            "\t&lt;&amp;&gt;'\"&#xD;\n  &gt;]]&gt; &amp; \\u001a \\u0000 \\ud83e\\ude84 \\u0000  ",
        ),
    ] {
        let dir = tempdir().unwrap();
        let mut run = Run::start(1).unwrap();
        run.execute(|| supplied(text)).unwrap();
        let summary = run.finish(dir.path()).unwrap();
        assert!(!summary.is_success());
        assert_eq!(
            (summary.total, summary.passed, summary.failed, summary.error),
            (1, 0, 1, 0)
        );
        let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
        let doc = Document::parse(&xml).unwrap();
        assert_eq!(
            nodes(&doc, "UnitTestResult")[0].attribute("outcome"),
            Some("Failed")
        );
        assert_eq!(
            nodes(&doc, "ResultSummary")[0].attribute("outcome"),
            Some("Failed")
        );
        let counts = nodes(&doc, "Counters")[0];
        for name in ["total", "executed", "failed"] {
            assert_eq!(counts.attribute(name), Some("1"));
        }
        assert!(nodes(&doc, "StackTrace").is_empty());
        if text.is_empty() {
            assert!(xml.contains("<Output></Output>"));
            assert!(nodes(&doc, "ErrorInfo").is_empty());
            assert!(nodes(&doc, "Message").is_empty());
        } else {
            let messages = nodes(&doc, "Message");
            assert_eq!(messages.len(), 1);
            assert_eq!(
                &xml[messages[0].range()],
                format!("<Message>{expected}</Message>")
            );
        }
    }
}

#[test]
fn empty_assert_true_keeps_actual_output_and_later_rows() {
    let dir = tempdir().unwrap();
    let mut run = Run::start(3).unwrap();
    run.execute(|| Observation {
        output: Output {
            stack_trace: "stack <one>\r\n  at A('x')".into(),
            ..Output::default()
        },
        ..supplied("")
    })
    .unwrap();
    run.execute(|| Observation {
        test_id: B,
        output: Output {
            stdout: "out".into(),
            stderr: "err".into(),
            ..Output::default()
        },
        ..supplied("")
    })
    .unwrap();
    run.execute(|| check(C, 1)).unwrap();
    let summary = run.finish(dir.path()).unwrap();
    assert!(!summary.is_success());
    assert_eq!(
        (summary.total, summary.passed, summary.failed, summary.error),
        (3, 1, 2, 0)
    );
    let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
    let doc = Document::parse(&xml).unwrap();
    let rows = nodes(&doc, "UnitTestResult");
    assert_eq!(rows[2].attribute("outcome"), Some("Passed"));
    assert!(nodes(&doc, "Message").is_empty());
    assert_eq!(nodes(&doc, "ErrorInfo").len(), 1);
    assert!(xml[rows[0].range()].contains(
        "<ErrorInfo>\n          <StackTrace>stack &lt;one&gt;&#xD;\n  at A('x')</StackTrace>"
    ));
    assert!(xml[rows[1].range()].contains("<StdOut>out</StdOut>"));
    assert!(xml[rows[1].range()].contains("<StdErr>err</StdErr>"));
    assert!(!xml[rows[1].range()].contains("ErrorInfo"));
}

#[test]
fn ordinary_process_exceptions_keep_the_complete_adapter_message_once() {
    let dir = tempdir().unwrap();
    let mut run = Run::start(2).unwrap();
    let cases = [
        (
            A,
            FailureKind::Win32Exception,
            "System.ComponentModel.Win32Exception : Could not start git <&>",
        ),
        (
            B,
            FailureKind::TimeoutException,
            "System.TimeoutException : git timed out after 120 seconds",
        ),
    ];
    for (id, kind, message) in cases {
        run.execute(|| {
            example(
                id,
                THEORY,
                Outcome::Failed {
                    kind,
                    message: message.into(),
                },
            )
        })
        .unwrap();
    }
    let summary = run.finish(dir.path()).unwrap();
    assert_eq!((summary.failed, summary.error), (2, 0));
    assert!(!summary.is_success());
    let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
    let doc = Document::parse(&xml).unwrap();
    let messages = nodes(&doc, "Message");
    assert_eq!(messages.len(), 2);
    for (node, (_, _, message)) in messages.iter().zip(cases) {
        assert_eq!(node.text(), Some(message));
    }
    let counters = nodes(&doc, "Counters")[0];
    assert_eq!(counters.attribute("executed"), Some("2"));
    assert_eq!(counters.attribute("timeout"), Some("0"));
    assert_eq!(counters.attribute("notExecuted"), Some("0"));
}

#[test]
fn checkout_exceptions_retain_the_supplied_type_and_count_as_executed_failures() {
    for (kind, name) in [
        (FailureKind::Argument, "System.ArgumentException"),
        (
            FailureKind::DirectoryNotFound,
            "System.IO.DirectoryNotFoundException",
        ),
        (FailureKind::FileNotFound, "System.IO.FileNotFoundException"),
        (
            FailureKind::UnauthorizedAccess,
            "System.UnauthorizedAccessException",
        ),
        (FailureKind::Io, "System.IO.IOException"),
        (FailureKind::InvalidData, "System.IO.InvalidDataException"),
        (FailureKind::Json, "System.Text.Json.JsonReaderException"),
        (
            FailureKind::KeyNotFound,
            "System.Collections.Generic.KeyNotFoundException",
        ),
    ] {
        let dir = tempdir().unwrap();
        let mut run = Run::start(1).unwrap();
        let message = format!("{name} : path 'λ' <&>\t\r\n  detail");
        run.execute(|| example(A, "Example.Cases.Check", Outcome::Failed { kind, message }))
            .unwrap();
        let summary = run.finish(dir.path()).unwrap();
        assert_eq!((summary.failed, summary.error), (1, 0));
        assert!(!summary.is_success());
        let xml = fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
        let doc = Document::parse(&xml).unwrap();
        let messages = nodes(&doc, "Message");
        assert_eq!(messages.len(), 1);
        assert_eq!(
            &xml[messages[0].range()],
            format!("<Message>{name} : path 'λ' &lt;&amp;&gt;\t&#xD;\n  detail</Message>")
        );
        assert_eq!(
            nodes(&doc, "UnitTestResult")[0].attribute("outcome"),
            Some("Failed")
        );
        assert_eq!(nodes(&doc, "Counters")[0].attribute("executed"), Some("1"));
    }
}
