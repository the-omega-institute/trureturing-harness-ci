//! The Git and adapter doubles inspect the filesystem at each command boundary.
use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

const READER: &str = "test_linked_reader_materializes_pinned_sources_with_offline_origin";
const REV: &str = "0123456789012345678901234567890123456789";
const GIT: &str = "/original path/git";
const ORDER: [&str; 9] = [
    "test_cancelled_waiter_leaves_holder_and_next_waiter_intact",
    "test_failed_build_preserves_status_and_releases_waiter",
    READER,
    "test_main_and_linked_worktrees_wait_across_all_build_phases",
    "test_missing_git_identity_fails_before_producer",
    "test_skip_lock_does_not_block_other_builds_during_any_package_phase",
    "test_skip_lock_runs_while_another_build_holds_lock_without_releasing_it",
    "test_terminated_build_releases_waiter",
    "test_unrelated_repositories_build_independently",
];

struct Fixture {
    repo: PathBuf,
    setup: Double,
    scratch: Vec<PathBuf>,
    step: usize,
    fail: Option<usize>,
    bad_revision: bool,
    source: Option<&'static [u8]>,
    products: bool,
    restricted: Option<(&'static str, u32)>,
    starts: usize,
}

impl Fixture {
    fn new(repo: &Path) -> Self {
        Self {
            repo: repo.canonicalize().unwrap(),
            setup: Double::default(),
            scratch: vec![],
            step: 0,
            fail: None,
            bad_revision: false,
            source: Some(b"def dep := 1\n"),
            products: false,
            restricted: None,
            starts: 0,
        }
    }

    fn invoke(&mut self, name: Option<&str>, code: u8) -> String {
        let args = args(&self.repo, name.unwrap_or_default());
        let mut out = Vec::new();
        let n = if name.is_some() { 5 } else { 3 };
        let result = run(args.into_iter().take(n), self, &mut out);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(result, code, "{text}");
        assert!(self.scratch.iter().all(|p| !p.exists()));
        text
    }
}

impl Commands for Fixture {
    type Leader = Group;
    type Input = Input;
    type Output = Output;

    fn reader_git(&self, repo: &Path) -> io::Result<PathBuf> {
        assert_eq!(repo, self.repo);
        assert_eq!(self.step, 6);
        Ok(GIT.into())
    }

