//! Run the real selector with a native stand-in at its Git process boundary.
use roxmltree::Document;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const PROJECT: &str =
    "tools/tests/StrataLint.InstructionContract.Tests/StrataLint.InstructionContract.Tests.csproj";
const ASSEMBLY: &str = "StrataLint.InstructionContract.Tests";
const SKILL: &str = "skills/formal-thinking-and-answer/SKILL.md";
const BATCH: &str = "scripts/agent/batch_pr.sh";
const AGENTS: &str = "project-tests/instruction-tools";
const TRACKED: &str = "CodexFormalAnswerAnchorsResolveToTrackedTheorems";
const WORKTREE: &str = "WorktreeDisciplineDoesNotRequireCommittedBlobBeforeDeposit";
const VALID: &str = "repository.ReadCurrent() 只改工作树、不自动提交";
const ANCHORS: &str =
    "## Method anchors\n\n- `a` - `D5/M.lean`\n\n## Self anchors\n\n- `b` - `D5/M.lean`\n";

fn git(mode: &str) -> ! {
    assert_eq!(
        env::args().skip(1).collect::<Vec<_>>(),
        ["ls-files", "--stage", "-z"]
    );
    assert_eq!(io::stdin().read(&mut [0]).unwrap(), 0);
    fs::write("called", mode).unwrap();
    if mode == "wait" {
        fs::write(env::var_os("READY").unwrap(), process::id().to_string()).unwrap();
        std::thread::sleep(Duration::from_secs(5));
        process::exit(3)
    }
    let valid = b"100644 abc 0\tD5/M.lean\0";
    let (data, error, status): (&[u8], &[u8], i32) = match mode {
        "ok" => (valid, b"\xff", 0),
        "absent" => (b"", b"", 0),
        "failed" => (valid, b"  cannot enumerate  ", 45),
        "empty" => (valid, b"", 1),
        "non-utf8" => (valid, b"\xfa", 1),
        "inside" => (b"100644 abc 0\tD5/\xff\0", b"\xfa", 3),
        "outside" => (b"100644 abc 0\tZ/\xfe\0", b"\xfa", 3),
        "metadata" => (b"fault\0", b"\xfa", 5),
        "partial" => (b"100644 abc 0\tx", b"\xfa", 5),
        "duplicate" => (b"100644 abc 0\tz\x00100644 abc 0\tz\0", b"\xfa", 5),
        "conflict" => (b"100644 abc 1\tz\0", b"\xfa", 5),
        _ => panic!("unexpected Git call"),
    };
    io::stdout().write_all(data).unwrap();
    io::stderr().write_all(error).unwrap();
    process::exit(status)
}

fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) {
    let p = path.as_ref();
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}
struct Fixture {
    root: PathBuf,
    binary: PathBuf,
    results: PathBuf,
}
impl Fixture {
    fn run(&self, filter: &str, mode: &str, code: i32, total: usize, failed: usize) -> String {
        let dir = tempfile::tempdir_in(&self.results).unwrap();
        let mut cmd = Command::new(&self.binary);
        cmd.env_clear()
            .env("TMPDIR", &self.results)
            .env("TEST_RESULTS_DIRECTORY", dir.path())
            .env("PATH", self.binary.parent().unwrap())
            .env("GIT_REPLY", mode)
            .current_dir(&self.root)
            .args(["project-test", PROJECT]);
        if !filter.is_empty() {
            cmd.args(["--filter", filter]);
        }
        // Redirect diagnostics to a file so the full failing suite cannot fill a pipe.
        let log = dir.path().join("diagnostics");
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(fs::File::create(&log).unwrap())
            .spawn()
            .unwrap();
        if child
            .wait_timeout(Duration::from_secs(15))
            .unwrap()
            .is_none()
        {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("stalled: {filter}");
        }
        let out = child.wait_with_output().unwrap();
        let error = fs::read_to_string(&log).unwrap();
        assert_eq!(out.status.code(), Some(code), "{filter} {error}");
        let reports = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|f| {
                let p = f.unwrap().path();
                p.is_dir().then(|| p.join("canonical.trx"))
            })
            .collect::<Vec<_>>();
        assert_eq!(reports.len(), 1);
        let xml = fs::read_to_string(&reports[0]).unwrap();
        let doc = Document::parse(&xml).unwrap();
        let rows = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "UnitTestResult")
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), total);
        assert_eq!(
            rows.iter()
                .filter(|r| r.attribute("outcome") == Some("Failed"))
                .count(),
            failed,
            "{error}"
        );
        if code == 0 {
            assert!(error.is_empty());
            assert_eq!(
                String::from_utf8(out.stdout).unwrap(),
                format!(
                    "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={ASSEMBLY} evidence=trx executed=1\n"
                )
            );
        } else {
            assert!(out.stdout.is_empty());
        }
        if filter.is_empty() {
            // Names only. Both retained manifests in host run 48574634123
            // contain this sorted, newline-joined set, including display truncation.
            let mut names = rows
                .iter()
                .map(|r| r.attribute("testName").unwrap())
                .collect::<Vec<_>>();
            names.sort();
            let digest = Sha256::digest(names.join("\n"));
            let hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(
                hash,
                "cdc6528d62c3ecf945662af61e2ecc09f8339f1f062a2b9fef4c17d7c31796b0"
            );
        }
        error
    }
    fn git_cases(&self) {
        let root = &self.root;
        write(root.join(SKILL), ANCHORS);
        let module = root.join("D5/M.lean");
        let valid = "theorem a\n\ntheorem\tb.\n";
        write(&module, valid);
        self.run(TRACKED, "ok", 0, 1, 0);
        assert_eq!(fs::read_to_string(root.join("called")).unwrap(), "ok");
        write(root.join("Meta/tools-release.json"), "{}");
        for (mode, reason) in [
            ("inside", "[FF]"),
            ("outside", "[FE]"),
            ("non-utf8", "[FA]"),
            ("metadata", "invalid metadata"),
            ("partial", "unterminated entry"),
            ("conflict", "unmerged or duplicate"),
            ("duplicate", "unmerged or duplicate"),
            ("failed", "cannot enumerate"),
            ("empty", "git ls-files --stage failed"),
            ("ok", "Missing sha256"),
        ] {
            let error = self.run(TRACKED, mode, 1, 1, 1);
            assert!(error.contains(reason), "{mode}: {error}");
            if mode != "non-utf8" {
                assert!(!error.contains("[FA]"));
            }
        }
        fs::remove_file(root.join("Meta/tools-release.json")).unwrap();
        self.run(TRACKED, "absent", 1, 1, 1);
        for suffix in ["Word", "_", "0", "'"] {
            write(&module, format!("theorem a{suffix}\ntheorem b"));
            self.run(TRACKED, "ok", 1, 1, 1);
        }
        write(&module, valid);
        write(
            root.join(SKILL),
            ANCHORS.replace("`b` - `D5/M.lean`", "`b`"),
        );
        self.run(TRACKED, "ok", 1, 1, 1);
        write(root.join(SKILL), ANCHORS);
        self.run(TRACKED, "ok", 0, 1, 0);
    }
    fn interrupted_query(&self) {
        use rustix::process::{Pid, Signal, kill_process_group, test_kill_process};
        use std::os::unix::process::{CommandExt, ExitStatusExt};
        use std::time::Instant;

        let dir = tempfile::tempdir_in(&self.results).unwrap();
        let ready = dir.path().join("git.pid");
        let mut child = Command::new(&self.binary)
            .env_clear()
            .env("PATH", self.binary.parent().unwrap())
            .env("TEST_RESULTS_DIRECTORY", dir.path())
            .env("GIT_REPLY", "wait")
            .env("READY", &ready)
            .current_dir(&self.root)
            .args(["project-test", PROJECT, "--filter", TRACKED])
            .process_group(0)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let git = loop {
            if let Ok(bytes) = fs::read_to_string(&ready)
                && let Ok(pid) = bytes.parse::<i32>()
            {
                break Pid::from_raw(pid).unwrap();
            }
            if Instant::now() >= deadline || child.try_wait().unwrap().is_some() {
                let _ = child.kill();
                let _ = child.wait();
                panic!("Git peer did not start");
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        kill_process_group(Pid::from_raw(child.id() as i32).unwrap(), Signal::TERM).unwrap();
        let Some(status) = child.wait_timeout(Duration::from_secs(3)).unwrap() else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("selector did not reclaim Git");
        };
        assert_eq!(status.signal(), Some(signal_hook::consts::SIGTERM));
        assert_eq!(test_kill_process(git), Err(rustix::io::Errno::SRCH));
        assert!(
            fs::read_dir(dir.path()).unwrap().all(|e| !e
                .unwrap()
                .path()
                .join("canonical.trx")
                .exists())
        );
        self.run(TRACKED, "ok", 0, 1, 0);
    }
    fn documents(&self) {
        let skill = self.root.join(SKILL);
        let authority = "CodexFormalAnswerOutcomeAuthorityIsSingleAndStructurallyTotal";
        let original = "## 5. Settle outcomes and freeze the answer register\n\nFirst-match\n\n1. foo\n2. **otherwise**\n";
        for text in [
            original.repeat(2),
            original.replace("otherwise", "otherwiseSuffix"),
            original.replace("First-match", "first"),
            format!(
                "{original}\n## Decision matrix\n\n| Rule | Effect |\n| --- | --- |\n| a | b |"
            ),
            format!("~~~\n{original}~~~"),
        ] {
            write(&skill, text);
            self.run(authority, "never", 1, 1, 1);
        }
        for (first, failures) in [
            ("first&#32;matching", 1),
            ("first&nbsp;matching", 1),
            ("fir&#115;t matching", 1),
            ("first&copy; matching", 0),
            ("first&#x20;matching", 1),
            ("first\u{a0}matching", 0),
            (r"first\&copy; matching", 1),
            ("first`&copy;` matching", 1),
            ("first&unknown; matching", 1),
            ("first<https://example.org> matching", 0),
            ("**first&copy; matching**", 0),
        ] {
            write(&skill, original.replace("First-match", first));
            self.run(authority, "never", failures as i32, 1, failures);
        }
        for (cells, failures) in [
            ("| other | wise |\n   | --- | --- |\n   | . | . |", 1),
            (
                "| state | action |\n   | --- | --- |\n   | otherwise | open |",
                0,
            ),
        ] {
            write(
                &skill,
                original.replace("**otherwise**", &format!("default\n\n   {cells}")),
            );
            self.run(authority, "never", failures as i32, 1, failures);
        }
        write(&skill, original);
        self.run(authority, "never", 0, 1, 0);
        let conversation = "CodexFormalAnswerDefinesConversationContract";
        let valid = "## Conversation contract\n\n1. `plain`\n2. `show-work` `record`\n3. `in-repository` `D5/` `make lean` `tracked-S`\n";
        for text in [
            valid.replace("`plain`", "plain"),
            valid
                .replace("`record`", "")
                .replace("`D5/`", "`D5/` `record`"),
            valid.replace("`show-work`", "`Show-work`"),
            valid.replace("3.", "    1."),
            valid.replace("2.", "## Next\n\n2."),
        ] {
            write(&skill, text);
            self.run(conversation, "never", 1, 1, 1);
        }
        write(&skill, valid);
        self.run(conversation, "never", 0, 1, 0);
    }
    fn agent_cases(&self) {
        let root = &self.root;
        let script = self.binary.parent().unwrap().join(AGENTS).join(BATCH);
        let filter = "BatchDepositLaneDocumentsFourArtifacts";
        let required = "每条四件(Lean / scribe.cs / md / 冻结条目)";
        write(&script, [required.as_bytes(), b"\xff"].concat());
        write(root.join("tools").join(BATCH), "");
        write(root.join("Meta/tools-release.json"), "{}");
        self.run(filter, "never", 0, 1, 0);
        write(root.join("tools/Makefile"), "");
        self.run(filter, "never", 1, 1, 1);
        write(root.join("tools").join(BATCH), required);
        write(&script, "");
        self.run(filter, "never", 0, 1, 0);
        fs::remove_file(root.join("Meta/tools-release.json")).unwrap();
        self.run(filter, "never", 1, 1, 1);
        write(&script, [required.as_bytes(), b"\xff"].concat());
        self.run(filter, "never", 0, 1, 0);
    }
}
fn main() {
    if env::args().nth(1).as_deref() == Some("ls-files") {
        git(&env::var("GIT_REPLY").unwrap())
    }
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let f = Fixture {
        root: base.join("checkout"),
        binary: base.join("bin/trureturing-admission"),
        results: base.join("results"),
    };
    for path in [&f.root, &f.results, f.binary.parent().unwrap()] {
        fs::create_dir(path).unwrap();
    }
    fs::copy(env!("CARGO_BIN_EXE_trureturing-admission"), &f.binary).unwrap();
    symlink(env::current_exe().unwrap(), base.join("bin/git")).unwrap();
    f.run("NoSuchMethod", "never", 2, 0, 0);
    f.run("", "never", 1, 49, 33);
    let guide = f.root.join("CLAUDE.md");
    write(&guide, [b"\xff".as_slice(), VALID.as_bytes()].concat());
    f.run(WORKTREE, "never", 0, 1, 0);
    write(&guide, "other");
    assert!(
        f.run(WORKTREE, "never", 1, 1, 1)
            .contains("repository.ReadCurrent()")
    );
    write(&guide, VALID);
    f.run(WORKTREE, "never", 0, 1, 0);
    assert!(!f.root.join("called").exists());
    f.documents();
    f.agent_cases();
    f.git_cases();
    f.interrupted_query();
    println!("instruction-contract command, identities, owners, index and recovery passed");
}
