use std::fs;
use tempfile::tempdir;
use trureturing_solution_filemap::{STATE, binding, digest, forbidden};

#[test]
fn filters_inherited_results_and_make_overrides_are_rejected() {
    for key in [
        STATE,
        "TEST_PROJECT",
        "SELECTED_TEST_PROJECT",
        "TEST_FILTER",
        "VSTestTestCaseFilter",
        "vsTestTESTcaseFilter",
        "VSTESTTESTCASEFILTER",
        "VSTestSetting",
        "VSTestCLIRunSettings",
        "vstestlisttests",
        "RunSettingsFilePath",
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
        "GIT_NAMESPACE",
        "GIT_SHALLOW_FILE",
        "GIT_QUARANTINE_PATH",
        "GIT_PREFIX",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "TRURETURING_FILEMAP_INJECT",
        "FILEMAP_PRODUCER",
        "FILEMAP_SCOPE",
        "MAKEFLAGS",
        "MAKEFILES",
        "MISE_OVERRIDE_CONFIG_FILENAMES",
    ] {
        assert!(forbidden(key), "{key}");
    }
    assert!(!forbidden("VSTestTestCaseFilterExtra"));
    assert!(!forbidden("TEST_RESULTS_DIRECTORY"));
    assert!(!forbidden("MISE_CEILING_PATHS"));
}

#[test]
fn binding_covers_identity_inputs_code_and_both_raw_streams() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let files = [
        ".git/HEAD",
        ".git/trureturing-solution-source",
        "Meta/FILEMAP.toml",
        "Meta/FILEMAP.docs.reports.toml",
        "Meta/engineering-projects.json",
        "Makefile",
        "Meta/filemap-producer/mise.toml",
        "Meta/scribe-fetch/mise.toml",
        "Meta/current-admission/mise.toml",
        "Meta/local-gate/mise.toml",
        "Meta/tool-source-headroom/mise.toml",
        ".config/mise/conf.d/compiled-judge.toml",
        ".config/mise/conf.d/compiled-judge-runtime.toml",
        ".config/mise/conf.d/lean-inspector.toml",
        ".config/mise/conf.d/scribe-filemap.toml",
    ];
    let input = [0xab; 32];
    for name in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, name).unwrap();
    }
    let valid = binding(&root, &input, 0, b"warning\n", b"").unwrap();
    let mut fields = vec![
        "filemap-conform".to_owned(),
        root.to_str().unwrap().to_owned(),
    ];
    fields.extend(files.map(|s| digest(s.as_bytes())));
    let result = [
        "ab".repeat(32),
        "0".into(),
        digest(b"warning\n"),
        digest(b""),
    ];
    fields.extend_from_slice(&result);
    assert_eq!(
        valid,
        format!(
            "{}:{}",
            result.join(":"),
            digest(fields.join("\0").as_bytes())
        )
    );
    assert_ne!(binding(&root, &input, 0, b"warning", b"").unwrap(), valid);
    assert_ne!(
        binding(&root, &input, 0, b"warning\n", b"\n").unwrap(),
        valid
    );
    assert_ne!(binding(&root, &input, 2, b"warning\n", b"").unwrap(), valid);
    assert_ne!(
        binding(&root, &[1; 32], 0, b"warning\n", b"").unwrap(),
        valid
    );
    fs::write(root.join("Meta/FILEMAP.toml"), b"other").unwrap();
    assert_ne!(binding(&root, &input, 0, b"warning\n", b"").unwrap(), valid);
    fs::remove_file(root.join(".git/HEAD")).unwrap();
    assert!(binding(&root, &input, 0, b"", b"").is_err());
}

mod checkout_identity {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;

    use tempfile::{TempDir, tempdir};
    use trureturing_solution_filemap::{Git, Result, identity};

    const HOST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const REVISION: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const TREE: &str = "cccccccccccccccccccccccccccccccccccccccc";
    const EMPTY: &str = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
    const HELLO: &str = "ce013625030ba8dba906f756967f9e9ca394464a";
    const MARKER: &str = ".git/trureturing-solution-source";
    const TOOL: &str = "tools/build inputs.py";
    const PINS: &[&str] = &[
        "Makefile",
        "Meta/filemap-producer/mise.toml",
        "Meta/scribe-fetch/mise.toml",
        "Meta/current-admission/mise.toml",
        "Meta/local-gate/mise.toml",
        "Meta/tool-source-headroom/mise.toml",
        ".config/mise/conf.d/compiled-judge.toml",
        ".config/mise/conf.d/compiled-judge-runtime.toml",
        ".config/mise/conf.d/lean-inspector.toml",
        ".config/mise/conf.d/scribe-filemap.toml",
    ];

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Fault {
        None,
        OtherRoot,
        OtherCommit,
        OtherIndex,
        StagedPin,
        MissingPin,
        GitError,
    }

