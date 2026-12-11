#[path = "research_search/carriers.rs"]
mod carriers;
#[path = "research_search/events.rs"]
mod events;

use events::Signals;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use std::{env, fs, io};
use trureturing_ci_detect::policy::{SearchRetry, search_retry};

const BRIEF: &str = "trureturing-search-brief";
const SECTIONS: &str = "trureturing-scribe-search-sections";
const BROKER: &str = carriers::BROKER;
const USAGE: &str = "trureturing-research-search [--repo PATH] ID TRACK [WINDOW]";

struct Failure(i32, String);
type Result<T> = std::result::Result<T, Failure>;
fn error(code: i32, kind: &str, detail: impl std::fmt::Display) -> Failure {
    Failure(code, format!("PIPELINE_{kind} {detail}"))
}
impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        error(16, "IO_ERROR", e)
    }
}
fn var(key: &str) -> Option<OsString> {
    env::var_os(key).filter(|s| !s.is_empty())
}
fn file(path: &Path) -> Result<()> {
    if path.is_file() && File::open(path).is_ok() {
        Ok(())
    } else {
        Err(error(11, "INPUT_MISSING", path.display()))
    }
}
fn need(program: &str) -> Result<()> {
    if env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|d| {
        fs::metadata(d.join(program))
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }) {
        Ok(())
    } else {
        Err(error(12, "TOOL_MISSING", program))
    }
}
fn name(value: &str) -> Result<()> {
    if !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        Ok(())
    } else {
        Err(error(13, "INVALID_NAME", value))
    }
}
fn number(key: &str, fallback: u64) -> Result<u64> {
    let Some(value) = var(key) else {
        return Ok(fallback);
    };
    let invalid = || {
        error(
            13,
            "INVALID_INPUT",
            format!("{key} must be a nonnegative integer"),
        )
    };
    value
        .to_str()
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(invalid)?
        .parse()
        .map_err(|_| invalid())
}
fn git(path: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(error(16, "MAIN_CHECKOUT", "cannot read first worktree"));
    }
    Ok(out.stdout)
}
fn main_tree(repo: &Path) -> Result<PathBuf> {
    let data = git(repo, &["worktree", "list", "--porcelain", "-z"])?;
    let first = data
        .split(|&b| b == 0)
        .next()
        .and_then(|s| s.strip_prefix(b"worktree "))
        .ok_or_else(|| error(16, "MAIN_CHECKOUT", "cannot read first worktree"))?;
    let main = PathBuf::from(OsStr::from_bytes(first));
    if !main.is_dir() || git(&main, &["rev-parse", "--is-bare-repository"])? != b"false\n" {
        return Err(error(
            11,
            "MAIN_CHECKOUT",
            "first worktree is not a non-bare checkout",
        ));
    }
    Ok(main)
}
fn mise(scope: &Path, tool: &str, exe: &str) -> Command {
    let mut cmd = Command::new("mise");
    cmd.arg("-C")
        .arg(scope)
        .arg("exec")
        .arg(format!("http:{tool}"))
        .arg("--")
        .arg(exe);
    cmd
}
struct Job {
    main: PathBuf,
    repo: PathBuf,
    scratch: PathBuf,
    state: PathBuf,
    brief: PathBuf,
    out: PathBuf,
    logs: PathBuf,
    selection: PathBuf,
    exclusions: PathBuf,
    rounds: u64,
    seconds: u64,
    prefix: String,
}
impl Job {
    fn child(&self, cmd: &mut Command) {
        cmd.env("OP_STATE", &self.state)
            .env("OP_SCRATCH", &self.scratch)
            .env("OP_NAME_PREFIX", &self.prefix);
    }
    fn read(repo: PathBuf, id: &str, track: &str, window: &str) -> Result<Self> {
        let prefix = env::var("OP_NAME_PREFIX").unwrap_or_default();
        if !prefix.is_empty() {
            name(&prefix)?;
        }
        let rounds = number("OP_LOCK_ROUNDS", 120)?;
        let seconds = number("OP_POLL_SECONDS", 30)?;
        let scratch = var("OP_SCRATCH")
            .map(PathBuf::from)
            .ok_or_else(|| error(11, "INPUT_MISSING", "OP_SCRATCH"))?;
        for dir in ["briefs", "results", "logs", "preset", "waiters"] {
            fs::create_dir_all(scratch.join(dir))
                .map_err(|_| error(16, "IO_ERROR", "OP_SCRATCH"))?;
        }
        let scratch = scratch.canonicalize()?;
        let state = if let Some(state) = var("OP_STATE") {
            PathBuf::from(state)
        } else {
            let base = var("XDG_STATE_HOME")
                .map(PathBuf::from)
                .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".local/state")))
                .ok_or_else(|| error(16, "IO_ERROR", "OP_STATE"))?;
            base.join("trureturing-op")
        };
        let state = std::path::absolute(state)?;
        need("gh")?;
        name(id)?;
        if !matches!(track, "quick" | "deep") {
            return Err(error(13, "INVALID_INPUT", "TRACK must be quick or deep"));
        }
        if !window.is_empty() {
            if track != "quick" {
                return Err(error(13, "INVALID_INPUT", "WINDOW applies only to quick"));
            }
            if !matches!(window.len(), 4 | 9)
                || !window
                    .split('-')
                    .all(|v| v.len() == 4 && v.bytes().all(|b| b.is_ascii_digit()))
            {
                return Err(error(
                    13,
                    "INVALID_INPUT",
                    "WINDOW must be YYMM or YYMM-YYMM",
                ));
            }
        }
        let input = |key, base| {
            std::path::absolute(
                var(key)
                    .map(PathBuf::from)
                    .unwrap_or_else(|| scratch.join("briefs").join(base)),
            )
        };
        let selection = input("OP_SEARCH_SELECTION", "search-selection-block.md")?;
        let exclusions = input("OP_SEARCH_EXCLUSIONS", "search-exclusions-compact.md")?;
        file(&selection)?;
        file(&exclusions)?;
        file(&repo.join(".config/mise/conf.d/search-brief.toml"))?;
        need("mise")?;
        file(&repo.join("Meta/search-sections/mise.toml"))?;
        let main = main_tree(&repo)?;
        file(&main.join(".config/mise/conf.d/nyx-broker.toml"))?;
        let base = format!("gptpro-search-{id}");
        Ok(Self {
            main,
            repo,
            state,
            brief: scratch.join("briefs").join(format!("{base}.md")),
            out: scratch.join("results").join(format!("{base}.out")),
            logs: scratch.join("logs").join(base),
            scratch,
            selection,
            exclusions,
            rounds,
            seconds,
            prefix,
        })
    }
    fn render(&self, signals: &Signals, id: &str, track: &str, window: &str) -> Result<i32> {
        let mut renderer = mise(&self.repo, BRIEF, BRIEF);
        renderer
            .arg(format!("nyxid-oracle:{}gptpro-search-{id}", self.prefix))
            .arg(&self.brief)
            .arg(track);
        if !window.is_empty() {
            renderer.arg(window);
        }
        self.child(&mut renderer);
        let code = signals.run(&mut renderer)?;
        if code != 0 {
            return Ok(code);
        }
        let mut sections = mise(
            &self.repo.join("Meta/search-sections"),
            SECTIONS,
            "trureturing-scribe",
        );
        sections
            .arg("search-sections")
            .arg(&self.selection)
            .arg(&self.exclusions);
        self.child(&mut sections);
        let output = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.brief)
            .map_err(|_| error(16, "IO_ERROR", "brief"))?;
        sections.stdout(output);
        if signals.run(&mut sections)? != 0 {
            return Err(error(16, "IO_ERROR", "brief"));
        }
        let bytes = self.brief.metadata()?.len();
        #[cfg(target_os = "macos")]
        println!("BRIEF_BYTES {bytes:>8}");
        #[cfg(target_os = "linux")]
        println!("BRIEF_BYTES {bytes}");
        Ok(0)
    }

    fn deadline(&self, rounds: u64) -> Result<Instant> {
        let now = Instant::now();
        now.checked_add(Duration::from_secs(self.seconds.saturating_mul(rounds)))
            .ok_or_else(|| error(13, "INVALID_INPUT", "lock time budget is too large"))
    }
    fn claim(&self, signals: &Signals) -> Result<Lock> {
        let path = self.state.join("gptpro.lock");
        let timeout = || error(15, "LOCK_TIMEOUT", "gptpro.lock");
        if self.rounds == 0 {
            return Err(timeout());
        }
        fs::create_dir_all(&self.state).map_err(|_| error(16, "IO_ERROR", "OP_STATE"))?;
        let deadline = self.deadline(self.rounds)?;
        loop {
            // Subscribe before mkdir so a release between the attempt and wait is observed.
            let watch = events::Directory::new(&self.state)?;
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Lock(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
            if Instant::now() >= deadline || !signals.wait(&watch.event, Some(deadline))? {
                return Err(timeout());
            }
        }
    }
    fn drain(&self, signals: &Signals) -> Result<()> {
        let deadline = self.deadline(self.rounds.saturating_sub(1))?;
        let busy = || error(15, "BROKER_BUSY", "active GPT Pro request");
        while let Some(pid) =
            carriers::active().map_err(|_| error(16, "PROCESS_LIST_FAILED", "ps"))?
        {
            if Instant::now() >= deadline {
                return Err(busy());
            }
            if let Some(fd) = events::process_exit(pid)?
                && !signals.wait(&fd, Some(deadline))?
            {
                return Err(busy());
            }
        }
        Ok(())
    }
    fn request(&self, signals: &Signals, log: &File) -> Result<i32> {
        file(&self.brief)?;
        let lock = self.claim(signals)?;
        self.drain(signals)?;
        let dir = lock.0.join("broker");
        let executable = dir.join(BROKER);
        let profile = self.main.join(".config/mise/conf.d/nyx-broker.toml");
        file(&profile)?;
        let mut install = Command::new("mise");
        install
            .arg("--quiet")
            .arg("-C")
            .arg(&self.main)
            .arg("install-into")
            .arg(format!("http:{BROKER}"))
            .arg(&dir);
        self.child(&mut install);
        install.stdout(log.try_clone()?).stderr(log.try_clone()?);
        if signals.run(&mut install)? != 0 {
            return Err(error(16, "BROKER_SELECTION_FAILED", profile.display()));
        }
        if !executable
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        {
            return Err(error(16, "BROKER_SELECTION_FAILED", executable.display()));
        }
        let mut broker = Command::new(executable);
        broker
            .arg("ask")
            .arg(&self.brief)
            .arg(&self.out)
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?);
        self.child(&mut broker);
        Ok(signals.run(&mut broker)?)
    }
    fn attempt(&self, signals: &Signals, log_name: &str) -> Result<i32> {
        let path = self.logs.with_added_extension(log_name);
        let mut log = File::create(&path)?;
        let code = match self.request(signals, &log) {
            Ok(code) => code,
            Err(e) => {
                if signals.signal() == 0 {
                    writeln!(log, "{}", e.1)?;
                }
                e.0
            }
        };
        let contents = fs::read(path)?;
        if !contents.is_empty() {
            let end = contents.strip_suffix(b"\n").unwrap_or(&contents);
            let start = end.iter().rposition(|&b| b == b'\n').map_or(0, |n| n + 1);
            io::stdout().write_all(&contents[start..])?;
        }
        if signals.signal() != 0 {
            return Ok(128 + signals.signal());
        }
        Ok(code)
    }

    fn archive(&self, suffix: &str) -> Result<()> {
        let parent = self.out.parent().unwrap();
        let failed = parent.join("failed");
        fs::create_dir_all(&failed).map_err(|_| error(16, "IO_ERROR", "failed"))?;
        let basename = self.out.file_name().unwrap().as_bytes();
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(rest) = name.as_bytes().strip_prefix(basename) else {
                continue;
            };
            if (!rest.is_empty() && !rest.starts_with(b".")) || !entry.path().is_file() {
                continue;
            }
            fs::rename(
                entry.path(),
                failed.join(&name).with_added_extension(suffix),
            )
            .map_err(|_| error(16, "IO_ERROR", "archive"))?;
        }
        Ok(())
    }
    fn deliver(&self, signals: &Signals) -> Result<i32> {
        let mut code = self.attempt(signals, "log")?;
        let mut first = true;
        let mut quota = 0;
        loop {
            let diagnostic = if code == 1 {
                fs::read(self.out.with_added_extension("stderr")).unwrap_or_default()
            } else {
                Vec::new()
            };
            let has = |needle: &[u8]| diagnostic.windows(needle.len()).any(|s| s == needle);
            let empty_eof = has(b"unexpected EOF during chunk size line")
                && !self
                    .out
                    .with_added_extension("stream")
                    .metadata()
                    .is_ok_and(|m| m.len() > 0);
            let log =
                match search_retry(code, first, empty_eof, has(b"oracle_quota_exceeded"), quota) {
                    SearchRetry::Stop => break,
                    SearchRetry::EmptyEof => {
                        self.archive("try1")?;
                        println!("NYX_RETRY transport-eof-empty-stream");
                        "retry.log".into()
                    }
                    SearchRetry::Quota(n) => {
                        quota = n;
                        self.archive(&format!("quota{n}"))?;
                        println!("NYX_RETRY quota-exceeded wait=600 attempt={n}");
                        let waited = signals.run(Command::new("sleep").arg("600"))?;
                        if waited != 0 {
                            code = waited;
                            break;
                        }
                        format!("quota{n}.log")
                    }
                };
            first = false;
            code = self.attempt(signals, &log)?;
        }
        println!("{}", if code == 0 { "NYX_OK" } else { "NYX_FAIL" });
        Ok(code)
    }
}

