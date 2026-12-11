mod policy;

use serde_json::Value;
use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

// The shell operator reports its logical working directory, including symlink names.
fn logical_directory(requested: &Path) -> io::Result<PathBuf> {
    let current = env::current_dir()?;
    let current_meta = fs::metadata(&current)?;
    let base = env::var_os("PWD")
        .map(PathBuf::from)
        .filter(|dir| {
            dir.is_absolute()
                && fs::metadata(dir).is_ok_and(|meta| {
                    (meta.dev(), meta.ino()) == (current_meta.dev(), current_meta.ino())
                })
        })
        .unwrap_or(current);
    let mut result = PathBuf::new();
    for element in base.join(requested).components() {
        match element {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            entry => result.push(entry.as_os_str()),
        }
    }
    Ok(result)
}

fn candidate_engine(root: &Path) -> Option<PathBuf> {
    let output = root.join("tools/StrataLint.Cli/bin/Release");
    let mut targets: Vec<_> = fs::read_dir(output)
        .ok()?
        .filter_map(Result::ok)
        .filter(|f| f.file_name().as_encoded_bytes().starts_with(b"net"))
        .map(|f| f.path().join("StrataLint.Engine.dll"))
        .filter(|p| p.is_file())
        .collect();
    targets.sort();
    targets.into_iter().next()
}

fn report(input: impl BufRead, mut output: impl Write) -> Result<(u64, u64), Box<dyn Error>> {
    let mut files = 0_u64;
    let mut findings = 0_u64;
    for line in input.lines() {
        let row: Value = serde_json::from_str(&line?)?;
        let path = row["path"].as_str().ok_or("missing candidate path")?;
        let messages = row["messages"]
            .as_array()
            .ok_or("missing candidate findings")?;
        files += 1;
        for value in messages {
            let message = value.as_str().ok_or("invalid candidate finding")?;
            writeln!(output, "SL-030 {path}: {message}")?;
            findings += 1;
        }
    }
    Ok((files, findings))
}

fn run(args: &[OsString]) -> Result<u8, Box<dyn Error>> {
    let (repository, selected_engine) = match args {
        [root] => (root, None),
        [root, flag, engine] if flag == "--engine" => (root, Some(Path::new(engine))),
        _ => {
            return Err(
                "usage: trureturing-judge-surface TREE [--engine StrataLint.Engine.dll]".into(),
            )
        }
    };
    let root = logical_directory(Path::new(repository))?;
    if !root.is_dir() {
        return Err(format!("repository directory does not exist: {}", root.display()).into());
    }
    let selected = selected_engine
        .map(Path::to_owned)
        .or_else(|| candidate_engine(&root));
    let Some(engine) = selected.filter(|file| file.is_file()) else {
        if let Some(missing) = selected_engine {
            eprintln!(
                "sl030-real-surface: selected StrataLint.Engine.dll is missing: {}",
                missing.display()
            );
        } else {
            eprintln!("sl030-real-surface: no built StrataLint.Engine.dll under the CLI output of {} (run make -C tools dotnet)", root.display());
        }
        return Ok(64);
    };
    let bridge = env::current_exe()?
        .with_file_name("bridge")
        .join("Scan.dll");
    let mut child = Command::new("dotnet")
        .arg(bridge)
        .arg(fs::canonicalize(engine)?)
        .arg(&root)
        .stdout(Stdio::piped())
        .spawn()?;
    let stream = child
        .stdout
        .take()
        .ok_or("missing candidate output stream")?;
    let mut stdout = io::stdout().lock();
    let outcome = report(BufReader::new(stream), &mut stdout);
    if outcome.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let (files, findings) = outcome?;
    if !status.success() {
        return Err(format!("candidate Engine scan failed ({status})").into());
    }
    writeln!(
        stdout,
        "REAL_SURFACE_RESULT files={files} findings={findings}"
    )?;
    Ok(policy::exit_code(findings))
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

    #[test]
    fn findings_use_the_selected_path_and_its_order() {
        let rows = br#"{"path":"a","messages":[]}
{"path":"b","messages":["one","two"]}
"#;
        let mut output = Vec::new();
        assert_eq!(report(&rows[..], &mut output).unwrap(), (2, 2));
        assert_eq!(output, b"SL-030 b: one\nSL-030 b: two\n");
        assert_eq!(policy::exit_code(0), 0);
        assert_eq!(policy::exit_code(2), 1);
    }

    #[test]
    fn malformed_engine_record_is_an_error() {
        assert!(report(&b"{\"path\":\"a\"}\n"[..], Vec::new()).is_err());
    }
}
