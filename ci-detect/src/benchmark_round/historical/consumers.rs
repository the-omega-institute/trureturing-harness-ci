//! Run the three consumers from the historical checkout.
use super::super::{Result, digest_bytes, json};
use super::{
    decode, file_error,
    seed::{field, read},
    write_paths,
};
use serde_json::{Value, value::RawValue};
use std::{
    io::{self, Write},
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Command, Output, Stdio},
};
use trureturing_ci_detect::policy::benchmark_consumer_statuses;

const SCRIBE: &str = "tools/StrataLint.Scribe/bin/Release/net10.0/StrataLint.Scribe.dll";
const CLI: &str = "tools/StrataLint.Cli/bin/Release/net10.0/StrataLint.dll";

fn admission(stdout: &[u8]) -> Result<String> {
    // The driver decodes every matching line before checking the count.
    let records = stdout
        .split(|&b| b == b'\r' || b == b'\n')
        .filter(|line| line.starts_with(b"{\"executed\":"))
        .map(decode::<Box<RawValue>>)
        .collect::<Result<Vec<_>>>()?;
    let [record] = records.as_slice() else {
        return Err("ValueError: admission command did not print its verdict".into());
    };
    json::semantic_digest(record)
}

fn protected_base(value: &Value) -> Result<&str> {
    let kind = match value {
        Value::String(text) => return Ok(text),
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    };
    Err(format!("TypeError: expected str, bytes or os.PathLike object, not {kind}").into())
}

pub(super) fn consumers(
    area: &std::path::Path,
    report: &std::path::Path,
) -> super::super::Result<([i32; 3], [String; 3])> {
    run(area, report, &mut io::stdout(), Command::output)
}

