mod carriers;
mod events;
pub use events::Signals;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Write;
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use std::{env, fs, io};
const BROKER: &str = carriers::BROKER;
pub struct Failure(pub i32, pub String);
pub type Result<T> = std::result::Result<T, Failure>;
pub fn error(code: i32, kind: &str, detail: impl std::fmt::Display) -> Failure {
    Failure(code, format!("PIPELINE_{kind} {detail}"))
}
impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        error(16, "IO_ERROR", e)
    }
}
pub fn var(key: &str) -> Option<OsString> {
    env::var_os(key).filter(|s| !s.is_empty())
}
pub fn file(path: &Path) -> Result<()> {
    if path.is_file() && File::open(path).is_ok() {
        Ok(())
    } else {
        Err(error(11, "INPUT_MISSING", path.display()))
    }
}
pub fn need(program: &str) -> Result<()> {
    if env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|d| {
        fs::metadata(d.join(program))
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }) {
        Ok(())
    } else {
        Err(error(12, "TOOL_MISSING", program))
    }
}
pub fn name(value: &str) -> Result<()> {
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
pub fn main_tree(repo: &Path) -> Result<PathBuf> {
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
pub fn checkout(repo: Option<PathBuf>) -> Result<PathBuf> {
    need("git")?;
    let repo = match repo {
        Some(p) => p.canonicalize()?,
        None => {
            let path = git(Path::new("."), &["rev-parse", "--show-toplevel"])?;
            PathBuf::from(OsStr::from_bytes(path.strip_suffix(b"\n").unwrap_or(&path)))
        }
    };
    Ok(repo)
}
pub struct Host {
    pub repo: PathBuf,
    pub scratch: PathBuf,
    state: PathBuf,
    rounds: u64,
    seconds: u64,
    pub prefix: String,
}
impl Host {
    pub fn open(repo: PathBuf) -> Result<Self> {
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
        Ok(Self {
            repo,
            scratch,
            state,
            rounds,
            seconds,
            prefix,
        })
    }
    pub fn child(&self, cmd: &mut Command) {
        cmd.env("OP_STATE", &self.state)
            .env("OP_SCRATCH", &self.scratch)
            .env("OP_NAME_PREFIX", &self.prefix);
    }
    fn deadline(&self, rounds: u64) -> Result<Instant> {
        let now = Instant::now();
        now.checked_add(Duration::from_secs(self.seconds.saturating_mul(rounds)))
            .ok_or_else(|| error(13, "INVALID_INPUT", "lock time budget is too large"))
    }
    pub fn claim(&self, signals: &Signals, directory: &Path, name: &str) -> Result<Lock> {
        let path = directory.join(name);
        let timeout = || error(15, "LOCK_TIMEOUT", name);
        if self.rounds == 0 {
            return Err(timeout());
        }
        let deadline = self.deadline(self.rounds)?;
        loop {
            // Subscribe before mkdir so a release between the attempt and wait is observed.
            let watch = events::Directory::new(directory)?;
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
    fn request(
        &self,
        signals: &Signals,
        main: &Path,
        brief: &Path,
        out: &Path,
        log: &File,
    ) -> Result<i32> {
        file(brief)?;
        fs::create_dir_all(&self.state).map_err(|_| error(16, "IO_ERROR", "OP_STATE"))?;
        let lock = self.claim(signals, &self.state, "gptpro.lock")?;
        self.drain(signals)?;
        let installed = BrokerInstall(lock.0.join("broker"));
        let dir = &installed.0;
        let executable = dir.join(BROKER);
        let profile = main.join(".config/mise/conf.d/nyx-broker.toml");
        file(&profile)?;
        need("mise")?;
        let mut install = Command::new("mise");
        install
            .arg("--quiet")
            .arg("-C")
            .arg(main)
            .arg("install-into")
            .arg(format!("http:{BROKER}"))
            .arg(dir);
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
            .arg(brief)
            .arg(out)
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?);
        self.child(&mut broker);
        Ok(signals.run(&mut broker)?)
    }
    pub fn ask(
        &self,
        signals: &Signals,
        main: &Path,
        brief: &Path,
        out: &Path,
        path: &Path,
    ) -> Result<i32> {
        let mut log = File::create(path)?;
        let code = match self.request(signals, main, brief, out, &log) {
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
}

pub struct Lock(PathBuf);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}
struct BrokerInstall(PathBuf);
impl Drop for BrokerInstall {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn execute(run: fn(&Signals) -> Result<i32>) -> ExitCode {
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