struct Lock(PathBuf);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.join("broker"));
        let _ = fs::remove_dir(&self.0);
    }
}

fn run(signals: &Signals) -> Result<i32> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (repo, args) = if args.first().is_some_and(|s| s == "--repo") {
        let Some(path) = args.get(1) else {
            return Err(error(10, "USAGE", USAGE));
        };
        (Some(PathBuf::from(path)), &args[2..])
    } else {
        (None, &args[..])
    };
    if !(2..=3).contains(&args.len()) {
        return Err(error(10, "USAGE", USAGE));
    }
    need("git")?;
    let repo = match repo {
        Some(p) => p.canonicalize()?,
        None => {
            let path = git(Path::new("."), &["rev-parse", "--show-toplevel"])?;
            PathBuf::from(OsStr::from_bytes(path.strip_suffix(b"\n").unwrap_or(&path)))
        }
    };
    let id = args[0]
        .to_str()
        .ok_or_else(|| error(13, "INVALID_NAME", args[0].to_string_lossy()))?;
    let track = args[1].to_str().unwrap_or("?");
    let window = args.get(2).map_or("", |s| s.to_str().unwrap_or("?"));
    let job = Job::read(repo, id, track, window)?;
    let code = job.render(signals, id, track, window)?;
    if code != 0 {
        return Ok(code);
    }
    job.deliver(signals)
}

fn main() -> ExitCode {
    let signals = match Signals::new() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("PIPELINE_IO_ERROR {e}");
            return ExitCode::from(16);
        }
    };
    let result = run(&signals);
    let code = if signals.signal() != 0 {
        128 + signals.signal()
    } else {
        match result {
            Ok(n) => n,
            Err(e) => {
                eprintln!("{}", e.1);
                e.0
            }
        }
    };
    ExitCode::from(code as u8)
}
