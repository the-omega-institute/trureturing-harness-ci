use super::*;

fn row(path: &str, oid: &str) -> git::Row {
    git::Row {
        path: path.into(),
        mode: "100644".into(),
        oid: oid.into(),
        kind: String::new(),
        size: -1,
    }
}

#[test]
fn empty_index_needs_no_size_inventory_and_repeated_objects_are_not_merged() {
    assert!(
        read_files(&[], |_, _, _| unreachable!())
            .unwrap()
            .is_empty()
    );
    let rows = [row("a", "id"), row("b", "id")];
    let files = read_files(&rows, |arg, limit, input| {
        assert_eq!(input, b"id\nid\n");
        if arg == "--batch-check" {
            assert_eq!(limit, 64 * 1024 * 1024);
            Ok(b"id blob 1\nid blob 1\n".to_vec())
        } else {
            assert_eq!((arg, limit), ("--batch", 512 * 1024 * 1024));
            Ok(b"id blob 1\nx\nid blob 1\nx\n".to_vec())
        }
    })
    .unwrap();
    assert_eq!(files, [("a".into(), 1), ("b".into(), 1)]);
}

#[test]
fn audit_validates_the_next_size_before_flushing_pending_objects() {
    let rows = [row("first", "a"), row("CLAUDE.md", "b")];
    for (second, expected) in [
        (
            "b blob 536870912",
            "indexed blob exceeds the supported batch size: CLAUDE.md",
        ),
        (
            "b blob +1",
            "git cat-file emitted invalid metadata for CLAUDE.md",
        ),
        (
            "b  blob 1",
            "git cat-file emitted invalid metadata for CLAUDE.md",
        ),
        (
            "b blob 2147483648",
            "git cat-file emitted invalid metadata for CLAUDE.md",
        ),
        (
            "b tree 1",
            "git cat-file emitted invalid metadata for CLAUDE.md",
        ),
    ] {
        let error = read_files(&rows, |arg, _, _| {
            assert_eq!(arg, "--batch-check");
            Ok(format!("a blob 8388608\n{second}\n").into_bytes())
        })
        .unwrap_err();
        assert_eq!(error, expected);
    }
    assert_eq!(
        policy::audit_batch(1, TARGET_BATCH - 1, TARGET_BATCH, MAX_BATCH),
        Some(false)
    );
    assert_eq!(
        policy::audit_batch(1, TARGET_BATCH, TARGET_BATCH, MAX_BATCH),
        Some(true)
    );
    assert_eq!(
        policy::audit_batch(0, MAX_BATCH, TARGET_BATCH, MAX_BATCH),
        Some(false)
    );
    assert_eq!(
        policy::audit_batch(1, MAX_BATCH + 1, TARGET_BATCH, MAX_BATCH),
        None
    );
}

#[test]
fn batch_faults_do_not_publish_partial_counts_and_a_retry_can_succeed() {
    let rows = [row("first", "a"), row("second", "b")];
    for (last, error) in [
        ("", "git cat-file omitted metadata for second"),
        (
            "a blob 1\nx\n",
            "git cat-file emitted invalid metadata for second",
        ),
        ("b blob 2\n", "indexed blob size changed for second"),
        (
            "b blob 1\nx",
            "git cat-file emitted truncated content for second",
        ),
        (
            "b blob 1\nx\n!",
            "git cat-file emitted unexpected trailing content",
        ),
        ("b blob 1\nx\n", ""),
    ] {
        let files = read_files(&rows, |arg, _, _| {
            Ok(if arg == "--batch-check" {
                b"a blob 01\nb blob 1\0\n".to_vec()
            } else {
                format!("a blob 1\nx\n{last}").into_bytes()
            })
        });
        if error.is_empty() {
            assert_eq!(files.unwrap().len(), 2);
        } else {
            assert_eq!(files.unwrap_err(), error);
        }
    }
}

#[test]
fn bom_decoding_counts_lf_and_keeps_a_truncated_final_unit() {
    for text in [
        &b"\xef\xbb\xbf\n\n"[..],
        b"\xfe\xff\0\n\0\n",
        b"\xff\xfe\n\0\n\0",
        b"\xff\xfe\0\0\n\0\0\0\n\0\0\0",
        b"\0\0\xfe\xff\0\0\0\n\0\0\0\n",
    ] {
        assert_eq!(policy::artifact_lines(&text_units(text)), 2);
        assert_eq!(
            policy::artifact_lines(&text_units(&[text, b"\xff"].concat())),
            3
        );
    }
}