fn run(
    area: &Path,
    report: &Path,
    stdout: &mut impl Write,
    mut invoke: impl FnMut(&mut Command) -> io::Result<Output>,
) -> Result<([i32; 3], [String; 3])> {
    let reports = area.join("reports");
    let name = std::str::from_utf8(report.as_os_str().as_encoded_bytes())?;
    write_paths(&reports, std::iter::once(name.to_owned()))?;
    let plan = read(&area.join("plan.json"))?;
    // Python indexes the key while constructing the command list, but only
    // coerces its value when Popen starts the third command.
    let base = field(&plan, "base")?;
    let mut codes = [0; 3];
    let mut verdicts = std::array::from_fn(|_| String::new());

    for (i, action) in ["content-check", "check-current", "check-delta"]
        .into_iter()
        .enumerate()
    {
        let mut command = Command::new("dotnet");
        if i == 0 {
            command
                .args([SCRIBE, action, "--scoped", "--report"])
                .arg(report)
                .arg("--targets-from")
                .arg(area.join("roots"))
                .arg("--paths-from")
                .arg(area.join("documents"));
        } else {
            command.args([CLI, action]);
            if i == 2 {
                command.arg("--protected-base").arg(protected_base(base)?);
            }
            command
                .arg("--changed-paths-from")
                .arg(area.join("changed"))
                .arg("--scoped-reports-from")
                .arg(&reports);
        }
        command
            .env("DOTNET_GCConserveMemory", "9")
            .stdin(Stdio::inherit())
            .stderr(Stdio::inherit())
            .stdout(Stdio::piped());
        let output = invoke(&mut command).map_err(|e| file_error(Path::new("dotnet"), e))?;
        stdout.write_all(&output.stdout)?;
        stdout.flush()?;
        codes[i] = output
            .status
            .code()
            .unwrap_or_else(|| -output.status.signal().unwrap_or(1));
        verdicts[i] = if i == 0 {
            digest_bytes(&output.stdout)
        } else {
            admission(&output.stdout)?
        };
    }
    if !benchmark_consumer_statuses(codes[0], codes[1], codes[2]) {
        return Err(format!("ValueError: consumer verdicts: {codes:?}").into());
    }
    Ok((codes, verdicts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{ffi::OsString, fs, os::unix::process::ExitStatusExt};
    use tempfile::tempdir;

    fn output(code: i32, stdout: &[u8]) -> Output {
        Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.to_vec(),
            stderr: Vec::new(),
        }
    }

    fn fixture() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let directory = tempdir().unwrap();
        let area = directory.path().to_owned();
        std::fs::write(
            area.join("plan.json"),
            serde_json::to_vec(&json!({"base": "parent"})).unwrap(),
        )
        .unwrap();
        for name in ["changed", "roots", "documents"] {
            std::fs::write(area.join(name), b"").unwrap();
        }
        let report = area.join("scoped-lean-report.json");
        (directory, area, report)
    }

    #[test]
    fn missing_base_fails_before_scribe_but_wrong_type_waits_for_delta() -> Result<()> {
        let (_directory, area, report) = fixture();
        let plan = area.join("plan.json");
        fs::write(&plan, b"{}")?;
        let mut forwarded = Vec::new();
        let error = run(&area, &report, &mut forwarded, |_| {
            panic!("unexpected command")
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "KeyError: 'base'");
        assert!(forwarded.is_empty());
        assert_eq!(
            fs::read(area.join("reports"))?,
            format!("{}\0", report.display()).as_bytes()
        );

        fs::write(&plan, br#"{"base":42}"#)?;
        let mut calls = 0;
        let error = run(&area, &report, &mut forwarded, |_| {
            calls += 1;
            Ok(match calls {
                1 => output(0, b"scribe\n"),
                2 => output(0, b"{\"executed\":[]}\n"),
                _ => panic!("invalid base reached dotnet"),
            })
        })
        .unwrap_err();
        assert_eq!(calls, 2);
        assert_eq!(forwarded, b"scribe\n{\"executed\":[]}\n");
        assert_eq!(
            error.to_string(),
            "TypeError: expected str, bytes or os.PathLike object, not int"
        );
        Ok(())
    }

    #[test]
    fn runs_fixed_commands_in_order_and_forwards_each_stdout() -> Result<()> {
        let (_directory, area, report) = fixture();
        let mut commands = Vec::<Vec<OsString>>::new();
        let mut index = 0;
        let mut forwarded = Vec::new();
        let (codes, verdicts) = run(&area, &report, &mut forwarded, |command| {
            assert!(command.get_current_dir().is_none());
            assert!(command.get_envs().any(|(key, value)| {
                key == "DOTNET_GCConserveMemory" && value == Some(std::ffi::OsStr::new("9"))
            }));
            commands.push(
                std::iter::once(command.get_program().to_owned())
                    .chain(command.get_args().map(OsString::from))
                    .collect(),
            );
            let result = match index {
                0 => output(0, b"scribe\n"),
                1 => output(0, b"log\n{\"executed\":[\"current\"]}\n"),
                _ => output(3, b"{\"executed\":[\"delta\"]}\n"),
            };
            index += 1;
            Ok(result)
        })?;
        assert_eq!(codes, [0, 0, 3]);
        assert_eq!(
            forwarded,
            b"scribe\nlog\n{\"executed\":[\"current\"]}\n{\"executed\":[\"delta\"]}\n"
        );
        assert_eq!(commands.len(), 3);
        assert_eq!(
            commands[0],
            [
                "dotnet",
                SCRIBE,
                "content-check",
                "--scoped",
                "--report",
                report.to_str().unwrap(),
                "--targets-from",
                area.join("roots").to_str().unwrap(),
                "--paths-from",
                area.join("documents").to_str().unwrap(),
            ]
            .map(OsString::from)
        );
        assert_eq!(
            commands[1][..4],
            ["dotnet", CLI, "check-current", "--changed-paths-from"].map(OsString::from)
        );
        assert_eq!(
            commands[2][..6],
            [
                "dotnet",
                CLI,
                "check-delta",
                "--protected-base",
                "parent",
                "--changed-paths-from"
            ]
            .map(OsString::from)
        );
        let shared = [
            area.join("changed").into_os_string(),
            OsString::from("--scoped-reports-from"),
            area.join("reports").into_os_string(),
        ];
        assert_eq!(&commands[1][4..], &shared[..]);
        assert_eq!(&commands[2][6..], &shared[..]);
        assert_eq!(verdicts[0], digest_bytes(b"scribe\n"));
        assert_eq!(verdicts[1], digest_bytes(br#"{"executed": ["current"]}"#));
        assert_eq!(verdicts[2], digest_bytes(br#"{"executed": ["delta"]}"#));
        Ok(())
    }

    #[test]
    fn keeps_running_until_the_policy_rejects_statuses() {
        let (_directory, area, report) = fixture();
        let mut calls = 0;
        let error = run(&area, &report, &mut Vec::new(), |_| {
            calls += 1;
            Ok(output(
                if calls == 1 { 1 } else { 0 },
                b"{\"executed\":[]}\n",
            ))
        })
        .unwrap_err();
        assert_eq!(calls, 3);
        assert!(error.to_string().contains("consumer verdicts: [1, 0, 0]"));
    }

    #[test]
    fn stops_at_the_first_missing_admission_verdict() {
        let (_directory, area, report) = fixture();
        let mut calls = 0;
        let error = run(&area, &report, &mut Vec::new(), |_| {
            calls += 1;
            Ok(output(0, if calls == 1 { b"scribe" } else { b"" }))
        })
        .unwrap_err();
        assert_eq!(calls, 2);
        assert_eq!(
            error.to_string(),
            "ValueError: admission command did not print its verdict"
        );
    }
}
