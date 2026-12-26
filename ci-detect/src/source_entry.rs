//! Native source prerequisites for the installed admission command.
mod archive;
mod capacity_audit;
mod changed;
mod delta;
mod dependencies;
mod frozen_record;
mod git;
mod managed_json;
mod manifest;
mod materials;
mod process;
mod reg;
mod registration;
mod render;
mod retired;
mod rules;
pub mod scoped;
mod scribe_syntax;
pub use scribe_syntax::ScribeSyntax;
mod snapshot;

use crate::{git_release::Changes, policy::source_catalog};
use snapshot::Snapshot;
use std::{ffi::OsString, io::Write, path::Path, sync::atomic::AtomicUsize, time::Instant};

type Result<T> = std::result::Result<T, String>;

pub use capacity_audit::capacity_audit;
pub use changed::read_changed_paths;
pub use git::{Prepared, fixture_files, fixture_files_typed, fixture_files_typed_cancellable};
pub use manifest::project::RepositoryConfiguration;

#[derive(Debug, PartialEq, Eq)]
pub enum FixtureError {
    Launch(String),
    Timeout(String),
    Invalid(String),
}

impl From<process::Failure> for FixtureError {
    fn from(failure: process::Failure) -> Self {
        if failure.timed_out {
            Self::Timeout(failure.detail)
        } else if failure.native_error.is_some() {
            Self::Launch(failure.detail)
        } else {
            Self::Invalid(failure.detail)
        }
    }
}

impl From<String> for FixtureError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

/// Inventory failures retain strict stderr decode provenance until the caller
/// chooses its reporting contract. The diagnostic has no exception prefix.
#[derive(Debug, PartialEq, Eq)]
pub enum FixtureInventoryError {
    Standard(FixtureError),
    DecoderFallback(String),
}

impl From<process::Failure> for FixtureInventoryError {
    fn from(failure: process::Failure) -> Self {
        Self::Standard(failure.into())
    }
}

impl From<String> for FixtureInventoryError {
    fn from(message: String) -> Self {
        Self::Standard(FixtureError::Invalid(message))
    }
}

/// Bound both output pipes of a fixture's setup command. The caller owns
/// command selection, isolation and the assertion on the exit status.
pub fn fixture_setup(
    root: &Path,
    command: std::process::Command,
    timeout: std::time::Duration,
    limit: usize,
) -> std::result::Result<i32, FixtureError> {
    setup_until(root, command, timeout, limit, None)
}

/// Run a fixture command under the caller's signal flag. A nonzero value
/// stops the owned Git process group and returns an error after cleanup.
pub fn fixture_setup_cancellable(
    root: &Path,
    command: std::process::Command,
    timeout: std::time::Duration,
    limit: usize,
    cancelled: &AtomicUsize,
) -> std::result::Result<i32, FixtureError> {
    setup_until(root, command, timeout, limit, Some(cancelled))
}

fn setup_until(
    root: &Path,
    command: std::process::Command,
    timeout: std::time::Duration,
    limit: usize,
    cancelled: Option<&AtomicUsize>,
) -> std::result::Result<i32, FixtureError> {
    process::run_fixture(
        root,
        || command,
        timeout,
        cancelled,
        process::Capture::Bounded(limit),
        |r| process::bounded(r, limit),
    )
    .map(|output| output.code)
    .map_err(FixtureError::from)
}

fn read_error(path: &Path, error: std::io::Error) -> String {
    use std::io::ErrorKind::*;
    let name = path.display();
    match error.kind() {
        NotFound if path.parent().is_some_and(Path::is_dir) => {
            format!("Could not find file '{name}'.")
        }
        NotFound | NotADirectory => format!("Could not find a part of the path '{name}'."),
        PermissionDenied | IsADirectory => format!("Access to the path '{name}' is denied."),
        _ => format!("{name}: {error}"),
    }
}

#[derive(Default)]
pub struct Output {
    pub exit: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

// The standard Rust console treats EBADF as a successful write. Admission
// must fail if a redirected descriptor is open only for reading.
struct ConsoleStream<F>(F);

impl<F: std::os::fd::AsFd> Write for ConsoleStream<F> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        rustix::io::write(&self.0, bytes).map_err(Into::into)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Output {
    /// Preserve the catalog bytes, diagnostic line endings and rule exit status.
    pub fn write_console(&self) -> i32 {
        self.write_to(
            ConsoleStream(std::io::stdout().lock()),
            ConsoleStream(std::io::stderr().lock()),
        )
    }

