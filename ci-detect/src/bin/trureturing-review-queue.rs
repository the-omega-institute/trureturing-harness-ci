use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, io};
use trureturing_ci_detect::policy::review_queue_prefix;
use trureturing_ci_detect::research_broker::{
    Host, Result, Signals, checkout, error, execute, file, main_tree, name, var,
};

fn head(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut file = BufReader::new(File::open(path).map_err(|_| error(16, "IO_ERROR", "queue"))?);
    file.read_until(b'\n', &mut bytes)
        .map_err(|_| error(16, "IO_ERROR", "queue"))?;
    Ok(bytes)
}
fn numeric(key: &str, value: &str) -> Result<()> {
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err(error(
            13,
            "INVALID_INPUT",
            format!("{key} must be a nonnegative integer"),
        ))
    }
}
struct Row<'a> {
    lane: &'a str,
    role: &'a str,
    round: &'a str,
    pr: &'a str,
}
impl<'a> Row<'a> {
    fn parse(text: &'a str) -> Result<Self> {
        // Bash read with its default IFS separates space and tab inside a single line.
        let mut words = text.split([' ', '\t']).filter(|word| !word.is_empty());
        let (Some(lane), Some(role), Some(round), Some(pr), None) = (
            words.next(),
            words.next(),
            words.next(),
            words.next(),
            words.next(),
        ) else {
            return Err(error(13, "INVALID_QUEUE_LINE", text));
        };
        name(lane)?;
        name(role)?;
        numeric("ROUND", round)?;
        numeric("PR", pr)?;
        Ok(Self {
            lane,
            role,
            round,
            pr,
        })
    }
}
fn acknowledge(path: &Path, delivered: &[u8], code: i32) -> Result<()> {
    let mut input = BufReader::new(File::open(path)?);
    let mut current = Vec::new();
    input.read_until(b'\n', &mut current)?;
    if !review_queue_prefix(code, &current, delivered) {
        return Err(error(16, "IO_ERROR", "queue head changed"));
    }
    // Reopen the queue after delivery so rows appended during the request survive.
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut remaining = tempfile::NamedTempFile::new_in(dir)?;
    remaining
        .as_file()
        .set_permissions(input.get_ref().metadata()?.permissions())?;
    io::copy(&mut input, &mut remaining)?;
    remaining.flush()?;
    remaining
        .persist(path)
        .map_err(|_| error(16, "IO_ERROR", "queue"))?;
    Ok(())
}
fn run(signals: &Signals) -> Result<i32> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let repo = match args.as_slice() {
        [] => None,
        [flag, path] if flag == "--repo" => Some(PathBuf::from(path)),
        _ => return Err(error(10, "USAGE", "gptpro-queue.sh")),
    };
    let host = Host::open(checkout(repo)?)?;
    let queue = var("OP_GPTPRO_QUEUE")
        .map(PathBuf::from)
        .unwrap_or_else(|| host.scratch.join("gptpro-queue.txt"));
    file(&queue)?;
    let main = main_tree(&host.repo)?;
    file(&main.join(".config/mise/conf.d/nyx-broker.toml"))?;
    let prepare = var("OP_REVIEW_PREPARE").map(PathBuf::from);
    if let Some(path) = &prepare {
        file(path)?;
        if path.metadata()?.permissions().mode() & 0o111 == 0 {
            return Err(error(11, "NOT_EXECUTABLE", path.display()));
        }
    }
    let _lock = host.claim(signals, &host.scratch, "gptpro-queue.lock")?;
    loop {
        let bytes = head(&queue)?;
        let line = bytes.strip_suffix(b"\n").unwrap_or(&bytes);
        if line.is_empty() {
            println!("QUEUE_EMPTY");
            return Ok(0);
        }
        let text = std::str::from_utf8(line)
            .map_err(|_| error(13, "INVALID_QUEUE_LINE", String::from_utf8_lossy(line)))?;
        let Row {
            lane,
            role,
            round,
            pr,
        } = Row::parse(text)?;
        let base = format!("review-{lane}-{role}");
        let brief = host.scratch.join("briefs").join(format!("{base}.md"));
        let output = host
            .scratch
            .join("results")
            .join(format!("{base}-r{round}.out"));
        let log = host
            .scratch
            .join("logs")
            .join(format!("{base}-r{round}.log"));
        if let Some(exe) = &prepare {
            let mut command = Command::new(exe);
            command.args([lane, role, round, pr]).arg(&brief);
            host.child(&mut command);
            if signals.run(&mut command)? != 0 {
                return Err(error(16, "REVIEW_PREPARE_FAILED", format!("{lane} {role}")));
            }
        }
        file(&brief)?;
        println!("QUEUE_RUN {text}");
        let code = host.ask(signals, &main, &brief, &output, &log)?;
        println!("QUEUE_DONE {text} rc={code}");
        if code != 0 {
            return Ok(code);
        }
        acknowledge(&queue, &bytes, code)?;
        println!("NYX_SEAT_OK");
    }
}
fn main() -> ExitCode {
    execute(run)
}