    struct MockGit<'a> {
        root: &'a Path,
        fault: Fault,
    }

    impl Git for MockGit<'_> {
        fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
            let mut pins = PINS.to_vec();
            pins.sort_unstable();
            let reply = match args {
                ["rev-parse", "--show-toplevel"] => {
                    let root = if self.fault == Fault::OtherRoot {
                        self.root.join("tools")
                    } else {
                        self.root.to_owned()
                    };
                    format!("{}\n", root.display())
                }
                ["rev-parse", spec] if *spec == format!("{REVISION}^{{commit}}") => {
                    let oid = if self.fault == Fault::OtherCommit {
                        HOST
                    } else {
                        REVISION
                    };
                    format!("{oid}\n")
                }
                ["write-tree", "--prefix=tools/"] => {
                    let oid = if self.fault == Fault::OtherIndex {
                        HOST
                    } else {
                        TREE
                    };
                    format!("{oid}\n")
                }
                ["rev-parse", spec] if *spec == format!("{REVISION}:tools") => format!("{TREE}\n"),
                ["diff", "--cached", "--name-only", HOST, "--", paths @ ..] => {
                    assert_eq!(paths, PINS);
                    if self.fault == Fault::StagedPin {
                        format!("{}\n", PINS[1])
                    } else {
                        String::new()
                    }
                }
                ["ls-tree", "-rz", REVISION, "--", "tools"] => {
                    format!("100644 blob {EMPTY}\t{TOOL}\0")
                }
                ["ls-tree", "-rz", HOST, "--", paths @ ..] => {
                    assert_eq!(paths, PINS);
                    if self.fault == Fault::MissingPin {
                        pins.pop();
                    }
                    pins.iter()
                        .map(|name| format!("100644 blob {EMPTY}\t{name}\0"))
                        .collect()
                }
                ["hash-object", "--no-filters", "--", names @ ..] => {
                    assert!(names == [TOOL] || names == pins.as_slice(), "{names:?}");
                    if self.fault == Fault::GitError {
                        return Err("mock hash-object failed".into());
                    }
                    let mut hashes = String::new();
                    for name in names {
                        let oid = match fs::read(self.root.join(name))?.as_slice() {
                            b"" => EMPTY,
                            b"hello\n" => HELLO,
                            _ => panic!("unexpected mock blob {name}"),
                        };
                        hashes.push_str(oid);
                        hashes.push('\n');
                    }
                    hashes
                }
                _ => panic!("unexpected Git arguments {args:?}"),
            };
            Ok(reply.into_bytes())
        }

        fn apply(&self, _: &[u8]) -> Result<()> {
            panic!("identity must not apply patches")
        }
    }

    fn checkout() -> Result<TempDir> {
        let temp = tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join(".git"))?;
        fs::write(root.join(".git/HEAD"), format!("{HOST}\n"))?;
        fs::write(root.join(MARKER), format!("{REVISION}\n"))?;
        for name in PINS.iter().copied().chain([TOOL]) {
            let file = root.join(name);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, b"")?;
        }
        Ok(temp)
    }

    fn check(root: &Path, fault: Fault) -> Result<()> {
        identity(root, &MockGit { root, fault }, HOST, REVISION)
    }

    #[test]
    fn accepts_matching_checkout_and_rejects_git_disagreement() -> Result<()> {
        let temp = checkout()?;
        let root = temp.path().canonicalize()?;
        check(&root, Fault::None)?;
        for (fault, reason) in [
            (Fault::OtherRoot, "source mismatch"),
            (Fault::OtherCommit, "source mismatch"),
            (Fault::OtherIndex, "source mismatch"),
            (Fault::StagedPin, "staged producer change"),
            (Fault::MissingPin, "incomplete producer inputs"),
            (Fault::GitError, "mock hash-object failed"),
        ] {
            let error = check(&root, fault).unwrap_err();
            assert!(error.to_string().contains(reason), "{fault:?}: {error}");
        }
        Ok(())
    }

    #[test]
    fn rejects_changed_detached_head_or_marker_until_restored() -> Result<()> {
        let temp = checkout()?;
        let root = temp.path().canonicalize()?;
        for (name, expected, other) in [(".git/HEAD", HOST, REVISION), (MARKER, REVISION, HOST)] {
            let file = root.join(name);
            fs::write(&file, format!("{other}\n"))?;
            let error = check(&root, Fault::None).unwrap_err();
            assert!(error.to_string().contains("source mismatch"), "{error}");
            fs::write(file, format!("{expected}\n"))?;
            check(&root, Fault::None)?;
        }
        Ok(())
    }

    #[test]
    fn rejects_changed_bytes_mode_and_link_for_tools_and_host_pins() -> Result<()> {
        let temp = checkout()?;
        let root = temp.path().canonicalize()?;
        for name in [TOOL, PINS[1]] {
            let file = root.join(name);
            fs::write(&file, b"hello\n")?;
            let error = check(&root, Fault::None).unwrap_err();
            assert!(error.to_string().contains("source differs"), "{error}");
            fs::write(&file, b"")?;
            let original = fs::metadata(&file)?.permissions();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
            let error = check(&root, Fault::None).unwrap_err();
            assert!(error.to_string().contains("wrong type or mode"), "{error}");
            fs::set_permissions(&file, original)?;
            fs::remove_file(&file)?;
            symlink(root.join("Makefile"), &file)?;
            let error = check(&root, Fault::None).unwrap_err();
            assert!(error.to_string().contains("wrong type or mode"), "{error}");
            fs::remove_file(&file)?;
            fs::write(file, b"")?;
            check(&root, Fault::None)?;
        }
        Ok(())
    }
}