    fn write_to(&self, mut out: impl Write, mut err: impl Write) -> i32 {
        // Like the managed console, allow a reader to stop consuming either
        // stream without suppressing the other stream or changing the verdict.
        fn write(stream: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
            match stream.write_all(bytes) {
                Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
                result => result,
            }
        }
        if let Err(error) = write(&mut out, &self.stdout) {
            let message = if error.raw_os_error() == Some(rustix::io::Errno::BADF.raw_os_error()) {
                "Access to the path is denied.".to_owned()
            } else {
                error.to_string()
            };
            let _ = writeln!(err, "INFRASTRUCTURE_FAILURE output: {message}");
            return 2;
        }
        if write(&mut err, self.stderr.as_bytes()).is_err() {
            return 2;
        }
        self.exit
    }
}

struct Command<'a> {
    root: &'a Path,
    managed: &'a Path,
    base: &'a str,
    revision: String,
    changes: Changes,
    retired: Option<Vec<String>>,
    current: Snapshot,
    baseline: Option<Snapshot>,
    policy: Option<manifest::Policy>,
    observations: Vec<render::Diagnostic>,
    output: Option<Output>,
}

fn timed<T, E>(
    name: &str,
    action: impl FnOnce() -> std::result::Result<T, E>,
    blocked: impl FnOnce(&T) -> bool,
) -> std::result::Result<T, E> {
    let start = Instant::now();
    let result = action();
    let elapsed = start.elapsed();
    if elapsed.as_secs() >= 1 {
        let status = if result.as_ref().map(blocked).unwrap_or(true) {
            "failed"
        } else {
            "passed"
        };
        let _ = writeln!(
            std::io::stderr().lock(),
            "{}",
            serde_json::json!({"event":"gate_stage_timing","level":"information",
            "scope":"admission-check","stage":name,"status":status,"elapsed_seconds":elapsed.as_secs_f64()})
        );
    }
    result
}

impl Command<'_> {
    fn step(&mut self, step: u8) -> Result<()> {
        match step {
            1 => {
                self.current = timed(
                    "repository-read",
                    || snapshot::current(self.root, self.managed),
                    |_| false,
                )?
            }
            2 => {
                let prepared =
                    git::prepare_source(self.root, self.managed, self.base, &self.current)?;
                self.revision = prepared.revision;
                self.changes = prepared.changes;
                self.retired = prepared.retired;
            }
            3 => {
                self.baseline = Some(snapshot::baseline(
                    self.root,
                    self.managed,
                    &self.revision,
                    self.retired.as_deref(),
                )?)
            }
            4 => manifest::plane(
                &self.current,
                self.baseline.as_ref().ok_or("missing protected snapshot")?,
                &self.changes,
                &mut self.observations,
            )?,
            5 => self.current.decode()?,
            6 => self.policy = Some(manifest::load(&self.current)?),
            7 => {
                let stage = timed(
                    "source-prerequisite",
                    || {
                        if let Some(base) = &self.baseline {
                            base.decode()?;
                        }
                        rules::evaluate(
                            &self.current,
                            self.baseline.as_ref(),
                            &self.changes,
                            self.policy.as_ref().ok_or("missing repository policy")?,
                            self.managed,
                        )
                    },
                    |stage| stage.blocked(),
                )?;
                self.output = Some(render::completed(stage, &self.observations)?);
            }
            _ => return Err("unknown native source step".into()),
        }
        Ok(())
    }
}

impl source_catalog::SourceSteps for Command<'_> {
    fn visit(&mut self, step: u8) -> bool {
        if let Err(message) = self.step(step) {
            self.output = Some(render::failure(&self.observations, step == 4, message));
            return false;
        }
        true
    }
}

