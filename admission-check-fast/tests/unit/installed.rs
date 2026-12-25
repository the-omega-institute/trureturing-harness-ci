use super::*;
use policy::{Observed, State};

fn fixture() -> Sources {
    Sources {
        makefile: format!("CHECK_FAST_FILTER := {}\n", architecture::required_filter()),
        wrappers: "#if true ignored\nclass TemporaryFileSystem {}\n#endif".into(),
        symbols: String::new(),
        proof: String::new(),
    }
}

fn put(path: &Path, data: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

#[test]
fn preflight_preserves_first_error_and_refuses_partial_selection() {
    for (text, expected) in [
        ("", "missing CHECK_FAST_FILTER declaration"),
        (
            "CHECK_FAST_FILTER :=  \nCHECK_FAST_FILTER := x",
            "missing CHECK_FAST_FILTER declaration",
        ),
        (
            "CHECK_FAST_FILTER := x\nCHECK_FAST_FILTER := y",
            "duplicate CHECK_FAST_FILTER declaration",
        ),
    ] {
        assert_eq!(filter(text).unwrap_err().to_string(), expected);
    }
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path();
    put(&host.join("Makefile"), "CHECK_FAST_FILTER := first");
    for selection in ["first|second", "first", "FIRST"] {
        put(&host.join("check-fast/filter"), selection);
        assert_eq!(
            Sources::read(host, host).err().unwrap().to_string(),
            "CHECK_FAST_FILTER differs from the published fast test selection"
        );
    }
}

#[test]
fn source_fallback_requires_owners_when_the_solution_is_present() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let install = root.join("package");
    put(&root.join("Makefile"), &fixture().makefile);
    put(
        &install.join("check-fast/filter"),
        architecture::required_filter(),
    );
    for (path, owner) in MATERIALS {
        put(&install.join(owner).join(path), "packaged");
    }
    put(&root.join(MATERIALS[1].0), b"\xff\xfes\0y\0m\0");
    let inputs = Sources::read(root, &install).unwrap();
    assert_eq!(inputs.symbols, "sym");
    assert_eq!(inputs.proof, "packaged");
    assert_eq!(inputs.wrappers, "packaged");
    put(&root.join("tools/StrataLint.sln"), "");
    for (path, _) in MATERIALS {
        if !root.join(path).exists() {
            assert!(Sources::read(root, &install).is_err());
            put(&root.join(path), "local");
        }
    }
    let inputs = Sources::read(root, &install).unwrap();
    assert_eq!(inputs.proof, "local");
    assert_eq!(inputs.wrappers, "local");
}

#[test]
fn selection_requires_the_full_distinct_inventory_before_export_or_execution() {
    let input = fixture();
    let mut cases = input.selected();
    let root = tempfile::tempdir().unwrap();
    let reject = |cases: &[Case<'_>]| {
        let (mut out, mut err) = (vec![], vec![]);
        assert_eq!(
            execute(
                cases,
                root.path(),
                Some(OsStr::new("missing")),
                &mut out,
                &mut err
            )
            .unwrap_err()
            .to_string(),
            "invalid check-fast test selection"
        );
        assert!(out.is_empty() && err.is_empty());
        assert!(!root.path().join("missing").exists());
    };
    reject(&[]);
    reject(&cases[..25]);
    cases[25] = cases[0];
    reject(&cases);
}