#[test]
fn audit_sorts_both_budgets_by_ordinal_path_and_honors_distinct_exclusions() {
    let executable = std::env::current_exe().unwrap();
    let inspect = |files: &[(String, u32)]| {
        evaluate(Path::new("."), &executable, files, |_, _, _, input, _| {
            let mut data = Vec::new();
            current_capacity::audit(input, &mut data).unwrap();
            Ok(process::Output {
                code: 0,
                data,
                error: vec![],
            })
        })
        .unwrap()
    };
    let mut files: Vec<_> = (0..192).map(|i| (format!("b/{i}.JSON"), 1001)).collect();
    let clean = inspect(&files);
    assert_eq!(clean.exit, 0);
    assert!(clean.stdout.is_empty() && clean.stderr.is_empty());
    files.extend(
        [
            "\u{e000}",
            "𐀀",
            "Problems/x.md",
            "Library/note.md",
            "Blueprint/m.md",
            "CLAUDE.md",
        ]
        .into_iter()
        .map(|path| (path.into(), 1001)),
    );
    files.push(("b/file".into(), 1000));
    let findings = inspect(&files);
    assert_eq!(findings.exit, 1);
    assert!(findings.stderr.is_empty());
    assert_eq!(
        String::from_utf8(findings.stdout).unwrap(),
        concat!(
            "CAPACITY_AUDIT Problems/x.md: artifact spans 1001 lines (hard limit 1000)\n",
            "CAPACITY_AUDIT b: directory contains 193 files (admission limit 96, repository tolerance 192; split per CLAUDE.md 8)\n",
            "CAPACITY_AUDIT 𐀀: artifact spans 1001 lines (hard limit 1000)\n",
            "CAPACITY_AUDIT \u{e000}: artifact spans 1001 lines (hard limit 1000)\n"
        )
    );
}

#[test]
fn even_an_empty_index_uses_the_installed_bounded_evaluator() {
    let executable = std::env::current_exe().unwrap();
    let root = tempfile::tempdir().unwrap();
    let result = evaluate(
        root.path(),
        &executable,
        &[],
        |cwd, program, args, input, limit| {
            assert_eq!(cwd, root.path());
            assert_eq!(Path::new(program), executable);
            assert_eq!(args, ["audit-counts"]);
            assert_eq!(limit, 64 * 1024 * 1024);
            assert_eq!(
                input,
                br#"{"hard":1000,"limit":96,"tolerance":192,"artifacts":[],"directories":[]}"#
            );
            Err("process output exceeded 67108864 bytes".into())
        },
    );
    assert_eq!(
        result.err().unwrap(),
        "process output exceeded 67108864 bytes"
    );
    for missing in [Path::new("trureturing-admission"), root.path()] {
        let result = evaluate(root.path(), missing, &[], |_, _, _, _, _| unreachable!());
        assert_eq!(
            result.err().unwrap(),
            "missing installed audit-counts evaluator"
        );
    }
}

#[test]
fn evaluator_status_and_stderr_take_precedence_over_diagnostics() {
    let executable = std::env::current_exe().unwrap();
    let issue = |code, error: &[u8], data: &[u8]| {
        evaluate(Path::new("."), &executable, &[], |_, _, _, _, _| {
            Ok(process::Output {
                code,
                error: error.to_vec(),
                data: data.to_vec(),
            })
        })
    };
    for (code, error) in [(1, &b""[..]), (0, b"\n"), (2, b"detail")] {
        assert_eq!(
            issue(code, error, b"bad").err().unwrap(),
            "installed audit-counts evaluation failed"
        );
    }
    for data in [
        &b"null"[..],
        b"[null]",
        br#"[{"Path":"x","Message":"a","Observe":false},{"Path":"","Message":"b","Observe":false}]"#,
        br#"[{"Path":"x","Message":"","Observe":false}]"#,
        br#"[{"Path":"x","Message":"a"}]"#,
    ] {
        assert_eq!(issue(0, b"", data).err().unwrap(), "invalid audit-counts diagnostics");
    }
    let out = issue(0, b"", br#"[{"Path":"x","Message":"z","Observe":false},{"Path":"x","Message":"a","Observe":true}]"#).unwrap();
    assert_eq!(out.exit, 1);
    assert_eq!(out.stdout, b"CAPACITY_AUDIT x: a\nCAPACITY_AUDIT x: z\n");
    assert!(out.stderr.is_empty());
}