    fn capture(&mut self, cmd: &mut Command) -> io::Result<std::process::Output> {
        let args = cmd.get_args().collect::<Vec<_>>();
        let dir = cmd.get_current_dir().unwrap();
        if cmd.get_program() == "git" {
            assert_eq!(dir, self.repo);
            assert_eq!(args[0], "-C");
            let target = Path::new(args[1]);
            if target.ends_with("main checkout") {
                if !target.starts_with(&self.setup.dir) || self.scratch.is_empty() {
                    assert!(self.scratch.iter().all(|p| !p.exists()));
                    self.scratch.push(target.parent().unwrap().to_owned());
                    self.setup = Double::default();
                }
                return self.setup.capture(cmd);
            }
            if target.ends_with("other repository") {
                assert_eq!(args[2..], ["init", "--quiet"]);
                return Ok(captured(0));
            }
        }
        let root = &self.setup.dir;
        let donor = root.join("main checkout/.lake/packages/dep");
        let linked = root.join("worktree one");
        let reader = linked.join(".lake/packages/dep");
        assert_eq!(self.setup.git.len(), 5);
        self.step += 1;
        let mut output = captured(0);
        if self.step <= 6 {
            let dest = if matches!(self.step, 2 | 6) {
                &reader
            } else {
                &donor
            };
            assert_eq!(cmd.get_program(), "git");
            assert_eq!(args[1], dest);
            assert!(dest.is_dir());
            match self.step {
                1 | 2 => assert_eq!(args[2..], ["init", "--quiet"]),
                3 => assert_eq!(args[2..], ["add", "Dep.lean"]),
                4 => assert_eq!(
                    args[2..],
                    [
                        "-c",
                        "user.name=Fixture",
                        "-c",
                        "user.email=fixture@example.invalid",
                        "commit",
                        "--quiet",
                        "--no-gpg-sign",
                        "-m",
                        "dep",
                    ]
                ),
                5 => {
                    assert_eq!(args[2..], ["rev-parse", "HEAD"]);
                    output.stdout = if self.bad_revision {
                        vec![0xff]
                    } else {
                        format!(" \t{REV}\r\n").into_bytes()
                    };
                }
                6 => assert_eq!(
                    args[2..],
                    ["remote", "add", "origin", "https://unreachable.invalid/dep"]
                ),
                _ => unreachable!(),
            }
            if (3..=5).contains(&self.step) {
                assert_eq!(fs::read(donor.join("Dep.lean"))?, b"def dep := 1\n");
                assert!(!donor.join(".lake").exists());
            }
        } else {
            assert_eq!(cmd.get_program(), linked.join(ADAPTER));
            assert_eq!(dir, reader);
            let env = cmd.get_envs().collect::<HashMap<_, _>>();
            for (key, expected) in [
                ("STRATALINT_LEAN_READER_GIT", GIT),
                ("GIT_ALLOW_PROTOCOL", "file"),
                ("FULL_BUILD", "1"),
                ("STRATALINT_LEAN_PRODUCER_DLL", ""),
                ("STRATALINT_LEAN_CACHE_DONOR_REPOSITORY", ""),
            ] {
                assert_eq!(env[OsStr::new(key)].unwrap(), expected);
            }
            for key in [
                "MAKEFLAGS",
                "MFLAGS",
                "MAKELEVEL",
                "GIT_DIR",
                "GIT_COMMON_DIR",
                "GIT_WORK_TREE",
                "LEAN_SKIP_LOCK",
            ] {
                assert_eq!(env[OsStr::new(key)], None);
            }
            assert_eq!(
                env::split_paths(env[OsStr::new("PATH")].unwrap())
                    .next()
                    .unwrap(),
                root.join("bin")
            );
            match self.step {
                7 => assert_eq!(
                    args,
                    [
                        "fetch",
                        "--tags",
                        "--force",
                        "--filter=tree:0",
                        "origin",
                        REV
                    ]
                ),
                8 => assert_eq!(args, ["checkout", "--detach", REV]),
                9 => {
                    assert_eq!(args, ["remote", "prune", "origin"]);
                    // Materialize only at the last command to detect an early read.
                    if let Some(text) = self.source {
                        fs::write(reader.join("Dep.lean"), text)?;
                    }
                    if self.products {
                        fs::create_dir(reader.join(".lake"))?;
                    }
                    if let Some((name, mode)) = self.restricted {
                        let nested = reader.join(name);
                        fs::create_dir_all(&nested)?;
                        fs::write(nested.join("orphan"), b"inside")?;
                        symlink(&self.repo, nested.join("outside"))?;
                        symlink(&nested, nested.join("loop"))?;
                        fs::hard_link(self.repo.join("Makefile"), nested.join("file"))?;
                        fs::set_permissions(nested, fs::Permissions::from_mode(mode))?;
                    }
                }
                _ => panic!("unexpected adapter call"),
            }
            output.stdout = vec![0xff];
            output.stderr = b"private adapter diagnostic".to_vec();
        }
        if self.step >= 6 {
            assert_eq!(fs::read(donor.join("Dep.lean"))?, b"def dep := 2\n");
            assert!(fs::read(donor.join(".lake/build/Dep.olean"))?.is_empty());
        }
        if self.fail == Some(self.step) {
            output.status = ExitStatus::from_raw(37 << 8);
        }
        Ok(output)
    }

