//! Present the findings of the selected native SL-030 candidate.
use serde::Deserialize;
use std::{
    env,
    ffi::{CString, OsStr, OsString},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::AsFd,
        unix::{ffi::OsStrExt, fs::MetadataExt, process::CommandExt},
    },
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
};
use trureturing_ci_detect::policy::judge_inputs::{self, Engine};
use wait_timeout::ChildExt;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BUILT: &str = "ci-detect/target/release/trureturing-judge-surface-engine";

// Preserve the caller's logical spelling, including a valid PWD symlink.
fn logical_directory(requested: &Path) -> io::Result<PathBuf> {
    let current = env::current_dir()?;
    let here = fs::metadata(&current)?;
    let base = env::var_os("PWD")
        .map(PathBuf::from)
        .filter(|dir| {
            dir.is_absolute()
                && fs::metadata(dir).is_ok_and(|m| (m.dev(), m.ino()) == (here.dev(), here.ino()))
        })
        .unwrap_or(current);
    let mut result = PathBuf::new();
    for part in base.join(requested).components() {
        match part {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            entry => result.push(entry.as_os_str()),
        }
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Record {
    Row { path: String, messages: Vec<String> },
    End { files: u64, findings: u64 },
}

#[derive(Default)]
struct Report {
    files: u64,
    findings: u64,
    complete: bool,
}

// Paths and parser messages can contain literal line breaks. Only the
// verified completion branch may start a REAL_SURFACE_RESULT line.
fn single_line(value: &str) -> String {
    value.replace('\r', "\\r").replace('\n', "\\n")
}

fn report(mut input: impl BufRead, output: &mut impl Write) -> Result<Report> {
    let mut result = Report::default();
    let mut previous = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(result);
        }
        if !line.ends_with('\n') || !line.trim_start().starts_with('{') {
            return Err("incomplete or invalid candidate record".into());
        }
        match serde_json::from_str(&line)? {
            Record::Row { path, messages } => {
                let units = path.encode_utf16().collect::<Vec<_>>();
                (result.files, result.findings) = judge_inputs::next_file(
                    result.files,
                    result.findings,
                    result.complete,
                    &previous,
                    &units,
                    messages.len() as u64,
                )
                .ok_or("unexpected or unordered candidate path")?;
                previous = units;
                for message in messages {
                    writeln!(
                        output,
                        "SL-030 {}: {}",
                        single_line(&path),
                        single_line(&message)
                    )?;
                }
                output.flush()?;
            }
            Record::End { files, findings } => {
                if !judge_inputs::finish_scan(
                    result.complete,
                    result.files,
                    result.findings,
                    files,
                    findings,
                ) {
                    return Err("duplicate or mismatched candidate counts".into());
                }
                result.complete = true;
            }
        }
    }
}

// Bound both a partial line with a live writer and a process that closes
// stdout early. The candidate normally needs only two bounded Git reads.
struct Stream<T>(T, Instant);

impl<T: Read + AsFd> Read for Stream<T> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        use rustix::event::{PollFd, PollFlags, poll};
        let mut fds = [PollFd::new(&self.0, PollFlags::IN)];
        let left = self.1.saturating_duration_since(Instant::now());
        let timeout = left.try_into().map_err(|_| io::ErrorKind::InvalidInput)?;
        if left.is_zero() || poll(&mut fds, Some(&timeout))? == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.0.read(bytes)
    }
}