/// Arguments following check-source. Managed is the directory containing
/// the installed materials and native link checker.
pub fn check_source(root: &Path, managed: &Path, options: &[OsString]) -> Output {
    let steps = source_catalog::command(
        options.len(),
        options.first().is_some_and(|s| s == "--current"),
        options.get(1).is_some_and(|s| s == "--protected-base"),
    );
    if steps.is_empty() {
        return render::failure(
            &[],
            false,
            "USAGE: StrataLint check-source --current [--protected-base SHA]".into(),
        );
    }
    let mut command = Command {
        root,
        managed,
        base: options.get(2).and_then(|s| s.to_str()).unwrap_or_default(),
        revision: String::new(),
        changes: Changes::new(),
        retired: None,
        current: Snapshot::default(),
        baseline: None,
        policy: None,
        observations: vec![],
        output: None,
    };
    source_catalog::execute(&steps, &mut command);
    command
        .output
        .unwrap_or_else(|| render::failure(&[], false, "incomplete native source sequence".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_fixture_reaps_git_even_after_both_pipes_close() {
        use rustix::process::{Pid, WaitOptions, waitpid};
        use std::{
            os::unix::{net::UnixDatagram, process::CommandExt},
            process::{Command, Stdio},
            sync::atomic::Ordering,
            thread,
            time::Duration,
        };

        let current = thread::current();
        let test = current.name().unwrap();
        let command = |role: &str| {
            let mut cmd = Command::new(std::env::current_exe().unwrap());
            cmd.args(["--exact", test, role]);
            cmd
        };
        match std::env::args().next_back().as_deref() {
            Some("git-closed") => {
                panic!(
                    "{}",
                    command("git-blocked")
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .exec()
                );
            }
            Some("git-blocked") => {
                UnixDatagram::unbound()
                    .unwrap()
                    .send_to(&std::process::id().to_ne_bytes(), "ready")
                    .unwrap();
                thread::park_timeout(Duration::from_secs(12));
                std::process::exit(1);
            }
            #[cfg(target_os = "linux")]
            Some("git-helper") => {
                let socket = std::env::var_os("HELPER_READY").unwrap();
                std::fs::write("helper.pid", std::process::id().to_ne_bytes()).unwrap();
                UnixDatagram::unbound()
                    .unwrap()
                    .send_to(b"x", socket)
                    .unwrap();
                thread::sleep(Duration::from_secs(4));
                std::fs::write("late", b"escaped").unwrap();
                std::process::exit(0);
            }
            #[cfg(target_os = "linux")]
            Some(role @ ("git-term" | "git-hold" | "git-exit")) => {
                use rustix::process::{Signal, getpid, kill_process};
                let socket = UnixDatagram::bind(role).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut helper = command("git-helper");
                if role != "git-hold" {
                    helper.stdout(Stdio::null()).stderr(Stdio::null());
                }
                // The isolated driver adopts the helper after this leader exits.
                let _helper = helper.env("HELPER_READY", role).spawn().unwrap();
                socket.recv(&mut [0]).unwrap();
                if role == "git-term" {
                    kill_process(getpid(), Signal::TERM).unwrap();
                    thread::park_timeout(Duration::from_secs(3));
                    std::process::exit(1);
                }
                std::process::exit(0);
            }
            Some("git-ok") => std::process::exit(0),
            Some("git-driver") => {}
            _ => {
                // A relative socket name also works under long scratch paths.
                let temp = tempfile::tempdir().unwrap();
                let result = command("git-driver")
                    .current_dir(temp.path())
                    .output()
                    .unwrap();
                assert!(result.status.success(), "{result:?}");
                return;
            }
        }

        let root = Path::new(".");
        let ready = UnixDatagram::bind("ready").unwrap();
        ready
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let flag = AtomicUsize::new(2);
        let run = |role| {
            fixture_setup_cancellable(root, command(role), Duration::from_secs(10), 4096, &flag)
        };
        assert!(matches!(run("git-ok"), Err(FixtureError::Invalid(_))));
        assert!(
            fixture_files_typed_cancellable(root, || panic!("unexpected Git selection"), &flag)
                .is_err()
        );
        flag.store(0, Ordering::SeqCst);
        let during_selection = fixture_files_typed_cancellable(
            root,
            || {
                flag.store(2, Ordering::SeqCst);
                Command::new(root.join("missing"))
            },
            &flag,
        );
        assert!(matches!(
            during_selection,
            Err(FixtureInventoryError::Standard(FixtureError::Invalid(_)))
        ));
        for role in ["git-blocked", "git-closed"] {
            flag.store(0, Ordering::SeqCst);
            let pid = thread::scope(|scope| {
                let interrupt = scope.spawn(|| {
                    let mut bytes = [0; 4];
                    assert_eq!(ready.recv(&mut bytes).unwrap(), 4);
                    flag.store(15, Ordering::SeqCst);
                    Pid::from_raw(i32::from_ne_bytes(bytes)).unwrap()
                });
                assert!(matches!(run(role), Err(FixtureError::Invalid(_))));
                interrupt.join().unwrap()
            });
            assert!(matches!(
                waitpid(Some(pid), WaitOptions::NOHANG),
                Err(rustix::io::Errno::CHILD)
            ));
            assert_eq!(flag.swap(0, Ordering::SeqCst), 15);
            assert_eq!(run("git-ok"), Ok(0));
        }
        #[cfg(target_os = "linux")]
        {
            use rustix::process::{Signal, set_child_subreaper};
            set_child_subreaper(Some(Pid::INIT)).unwrap();
            for role in ["git-term", "git-hold", "git-exit"] {
                let result = if role == "git-term" {
                    run(role)
                } else {
                    fixture_setup(root, command(role), Duration::from_secs(1), 4096)
                };
                let bytes = std::fs::read("helper.pid").unwrap();
                let pid = Pid::from_raw(i32::from_ne_bytes(bytes.try_into().unwrap())).unwrap();
                let (_, status) = waitpid(Some(pid), WaitOptions::empty()).unwrap().unwrap();
                assert_eq!(status.terminating_signal(), Some(Signal::KILL.as_raw()));
                assert!(!root.join("late").exists());
                match role {
                    "git-term" => assert_eq!(result, Ok(128 + Signal::TERM.as_raw())),
                    "git-hold" => assert!(matches!(result, Err(FixtureError::Timeout(_)))),
                    _ => assert_eq!(result, Ok(0)),
                }
                assert_eq!(run("git-ok"), Ok(0));
            }
        }
    }

    #[derive(Default)]
    struct Recorder {
        fail: Option<u8>,
        seen: Vec<u8>,
    }
    impl source_catalog::SourceSteps for Recorder {
        fn visit(&mut self, step: u8) -> bool {
            self.seen.push(step);
            self.fail != Some(step)
        }
    }

    #[test]
    fn both_command_forms_stop_at_the_first_failure_and_can_run_again() {
        for (count, expected) in [(1, &[1, 5, 6, 7][..]), (3, &[1, 2, 3, 4, 5, 6, 7])] {
            let steps = source_catalog::command(count, true, count == 3);
            assert_eq!(steps, expected);
            for (i, &fail) in expected.iter().enumerate() {
                let mut reader = Recorder {
                    fail: Some(fail),
                    seen: vec![],
                };
                assert!(!source_catalog::execute(&steps, &mut reader));
                assert_eq!(reader.seen, expected[..=i]);
                reader.fail = None;
                assert!(source_catalog::execute(&steps, &mut reader));
                assert_eq!(reader.seen[i + 1..], *expected);
            }
        }
    }

    #[test]
    fn source_results_keep_both_streams_and_propagate_write_errors() {
        let result = Output {
            exit: 1,
            stdout: b"{\"diagnostics\":[]}\n".to_vec(),
            stderr: "SL-003 文件\n".into(),
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(result.write_to(&mut out, &mut err), 1);
        assert_eq!(out, result.stdout);
        assert_eq!(err, result.stderr.as_bytes());
        let mut empty = [];
        err.clear();
        assert_eq!(result.write_to(&mut empty[..], &mut err), 2);
        assert!(err.starts_with(b"INFRASTRUCTURE_FAILURE output: "));
        assert_eq!(result.write_to(std::io::sink(), &mut empty[..]), 2);
    }

    #[test]
    fn a_read_only_console_descriptor_cannot_accept_the_catalog() {
        let result = Output {
            exit: 0,
            stdout: b"{}\n".to_vec(),
            stderr: "diagnostic\n".into(),
        };
        let read_only = || ConsoleStream(std::fs::File::open("/dev/null").unwrap());
        let mut err = Vec::new();
        assert_eq!(result.write_to(read_only(), &mut err), 2);
        assert_eq!(
            err,
            b"INFRASTRUCTURE_FAILURE output: Access to the path is denied.\n"
        );
        assert_eq!(result.write_to(std::io::sink(), read_only()), 2);
    }

    #[test]
    fn a_closed_pipe_preserves_the_verdict_and_the_other_stream() {
        fn closed() -> std::io::PipeWriter {
            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            writer
        }
        for exit in 0..=2 {
            let result = Output {
                exit,
                stdout: b"{}\n".to_vec(),
                stderr: "diagnostic\n".into(),
            };
            let mut remaining = Vec::new();
            assert_eq!(result.write_to(closed(), &mut remaining), exit);
            assert_eq!(remaining, result.stderr.as_bytes());
            remaining.clear();
            assert_eq!(result.write_to(&mut remaining, closed()), exit);
            assert_eq!(remaining, result.stdout);
            assert_eq!(result.write_to(closed(), closed()), exit);
        }
    }

    #[test]
    fn source_preparation_and_changed_plane_precede_utf8_decoding() {
        let bad = "bad.txt";
        for (protected, touched, invalid_base, expected) in [
            (
                true,
                true,
                true,
                "INFRASTRUCTURE_FAILURE delta requires an explicit 40-hex base commit SHA\n",
            ),
            (
                false,
                false,
                false,
                "INFRASTRUCTURE_FAILURE Repository file must be strict UTF-8: bad.txt.\n",
            ),
            (true, true, false, "candidate FILEMAP is unavailable\n"),
            (
                true,
                false,
                false,
                "INFRASTRUCTURE_FAILURE Repository file must be strict UTF-8: bad.txt.\n",
            ),
        ] {
            let mut current = Snapshot::default();
            current.files.insert(
                bad.into(),
                snapshot::Entry {
                    body: Some(b"\xff".as_slice().into()),
                    mode: "100644",
                    identity: None,
                },
            );
            let mut command = Command {
                root: Path::new("unused"),
                managed: Path::new("unused"),
                base: if invalid_base {
                    "not-a-sha"
                } else {
                    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                },
                revision: String::new(),
                changes: if touched {
                    [(bad.to_owned(), 0)].into()
                } else {
                    Changes::new()
                },
                retired: None,
                current,
                baseline: protected.then(Snapshot::default),
                policy: None,
                observations: vec![],
                output: None,
            };
            // Only an invalid SHA may enter prepare here. It must fail before invoking Git.
            let steps = source_catalog::command(if protected { 3 } else { 1 }, true, protected);
            let start = steps
                .iter()
                .position(|&step| step >= if invalid_base { 2 } else { 4 })
                .unwrap();
            source_catalog::execute(&steps[start..], &mut command);
            let output = command.output.unwrap();
            assert_eq!(output.exit, 2);
            assert!(output.stdout.is_empty());
            assert_eq!(output.stderr, expected);
        }
    }

    #[test]
    fn large_source_catalog_preserves_observations_and_only_prints_escaped_blocks() {
        assert!(std::env::var_os("TRURETURING_CHECK_MATERIALS").is_none_or(|s| s.is_empty()));
        const RING: &str = "D5/S0/Carrier/Ring.lean";
        const BAD: &str = "unexpected/path\r\n::notice::fixture\n##[warning]fixture.txt";
        let mut current = Snapshot::default();
        let mut put = |path: &str, bytes: &[u8]| {
            current.files.insert(
                path.into(),
                snapshot::Entry {
                    body: Some(bytes.into()),
                    mode: "100644",
                    identity: None,
                },
            );
        };
        put("Meta/FILEMAP.toml", br#"schema_version=6
files=[
{pattern="**",exclude=["Meta/ci-checks.json","unexpected/**"],kind="truth",admission_plane="content",produced_by="none",consumed_by=["Lean"],verified_by=["lean-build"],artifact_id="none",runtime_disposition="committed-source"},
{pattern="Meta/ci-checks.json",kind="data",admission_plane="judge",produced_by="none",consumed_by=["reader"],verified_by=["repository-policy"],artifact_id="none",runtime_disposition="committed-source"}]
residence_policy={case_id="X",desired="x",known_violation_count=0,status="x"}
evidence.artifact_kinds.txt={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#);
        put(
            "Meta/domains.yaml",
            b"domains:\n  Carrier:\n    stratum: S0\n    definition: text\n",
        );
        put("Meta/ci-checks.json", br#"{"schema":"ci-check-input-registration-v2","checks":[{"id":"SL-003","materials":["tools/fixtures/**","D5/**"],"material_excludes":[]}]}"#);
        for i in 0..2200 {
            put(
                &format!("tools/fixtures/Group{}/Observation{i}.cs", i / 80),
                &[b'\n'; 801],
            );
        }
        put(RING, &[b'\n'; 1001]);
        put(BAD, b"invalid path\n");
        let policy = manifest::load(&current).unwrap();
        let stage = rules::evaluate(
            &current,
            None,
            &Changes::new(),
            &policy,
            Path::new("install/managed"),
        )
        .unwrap();
        let out = render::completed(stage, &[]).unwrap();
        assert_eq!(out.exit, 1);
        assert_eq!(
            out.stderr,
            format!(
                "SL-003 {RING}: artifact exceeds 1000 lines\nSL-000 unexpected/path ::notice::fixture ##\\u005Bwarning]fixture.txt: path must match exactly one FILEMAP entry; matches=0\n"
            )
        );
        assert!(
            std::str::from_utf8(&out.stdout)
                .unwrap()
                .encode_utf16()
                .count()
                > 402_979
        );
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let diagnostics = json["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 2202);
        assert_eq!(
            diagnostics
                .iter()
                .filter(|f| f["AdmissionEffect"] == 0)
                .count(),
            2200
        );
        assert!(diagnostics.iter().any(|f| f["Path"] == BAD));
    }

    #[test]
    fn bad_options_fail_before_repository_or_package_access() {
        for options in [
            &[][..],
            &["--current", "--protected-base"],
            &["--current", "--scope-base", "rev"],
            &["--CURRENT"],
            &["--delta", "--protected-base", "base"],
            &["--current", "--protected-base", "base", "--extra"],
        ] {
            let args: Vec<_> = options.iter().map(OsString::from).collect();
            let out = check_source(Path::new("missing"), Path::new("missing"), &args);
            assert_eq!(out.exit, 2);
            assert!(out.stdout.is_empty());
            assert_eq!(
                out.stderr,
                "INFRASTRUCTURE_FAILURE USAGE: StrataLint check-source --current [--protected-base SHA]\n"
            );
        }
    }

    #[test]
    fn repository_read_rejects_a_non_executable_git_before_path_lookup() {
        use rustix::{
            fs::{Access, access},
            io::Errno,
        };
        use std::fs;
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        let git = root.join("git");
        fs::write(&git, b"data").unwrap();
        let expected = match access(&git, Access::EXEC_OK) {
            Err(Errno::ACCESS) => "Permission denied",
            Err(Errno::PERM) => "Operation not permitted",
            other => panic!("expected denied execute access: {other:?}"),
        };
        assert!(check_source(&root, &root, &[]).stderr.contains("USAGE:"));
        let audit = capacity_audit(&root, Path::new("unread"));
        assert_eq!(audit.exit, 2);
        assert!(audit.stdout.is_empty());
        assert_eq!(
            audit.stderr,
            format!(
                "INFRASTRUCTURE_FAILURE capacity-audit: stage=index-enumeration An error occurred trying to start process '{}' with working directory '{}'. {expected}\n",
                git.display(),
                root.display()
            )
        );
        for args in [
            &["check-source", "--current"][..],
            &["check-source", "--current", "--protected-base", "HEAD"],
            &["check-current", "--changed-paths-from", "unread"],
            &[
                "check-current",
                "--scope-base",
                "HEAD",
                "--changed-paths-from",
                "unread",
            ],
            &[
                "check-delta",
                "--protected-base",
                "HEAD",
                "--changed-paths-from",
                "unread",
            ],
        ] {
            let opts: Vec<_> = args.iter().map(OsString::from).collect();
            let out = if args[0] == "check-source" {
                check_source(&root, &root, &opts[1..])
            } else {
                scoped::parse(&opts)
                    .unwrap()
                    .read_repository(&root, &root)
                    .err()
                    .unwrap()
            };
            assert_eq!(out.exit, 2);
            assert!(out.stdout.is_empty());
            assert_eq!(
                out.stderr,
                format!(
                    "INFRASTRUCTURE_FAILURE An error occurred trying to start process '{}' with working directory '{}'. {expected}\n",
                    git.display(),
                    root.display()
                )
            );
        }
    }

    #[test]
    fn git_preflight_does_not_resolve_programs_or_follow_links() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
        };
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let git = root.join("git");
        let preflight = || process::check_repository_git(root).unwrap();
        preflight();
        fs::create_dir(&git).unwrap();
        preflight();
        fs::remove_dir(&git).unwrap();
        fs::write(root.join("data"), b"plain").unwrap();
        symlink("data", &git).unwrap();
        preflight();
        fs::remove_file(&git).unwrap();
        fs::write(&git, b"").unwrap();
        fs::set_permissions(&git, fs::Permissions::from_mode(0o700)).unwrap();
        if rustix::fs::access(&git, rustix::fs::Access::EXEC_OK).is_ok() {
            preflight();
        }
        fs::remove_file(&git).unwrap();
        preflight();
    }
}
