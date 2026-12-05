use serde::Serialize;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::Path,
    process::{Command, Output, Stdio},
};
use trureturing_ci_detect::policy::benchmark_consumer_statuses;

const USAGE: &str = "usage: trureturing-benchmark-consumers DOTNET SCRIBE_DLL CURRENT DELTA REPORT ROOTS DOCUMENTS CHANGED PROTECTED_BASE RESULT";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Serialize)]
struct Evidence<'a> {
    codes: [i32; 3],
    scribe_sha256: String,
    current: &'a RawValue,
    delta: &'a RawValue,
}

fn run(command: &mut Command) -> Result<Output> {
    let output = command
        .env("DOTNET_GCConserveMemory", "9")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?
        .wait_with_output()?;
    let mut console = io::stdout().lock();
    console.write_all(&output.stdout)?;
    console.flush()?;
    Ok(output)
}

fn verdict(output: &[u8]) -> Result<&RawValue> {
    let mut records = output
        .split(|byte| *byte == b'\n')
        .filter(|line| line.starts_with(b"{\"executed\":"));
    let record = records.next().ok_or("admission verdict is missing")?;
    if records.next().is_some() {
        return Err("admission printed multiple verdicts".into());
    }
    Ok(serde_json::from_slice(record)?)
}

fn measure(arguments: &[OsString]) -> Result<()> {
    let [
        dotnet,
        scribe,
        current,
        delta,
        report,
        roots,
        documents,
        changed,
        base,
        result,
    ] = arguments
    else {
        return Err(USAGE.into());
    };
    for program in [dotnet, scribe, current, delta] {
        if !Path::new(program).is_absolute() {
            return Err(format!("consumer binary must have an absolute path: {program:?}").into());
        }
    }
    let report = Path::new(report).canonicalize()?;
    for input in [roots, documents, changed] {
        if !Path::new(input).is_file() {
            return Err(format!("missing consumer manifest: {input:?}").into());
        }
    }
    let result = Path::new(result);
    let directory = result
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut reports = tempfile::NamedTempFile::new_in(directory)?;
    reports.write_all(report.as_os_str().as_encoded_bytes())?;
    reports.write_all(b"\0")?;
    reports.flush()?;

    let scribe = run(Command::new(dotnet)
        .arg(scribe)
        .args(["content-check", "--scoped", "--report"])
        .arg(report)
        .arg("--targets-from")
        .arg(roots)
        .arg("--paths-from")
        .arg(documents))?;
    let admission_args = [
        Path::new("--changed-paths-from"),
        Path::new(changed),
        Path::new("--scoped-reports-from"),
        reports.path(),
    ];
    let current = run(Command::new(current)
        .arg("check-current")
        .args(admission_args))?;
    let delta = run(Command::new(delta)
        .args(["check-delta", "--protected-base"])
        .arg(base)
        .args(admission_args))?;

    let codes = [&scribe, &current, &delta].map(|output| output.status.code().unwrap_or(-1));
    if !benchmark_consumer_statuses(codes[0], codes[1], codes[2]) {
        return Err(format!("consumer verdicts: {codes:?}").into());
    }
    let evidence = Evidence {
        codes,
        scribe_sha256: Sha256::digest(&scribe.stdout)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        current: verdict(&current.stdout)?,
        delta: verdict(&delta.stdout)?,
    };
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(staged.as_file_mut(), &evidence)?;
    staged.persist_noclobber(result)?;
    Ok(())
}

fn main() {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if let Err(error) = measure(&args) {
        eprintln!("{error}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_only_one_real_verdict() {
        let data = b"log\n{\"diagnostics\":[]}\n{\"executed\":[\"SL-022\"],\"diagnostics\":[\"\\u03b1\"]}\r\n";
        assert!(verdict(data).unwrap().get().contains("\\u03b1"));
        assert!(verdict(b"{\"diagnostics\":[]}").is_err());
        assert!(verdict(b"{\"executed\":undefined}").is_err());
        assert!(verdict(b"{\"executed\":[]}\n{\"executed\":[]}").is_err());
    }

    #[test]
    fn benchmark_exit_codes_match_round_contract() {
        for scribe in -1..=3 {
            for current in -1..=3 {
                for delta in -1..=3 {
                    assert_eq!(
                        benchmark_consumer_statuses(scribe, current, delta),
                        matches!((scribe, current, delta), (0, 0, 0 | 3))
                    );
                }
            }
        }
    }
}