fn scan(engine: &Path, root: &Path, output: &mut impl Write, budget: Duration) -> Result<u8> {
    // Use the selected image exactly. execvp can pass an unrecognized file
    // to a shell, even for an absolute path. Leave stderr inherited.
    let file = CString::new(engine.as_os_str().as_bytes())?;
    let tree = CString::new(root.as_os_str().as_bytes())?;
    let mut command = Command::new(engine);
    command.stdout(Stdio::piped());
    // SAFETY: the two owned strings outlive execv. The argv array is
    // null-terminated. Only async-signal-safe operations run after fork.
    unsafe {
        command.pre_exec(move || {
            let argv = [file.as_ptr(), tree.as_ptr(), std::ptr::null()];
            libc::execv(file.as_ptr(), argv.as_ptr());
            Err(io::Error::last_os_error())
        });
    }
    let mut child = command.spawn()?;
    let deadline = Instant::now() + budget;
    let outcome = (|| {
        let pipe = child.stdout.take().ok_or("missing candidate stream")?;
        let result = report(BufReader::new(Stream(pipe, deadline)), output)?;
        let status = child
            .wait_timeout(deadline.saturating_duration_since(Instant::now()))?
            .ok_or("candidate scan timed out")?;
        let Some(code) = judge_inputs::verdict(result.complete, status.success(), result.findings)
        else {
            return Err(if status.success() {
                "candidate did not report final counts".into()
            } else {
                format!("candidate Engine scan failed ({status})").into()
            });
        };
        writeln!(
            output,
            "REAL_SURFACE_RESULT files={} findings={}",
            result.files, result.findings
        )?;
        output.flush()?;
        Ok(code)
    })();
    if outcome.is_err() {
        let _ = child.kill();
        child.wait()?;
    }
    outcome
}

fn run(args: &[OsString]) -> Result<u8> {
    let (tree, supplied) = match args {
        [tree] => (tree, None),
        [tree, flag, path] if flag == "--engine" => (tree, Some(Path::new(path))),
        _ => return Err("usage: trureturing-judge-surface TREE [--engine PATH]".into()),
    };
    let root = logical_directory(Path::new(tree))?;
    if !root.is_dir() {
        return Err(format!("repository directory does not exist: {}", root.display()).into());
    }
    let built = root.join(BUILT);
    let explicit = supplied.is_some();
    let dll = |p: &Path| {
        p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(OsStr::new("dll")))
    };
    let choice = judge_inputs::select_engine(
        explicit,
        supplied.is_some_and(|p| !dll(p) && p.is_file()),
        !explicit && built.is_file(),
    );
    let path = match choice {
        Engine::Explicit => supplied.ok_or("missing explicit candidate")?,
        Engine::Built => &built,
        Engine::Missing => {
            match supplied {
                Some(p) if dll(p) => eprintln!(
                    "sl030-real-surface: DLLs are unsupported, select trureturing-judge-surface-engine"
                ),
                Some(p) => eprintln!(
                    "sl030-real-surface: selected candidate is missing: {}",
                    p.display()
                ),
                None => eprintln!(
                    "sl030-real-surface: no built candidate at {} (build trureturing-judge-surface-engine or use --engine PATH)",
                    built.display()
                ),
            }
            return Ok(64);
        }
    };
    let engine = fs::canonicalize(path)?;
    if dll(&engine) {
        eprintln!(
            "sl030-real-surface: DLLs are unsupported, select trureturing-judge-surface-engine"
        );
        return Ok(64);
    }
    // Selecting the driver itself would recursively select the default.
    let this = fs::metadata(env::current_exe()?)?;
    let candidate = fs::metadata(&engine)?;
    if (this.dev(), this.ino()) == (candidate.dev(), candidate.ino()) {
        return Err("the selected candidate is the driver itself".into());
    }
    // The standard stdout handle can turn EBADF into a successful write.
    let mut out = fs::File::from(io::stdout().as_fd().try_clone_to_owned()?);
    scan(&engine, &root, &mut out, Duration::from_secs(300))
}

fn main() -> ExitCode {
    match run(&env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(status) => ExitCode::from(status),
        Err(error) => {
            eprintln!("sl030-real-surface: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    #[test]
    fn partial_record_times_out_with_the_writer_still_open() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        writer.write_all(b"{").unwrap();
        let input = Stream(reader, Instant::now() + Duration::from_millis(30));
        let mut out = Vec::new();
        let error = report(BufReader::new(input), &mut out).err().unwrap();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::TimedOut
        );
        assert!(out.is_empty());
    }
}