    fn start(&mut self, cmd: Command) -> io::Result<Session<Group, Input, Output>> {
        self.starts += 1;
        if cmd.get_current_dir().unwrap().ends_with("not a repository") {
            return self.setup.start(cmd);
        }
        // Stop each interactive case at its first assertion. One cleanup
        // failure must not stop discovery or displace that assertion.
        self.setup.output = b"unexpected\n";
        if self.starts == 1 {
            self.setup.kill = Err(libc::EPERM);
        }
        Ok(self.setup.session())
    }
}

#[test]
fn reader_cleanup_recovers_private_directories_without_changing_link_targets() {
    let repo = checkout(true);
    let witness = repo.path().join("witness");
    fs::write(&witness, b"untouched").unwrap();
    let makefile = repo.path().join("Makefile");
    fs::set_permissions(&makefile, fs::Permissions::from_mode(0o444)).unwrap();
    let original = repo.path().metadata().unwrap().permissions();
    fs::set_permissions(repo.path(), fs::Permissions::from_mode(0o555)).unwrap();
    for restricted in [Some((".git/nested", 0o555)), Some((".git/nested", 0)), None] {
        let mut mock = Fixture::new(repo.path());
        mock.restricted = restricted;
        let text = mock.invoke(Some(READER), 0);
        assert_eq!(mock.step, 9);
        assert!(text.ends_with("\nOK\n"));
        assert_eq!(fs::read(&witness).unwrap(), b"untouched");
        assert_eq!(
            makefile.metadata().unwrap().permissions().mode() & 0o777,
            0o444
        );
        assert_eq!(
            repo.path().metadata().unwrap().permissions().mode() & 0o777,
            0o555
        );
    }
    fs::set_permissions(repo.path(), original).unwrap();
}

#[test]
fn reader_cleanup_does_not_displace_an_adapter_error_in_the_suite() {
    let repo = checkout(false);
    let mut mock = Fixture::new(repo.path());
    mock.restricted = Some((".git/nested", 0o555));
    mock.fail = Some(9);
    let text = mock.invoke(None, 1);
    assert_eq!((mock.scratch.len(), mock.step, mock.starts), (9, 9, 8));
    assert_eq!(text.matches("non-zero exit status 37").count(), 1);
    // The first build's group cleanup and the adapter each failed once.
    assert!(text.ends_with("FAILED (failures=7, errors=2)\n"));
}

fn private_tree(parent: &Path) -> (tempfile::TempDir, nix::dir::Dir) {
    let dir = tempfile::tempdir_in(parent).unwrap();
    let root = nix::dir::Dir::open(
        dir.path(),
        nix::fcntl::OFlag::O_DIRECTORY | nix::fcntl::OFlag::O_CLOEXEC,
        nix::sys::stat::Mode::empty(),
    )
    .unwrap();
    (dir, root)
}

#[test]
fn cleanup_reports_permanent_denial_without_changing_the_parent() {
    let parent = tempfile::tempdir().unwrap();
    let (dir, root) = private_tree(parent.path());
    let original = parent.path().metadata().unwrap().permissions();
    fs::set_permissions(parent.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let denied = nix::unistd::access(parent.path(), nix::unistd::AccessFlags::W_OK).is_err();
    let result = fixture::cleanup(dir, root);
    let mode = parent.path().metadata().unwrap().permissions().mode();
    fs::set_permissions(parent.path(), original).unwrap();
    assert_eq!(mode & 0o777, 0o555);
    if denied {
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    } else {
        // A privileged process can remove the directory despite the mode.
        result.unwrap();
    }
}

#[test]
fn cleanup_rejects_a_replaced_root_and_leaves_the_replacement_alone() {
    let parent = tempfile::tempdir().unwrap();
    let (dir, root) = private_tree(parent.path());
    let path = dir.path().to_owned();
    fs::rename(&path, parent.path().join("moved")).unwrap();
    fs::create_dir(&path).unwrap();
    fs::write(path.join("keep"), b"outside").unwrap();
    let error = fixture::cleanup(dir, root).unwrap_err();
    assert!(error.to_string().contains("replaced"));
    assert_eq!(fs::read(path.join("keep")).unwrap(), b"outside");
}

#[test]
fn reader_cleanup_preserves_only_the_product_failure_and_then_recovers() {
    let repo = checkout(true);
    let mut mock = Fixture::new(repo.path());
    mock.restricted = Some((".lake", 0o555));
    let text = mock.invoke(Some(READER), 1);
    assert!(text.contains("AssertionError: True is not false"));
    assert!(text.ends_with("FAILED (failures=1)\n"));
    assert!(!text.contains("ERROR"));
    Fixture::new(repo.path()).invoke(Some(READER), 0);
}

#[test]
fn reader_materializes_only_the_revision_and_accepts_text_newlines() {
    let repo = checkout(true);
    for source in [
        &b"def dep := 1\n"[..],
        b"def dep := 1\r\n",
        b"def dep := 1\r",
    ] {
        let mut mock = Fixture::new(repo.path());
        mock.source = Some(source);
        let text = mock.invoke(Some(READER), 0);
        assert!(text.starts_with(&format!(
            "{READER} (lean_build_lock_contract.LeanBuildLockTests.{READER}) ... ok\n"
        )));
        assert!(text.ends_with("\n\nOK\n"));
        assert_eq!((mock.scratch.len(), mock.step, mock.starts), (1, 9, 0));
    }
}

#[test]
fn reader_stops_at_each_failed_command_without_leaking_private_output() {
    let repo = checkout(false);
    for step in 1..=9 {
        let mut mock = Fixture::new(repo.path());
        mock.fail = Some(step);
        let text = mock.invoke(Some(READER), 1);
        assert_eq!((mock.step, mock.starts), (step, 0));
        assert!(text.contains("subprocess.CalledProcessError: Command"));
        assert!(text.contains("returned non-zero exit status 37."));
        assert!(!text.contains("private adapter diagnostic"));
        assert!(text.ends_with("FAILED (errors=1)\n"));
    }
}

#[test]
fn revision_decode_precedes_status_and_dirtying_the_donor() {
    let repo = checkout(false);
    for fail in [None, Some(5)] {
        let mut mock = Fixture::new(repo.path());
        mock.bad_revision = true;
        mock.fail = fail;
        let text = mock.invoke(Some(READER), 1);
        assert_eq!(mock.step, 5);
        assert!(text.contains("UnicodeDecodeError:"));
        assert!(!text.contains("CalledProcessError"));
    }
}

#[test]
fn source_errors_and_mismatches_precede_product_checks() {
    let repo = checkout(false);
    for (source, detail, count) in [
        (None, "FileNotFoundError:", "errors=1"),
        (Some(&b"\xff"[..]), "UnicodeDecodeError:", "errors=1"),
        (
            Some(&b"def dep := 2\n"[..]),
            "'def dep := 1\\n' != 'def dep := 2\\n'",
            "failures=1",
        ),
        (
            Some(&b"def dep := 1"[..]),
            "'def dep := 1\\n' != 'def dep := 1'",
            "failures=1",
        ),
        (
            Some(&b"def dep := 1\n"[..]),
            "True is not false",
            "failures=1",
        ),
    ] {
        let mut mock = Fixture::new(repo.path());
        mock.source = source;
        mock.products = true;
        let text = mock.invoke(Some(READER), 1);
        assert!(text.contains(detail), "{text}");
        assert_eq!(
            text.contains("True is not false"),
            detail == "True is not false"
        );
        assert!(text.ends_with(&format!("FAILED ({count})\n")));
    }
}

#[test]
fn extra_reader_lines_do_not_hide_the_pinned_line_in_the_difference() {
    let repo = checkout(false);
    let mut mock = Fixture::new(repo.path());
    mock.source = Some(b"before\ndef dep := 1\nafter\n");
    let text = mock.invoke(Some(READER), 1);
    assert!(text.contains("\n+ before\n  def dep := 1\n+ after\n"));
    assert!(text.ends_with("FAILED (failures=1)\n"));
}

#[test]
fn a_closed_status_pipe_stops_the_suite_before_the_next_checkout() {
    let _guard = FORK_GUARD.lock().unwrap();
    let (reader, writer) = io::pipe().unwrap();
    let mut out = ReaderLeaves(writer, Some(reader));
    let repo = checkout(false);
    let mut mock = Fixture::new(repo.path());
    let input = args(repo.path(), "").into_iter().take(3);
    assert_eq!(run(input, &mut mock, &mut out), 120);
    assert_eq!((mock.scratch.len(), mock.starts), (1, 1));
    assert!(mock.setup.trace.borrow().contains(&"killpg"));
    assert!(!mock.scratch[0].exists());
}

#[test]
fn nine_passes_have_one_success_summary_and_no_details() {
    let mut out = Vec::new();
    let mut summary = Summary::default();
    for name in ORDER {
        summary.record(&mut out, name, Report::default()).unwrap();
    }
    assert_eq!(summary.finish(&mut out, Duration::ZERO).unwrap(), 0);
    let expected = format!(
        "{}\n{DASH}\nRan 9 tests in 0.000s\n\nOK\n",
        "ok\n".repeat(9)
    );
    assert_eq!(out, expected.as_bytes());
}

#[test]
fn empty_and_omitted_names_run_fresh_cases_in_class_order_with_one_summary() {
    let repo = checkout(false);
    for case in [None, Some("")] {
        let mut mock = Fixture::new(repo.path());
        mock.fail = Some(9);
        let text = mock.invoke(case, 1);
        assert_eq!((mock.scratch.len(), mock.step, mock.starts), (9, 9, 8));
        let mut lines = text.lines();
        for (index, name) in ORDER.into_iter().enumerate() {
            let status = match index {
                2 => "ERROR",
                4 => "ok",
                _ => "FAIL",
            };
            let label = format!("{name} (lean_build_lock_contract.LeanBuildLockTests.{name})");
            assert_eq!(lines.next().unwrap(), format!("{label} ... {status}"));
            if index == 0 {
                assert_eq!(lines.next().unwrap(), format!("{label} ... ERROR"));
            }
        }
        assert_eq!(lines.next(), Some(""));
        assert_eq!(text.matches("Ran ").count(), 1);
        assert!(text.contains("Ran 9 tests in "));
        assert!(text.ends_with("FAILED (failures=7, errors=2)\n"));
        assert!(text.find("PermissionError:").unwrap() < text.find("CalledProcessError:").unwrap());
        assert!(text.rfind("\nERROR: ").unwrap() < text.find("\nFAIL: ").unwrap());
    }
}

#[test]
fn unknown_method_is_one_loader_error_without_setup() {
    let repo = checkout(false);
    let mut mock = Fixture::new(repo.path());
    let text = mock.invoke(Some("test_absent"), 1);
    assert!(mock.scratch.is_empty());
    assert!(text.starts_with("test_absent (unittest.loader._FailedTest.test_absent) ... ERROR\n"));
    assert!(text.contains(
        "AttributeError: type object 'LeanBuildLockTests' has no attribute 'test_absent'"
    ));
    assert!(text.ends_with("FAILED (errors=1)\n"));
}

#[test]
fn git_lookup_uses_original_cwd_and_keeps_the_first_executable_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    fs::create_dir_all(repo.join("directory/git")).unwrap();
    fs::write(repo.join("git"), b"").unwrap();
    fs::create_dir(repo.join("bin")).unwrap();
    symlink("../git", repo.join("bin/git")).unwrap();
    let search = OsStr::new("directory:bin:");
    assert!(reader::find_git(repo, search).is_err());
    fs::set_permissions(repo.join("git"), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        reader::find_git(repo, search).unwrap(),
        Path::new("bin/git")
    );
}
