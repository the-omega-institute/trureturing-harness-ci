mod policy;

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::ffi::OsStringExt;
use std::process::{Command, ExitCode, Stdio};

fn git(args: &[&OsStr]) -> io::Result<Vec<u8>> {
    let result = Command::new("git")
        .args(args)
        .stderr(Stdio::inherit())
        .output()?;
    if !result.status.success() {
        return Err(io::Error::other(format!(
            "git {} exited with {}",
            args[0].to_string_lossy(),
            result.status
        )));
    }
    Ok(result.stdout)
}

fn run() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let repo = args
        .next()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| io::Error::other("usage: trureturing-inflight-modules REPO [OUT_MODS]"))?;
    let output = args.next().filter(|p| !p.is_empty());
    env::set_current_dir(repo)?;
    let destination = match output {
        Some(file) => Stdio::from(File::create(file)?),
        None => Stdio::inherit(),
    };
    let refs = git(&[
        OsStr::new("for-each-ref"),
        OsStr::new("--format=%(refname:short)"),
        OsStr::new("refs/remotes/origin/lane/math/*"),
    ])?;
    // Keep Git's own display quoting and the downstream locale's sort -u behavior.
    let mut names = Vec::new();
    for branch in refs.split(|b| *b == b'\n').filter(|s| !s.is_empty()) {
        let mut range = OsString::from("origin/dev...");
        range.push(OsString::from_vec(branch.to_vec()));
        let diff = git(&[
            OsStr::new("diff"),
            OsStr::new("--name-only"),
            &range,
            OsStr::new("--"),
            OsStr::new("D5"),
        ])?;
        for path in diff.split(|b| *b == b'\n') {
            let name = path.rsplit(|b| *b == b'/').next().unwrap_or_default();
            if let Some(end) = policy::lean_stem_len(name) {
                names.extend_from_slice(&name[..end]);
                names.push(b'\n');
            }
        }
    }
    let mut sorter = Command::new("sort")
        .arg("-u")
        .stdin(Stdio::piped())
        .stdout(destination)
        .spawn()?;
    let written = sorter
        .stdin
        .take()
        .expect("requested pipe")
        .write_all(&names);
    let sorted = sorter.wait()?;
    written?;
    if sorted.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("sort exited with {sorted}")))
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("trureturing-inflight-modules: {error}");
            ExitCode::FAILURE
        }
    }
}
