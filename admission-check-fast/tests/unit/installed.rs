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
fn selection_requires_the_full_distinct_inventory_before_execution() {
    let input = fixture();
    let mut cases = input.selected();
    let reject = |cases: &[Case<'_>]| {
        let (mut out, mut err) = (vec![], vec![]);
        assert_eq!(
            execute(cases, &mut out, &mut err).unwrap_err().to_string(),
            "invalid check-fast test selection"
        );
        assert!(out.is_empty() && err.is_empty());
    };
    reject(&[]);
    reject(&cases[..25]);
    cases[25] = cases[0];
    reject(&cases);
}

#[test]
fn the_complete_ordered_result_controls_exit() {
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
    assert_eq!(policy::count_passed(&rows), 26);
    assert_eq!(policy::verdict(&plan, &rows[1..]), 2);
    rows.swap(2, 3);
    assert_eq!(policy::verdict(&plan, &rows), 2);
    rows.swap(2, 3);
    rows[0].state = State::Failed;
    assert_eq!(policy::verdict(&plan, &rows), 1);
    assert_eq!(policy::count_passed(&rows), 25);
    for state in [State::Error, State::Pending] {
        rows[25].state = state;
        assert_eq!(policy::verdict(&plan, &rows), 2);
        assert_eq!(policy::count_passed(&rows), 24);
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
fn unsupported_syntax_fails_and_does_not_skip_the_make_assertion() {
    let inputs = fixture();
    let cases = inputs.selected();
    let mut out = vec![];
    let mut err = vec![];
    let first = cases[21].execute(&mut out, &mut err).unwrap();
    assert_eq!(first.state, State::Failed);
    assert_eq!(first.id, Uuid::try_parse(cases[21].id()).unwrap().as_u128());
    assert!(
        String::from_utf8(out)
            .unwrap()
            .ends_with("  Error Message:\nincomplete C# preprocessor condition\n")
    );
    assert!(String::from_utf8(err).unwrap().ends_with(" [FAIL]\n"));
    let last = cases[25].execute(&mut vec![], &mut vec![]).unwrap();
    assert_eq!(last.state, State::Passed);
}

#[test]
fn sources_follow_regular_links_and_reject_special_targets_before_reading() {
    use rustix::fs::{CWD, Mode, mkfifoat};
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let install = root.join("install");
    let make = root.join("Makefile");
    let published = install.join("check-fast/filter");
    put(&make, fixture().makefile);
    put(&published, architecture::required_filter());
    let mut inputs = vec![make, published];
    for (path, directory) in MATERIALS {
        let packaged = install.join(directory).join(path);
        put(&packaged, "reference");
        inputs.push(packaged);
    }
    let fifo = root.join("fifo");
    mkfifoat(CWD, &fifo, Mode::RUSR | Mode::WUSR).unwrap();
    let original = root.join("original");
    let reject = || {
        assert_eq!(
            Sources::read(root, &install).err().unwrap().to_string(),
            "the source path is neither a regular file nor a symlink to a regular file"
        );
    };
    for input in inputs {
        fs::rename(&input, &original).unwrap();
        for target in [Path::new("/dev/null"), &fifo] {
            symlink(target, &input).unwrap();
            reject();
            fs::remove_file(&input).unwrap();
        }
        symlink(&original, &input).unwrap();
        Sources::read(root, &install).unwrap();
        fs::remove_file(&input).unwrap();
        fs::rename(&original, &input).unwrap();
    }
    for (path, _) in MATERIALS {
        let local = root.join(path);
        fs::create_dir_all(local.parent().unwrap()).unwrap();
        symlink(&original, &local).unwrap();
        let inputs = Sources::read(root, &install).unwrap();
        assert_eq!(inputs.wrappers, "reference");
        fs::remove_file(&local).unwrap();
        fs::create_dir(&local).unwrap();
        reject();
        fs::remove_dir(&local).unwrap();
        mkfifoat(CWD, &local, Mode::RUSR | Mode::WUSR).unwrap();
        reject();
        fs::remove_file(&local).unwrap();
    }
    put(&root.join("tools/StrataLint.sln"), "");
    for (path, _) in MATERIALS {
        let local = root.join(path);
        symlink(&original, &local).unwrap();
        assert!(Sources::read(root, &install).is_err());
        fs::remove_file(&local).unwrap();
        put(&local, "local");
    }
    for content in ["", " ", "{", r#"{"sdk":{"version":"88.8.888"}}"#] {
        put(&root.join("global.json"), content);
        assert_eq!(Sources::read(root, &install).unwrap().symbols, "local");
    }
    for (path, _) in MATERIALS {
        let local = root.join(path);
        fs::rename(&local, &original).unwrap();
        symlink("/dev/null", &local).unwrap();
        reject();
        fs::remove_file(&local).unwrap();
        fs::rename(&original, &local).unwrap();
        Sources::read(root, &install).unwrap();
    }
}

#[test]
fn a_broken_diagnostic_stream_cannot_mask_the_assertion_or_its_message() {
    struct Broken(io::ErrorKind);
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(self.0.into())
        }
    }
    let input = fixture();
    let cases = input.selected();
    for kind in [io::ErrorKind::StorageFull, io::ErrorKind::BrokenPipe] {
        let mut stdout = vec![];
        let observed = cases[21].execute(&mut stdout, &mut Broken(kind)).unwrap();
        assert_eq!(observed.state, State::Failed);
        assert!(
            String::from_utf8(stdout)
                .unwrap()
                .contains("incomplete C# preprocessor condition")
        );
        for case in [cases[21], cases[25]] {
            let result = case.execute(&mut Broken(kind), &mut vec![]);
            let error = result.err().unwrap().downcast::<io::Error>().unwrap();
            assert_eq!(error.kind(), kind);
        }
    }
}
