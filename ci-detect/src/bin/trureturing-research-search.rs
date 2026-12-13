use std::fs::OpenOptions;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};
use trureturing_ci_detect::policy::{SearchRetry, search_retry};
use trureturing_ci_detect::research_broker::{
    Host, Result, Signals, checkout, error, execute, file, main_tree, name, need, var,
};
const BRIEF: &str = "trureturing-search-brief";
const SECTIONS: &str = "trureturing-scribe-search-sections";
const USAGE: &str = "trureturing-research-search [--repo PATH] ID TRACK [WINDOW]";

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
    host: Host,
    main: PathBuf,
    brief: PathBuf,
    out: PathBuf,
    logs: PathBuf,
    selection: PathBuf,
    exclusions: PathBuf,
}
impl Job {
    fn read(repo: PathBuf, id: &str, track: &str, window: &str) -> Result<Self> {
        let host = Host::open(repo)?;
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
                    .unwrap_or_else(|| host.scratch.join("briefs").join(base)),
            )
        };
        let selection = input("OP_SEARCH_SELECTION", "search-selection-block.md")?;
        let exclusions = input("OP_SEARCH_EXCLUSIONS", "search-exclusions-compact.md")?;
        file(&selection)?;
        file(&exclusions)?;
        file(&host.repo.join(".config/mise/conf.d/search-brief.toml"))?;
        need("mise")?;
        file(&host.repo.join("Meta/search-sections/mise.toml"))?;
        let main = main_tree(&host.repo)?;
        file(&main.join(".config/mise/conf.d/nyx-broker.toml"))?;
        let base = format!("gptpro-search-{id}");
        Ok(Self {
            main,
            brief: host.scratch.join("briefs").join(format!("{base}.md")),
            out: host.scratch.join("results").join(format!("{base}.out")),
            logs: host.scratch.join("logs").join(base),
            host,
            selection,
            exclusions,
        })
    }
    fn render(&self, signals: &Signals, id: &str, track: &str, window: &str) -> Result<i32> {
        let mut renderer = mise(&self.host.repo, BRIEF, BRIEF);
        renderer
            .arg(format!(
                "nyxid-oracle:{}gptpro-search-{id}",
                self.host.prefix
            ))
            .arg(&self.brief)
            .arg(track);
        if !window.is_empty() {
            renderer.arg(window);
        }
        self.host.child(&mut renderer);
        let code = signals.run(&mut renderer)?;
        if code != 0 {
            return Ok(code);
        }
        let mut sections = mise(
            &self.host.repo.join("Meta/search-sections"),
            SECTIONS,
            "trureturing-scribe",
        );
        sections
            .arg("search-sections")
            .arg(&self.selection)
            .arg(&self.exclusions);
        self.host.child(&mut sections);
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

    fn attempt(&self, signals: &Signals, log_name: &str) -> Result<i32> {
        self.host.ask(
            signals,
            &self.main,
            &self.brief,
            &self.out,
            &self.logs.with_added_extension(log_name),
        )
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
    let repo = checkout(repo)?;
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
    execute(run)
}