#[test]
fn the_complete_ordered_result_controls_exit_without_a_report() {
    let plan = fixture()
        .selected()
        .iter()
        .map(|case| Uuid::try_parse(case.id()).unwrap().as_u128())
        .collect::<Vec<_>>();
    assert!(policy::valid_selection(&plan));
    let mut rows = plan
        .iter()
        .map(|&id| Observed {
            id,
            state: State::Passed,
        })
        .collect::<Vec<_>>();
    assert_eq!(policy::verdict(&[], &[]), 2);
    assert_eq!(policy::verdict(&plan, &[]), 2);
    assert_eq!(policy::verdict(&plan, &rows), 0);
    assert_eq!(policy::verdict(&plan, &rows[1..]), 2);
    rows.swap(2, 3);
    assert_eq!(policy::verdict(&plan, &rows), 2);
    rows.swap(2, 3);
    rows[0].state = State::Failed;
    assert_eq!(policy::verdict(&plan, &rows), 1);
    for state in [State::Error, State::Pending] {
        rows[25].state = state;
        assert_eq!(policy::verdict(&plan, &rows), 2);
    }
    rows[25].state = State::Passed;
    rows[25].id = rows[0].id;
    assert_eq!(policy::verdict(&plan, &rows), 2);
    rows[25].id = 0;
    assert_eq!(policy::verdict(&plan, &rows), 2);
    assert_eq!(policy::result_state(false, false, false), State::Pending);
    assert_eq!(policy::result_state(true, true, false), State::Pending);
}

#[test]
fn decoder_kind_follows_the_source_and_preserves_the_entire_message() {
    let text = "System.Text.DecoderFallbackException : Unable to translate bytes [FF] at index 0 from specified code page to Unicode.";
    for (kind, expected) in [
        (
            capacity::FailureKind::DecoderFallback,
            FailureKind::DecoderFallback,
        ),
        (
            capacity::FailureKind::InvalidOperation,
            FailureKind::InvalidOperation,
        ),
        (
            capacity::FailureKind::ArgumentOutOfRange,
            FailureKind::ArgumentOutOfRange,
        ),
        (capacity::FailureKind::Assertion, FailureKind::Assertion),
    ] {
        let source = capacity::Outcome::Failed {
            kind,
            message: text.into(),
        };
        let Outcome::Failed { kind, message } = capacity_outcome(source) else {
            panic!("lost failure")
        };
        assert_eq!(kind, expected);
        assert_eq!(message, text);
    }
}

#[test]
fn unsupported_syntax_fails_and_does_not_skip_the_make_assertion() {
    let inputs = fixture();
    let cases = inputs.selected();
    let mut out = vec![];
    let mut err = vec![];
    let first = observe(cases[21], None)
        .unwrap()
        .print(&mut out, &mut err)
        .unwrap();
    assert_eq!(first.state, State::Failed);
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("incomplete C# preprocessor condition")
    );
    assert!(String::from_utf8(err).unwrap().contains("[FAIL]"));
    assert_eq!(observe(cases[25], None).unwrap().state, State::Passed);
}

#[test]
fn retention_is_opt_in_and_failed_publication_cannot_clobber_a_report() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for value in [None, Some(OsStr::new(""))] {
        assert_eq!(destination(root, value).unwrap(), None);
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
    let request = Some(OsStr::new("retained results"));
    let first = destination(root, request).unwrap().unwrap();
    assert!(first.starts_with(root.join("retained results")));
    let file = first.join("canonical.trx");
    put(&file, "previous data");
    let inputs = fixture();
    let cases = inputs.selected();
    for (dir, expected) in [
        (&first, false),
        (&destination(root, request).unwrap().unwrap(), true),
    ] {
        let mut writer = trx_writer::Run::start(2).unwrap();
        assert_eq!(
            observe(cases[21], Some(&mut writer)).unwrap().state,
            State::Failed
        );
        assert_eq!(
            observe(cases[25], Some(&mut writer)).unwrap().state,
            State::Passed
        );
        let result = writer.finish(dir);
        assert_eq!(result.is_ok(), expected);
        if let Ok(summary) = result {
            assert_eq!(
                (summary.total, summary.passed, summary.failed, summary.error),
                (2, 1, 1, 0)
            );
            assert!(!summary.is_success());
            assert!(dir.join("canonical.trx").is_file());
        }
    }
    assert_eq!(fs::read(file).unwrap(), b"previous data");
}
