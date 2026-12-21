//! Replay the pinned historical checkout, including the paired comparison.
mod archive;
mod attribution;
mod cgroup;
mod consumers;
mod meter;
mod request;
mod round;
mod seed;
use super::{LOCK, Result, inputs::Scope, json, policy, require};
pub(super) use archive::{Archive, LibraryExit};
pub(super) use request::request;
pub(super) use round::round;
pub(super) use seed::seed;
use serde_json::{Value, value::RawValue};
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn quote(text: &str) -> String {
    let delim = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let escaped = text
        .replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace(delim, &format!("\\{delim}"));
    format!("{delim}{escaped}{delim}")
}

fn file_error(path: &Path, error: io::Error) -> String {
    let class = match error.kind() {
        io::ErrorKind::IsADirectory => "IsADirectoryError",
        io::ErrorKind::AlreadyExists => "FileExistsError",
        io::ErrorKind::NotADirectory => "NotADirectoryError",
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        _ => "OSError",
    };
    let message = error.to_string();
    let detail = if let Some(errno) = error.raw_os_error() {
        let text = message
            .strip_suffix(&format!(" (os error {errno})"))
            .unwrap_or(&message);
        format!("[Errno {errno}] {text}")
    } else {
        message
    };
    format!("{class}: {detail}: {}", quote(&path.to_string_lossy()))
}

fn write_file(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    Ok(fs::write(path, data).map_err(|e| file_error(path, e))?)
}

fn failure_status(status: std::process::ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    if let Some(code) = status.code() {
        return format!("returned non-zero exit status {code}.");
    }
    // subprocess.CalledProcessError formats signal.Signals by its first alias.
    #[cfg(target_os = "linux")]
    let names = [
        "", "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "BUS", "FPE", "KILL", "USR1", "SEGV",
        "USR2", "PIPE", "ALRM", "TERM", "STKFLT", "CHLD", "CONT", "STOP", "TSTP", "TTIN", "TTOU",
        "URG", "XCPU", "XFSZ", "VTALRM", "PROF", "WINCH", "IO", "PWR", "SYS", "", "", "RTMIN",
    ];
    #[cfg(not(target_os = "linux"))]
    let names = [
        "", "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "EMT", "FPE", "KILL", "BUS", "SEGV",
        "SYS", "PIPE", "ALRM", "TERM", "URG", "STOP", "TSTP", "CONT", "CHLD", "TTIN", "TTOU", "IO",
        "XCPU", "XFSZ", "VTALRM", "PROF", "WINCH", "INFO", "USR1", "USR2",
    ];
    let signal = status.signal().unwrap_or_default();
    let name = match signal {
        #[cfg(target_os = "linux")]
        64 => "RTMAX",
        _ => names.get(signal as usize).copied().unwrap_or(""),
    };
    if name.is_empty() {
        format!("died with unknown signal {signal}.")
    } else {
        format!("died with <Signals.SIG{name}: {signal}>.")
    }
}

// ci_contract inherits stdout and receives a Path argument. Git and Scribe
// return text on stdout. Make inherits stdout and receives string arguments.
fn execute(command: &mut Command, contract: bool) -> Result<Vec<u8>> {
    if contract || command.get_program() == "make" {
        command.stdout(Stdio::inherit());
    }
    let result = command
        .stderr(Stdio::inherit())
        .stdin(Stdio::inherit())
        .output()
        .map_err(|e| file_error(Path::new(command.get_program()), e))?;
    if result.status.success() {
        return Ok(result.stdout);
    }
    let mut argv = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|s| quote(&s.to_string_lossy()))
        .collect::<Vec<_>>();
    if contract && let Some(last) = argv.last_mut() {
        *last = format!("PosixPath({last})");
    }
    Err(format!(
        "subprocess.CalledProcessError: Command '[{}]' {}",
        argv.join(", "),
        failure_status(result.status)
    )
    .into())
}

fn interpreter() -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join("python3"))
        .find(|path| {
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| "python3".into())
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let text = std::str::from_utf8(bytes)?;
    Ok(serde_json::from_str(text).map_err(|error| {
        // serde_json reports byte columns. The original JSON decoder reports
        // Unicode character columns and a zero-based absolute character index.
        let detail = error.to_string();
        let reason = match detail.split(" at line ").next() {
            Some("key must be a string" | "EOF while parsing an object") => {
                "Expecting property name enclosed in double quotes"
            }
            Some("expected value" | "EOF while parsing a value") => "Expecting value",
            Some("expected `:`") => "Expecting ':' delimiter",
            Some("trailing characters") => "Extra data",
            _ => return detail,
        };
        let start = text
            .split_inclusive('\n')
            .take(error.line().saturating_sub(1))
            .map(str::len)
            .sum::<usize>();
        let end = if error.is_eof() {
            text.len()
        } else {
            text.floor_char_boundary((start + error.column().saturating_sub(1)).min(text.len()))
        };
        let column = text[start..end].chars().count() + 1;
        let offset = text[..end].chars().count();
        format!(
            "json.decoder.JSONDecodeError: {reason}: line {} column {column} (char {offset})",
            error.line()
        )
    })?)
}

fn revision(name: &str) -> Result<String> {
    let sha = execute(Command::new("git").args(["rev-parse", name]), false)?;
    Ok(String::from_utf8(sha)?.trim().to_owned())
}

fn pinned(scope: &Scope) -> Result<()> {
    let head = revision("HEAD")?;
    let matches = head == scope.head;
    // A wrong checkout must fail before even reading a missing or malformed lock.
    let marker = if matches {
        let root = env::current_dir()?;
        let lock = root.join(LOCK);
        let pin: Value = decode(&fs::read(&lock).map_err(|e| file_error(&lock, e))?)?;
        let path = root.join("tools/.release-sha256");
        let installed = fs::read_to_string(&path).map_err(|e| file_error(&path, e))?;
        Some(installed.trim()) == pin.get("sha256").ok_or("KeyError: 'sha256'")?.as_str()
    } else {
        false
    };
    match policy::historical_pin_error(matches, marker) {
        Some(true) => Err(format!("ValueError: incorrect historical checkout {head}").into()),
        Some(false) => Err("ValueError: installed tools differ from pin".into()),
        None => Ok(()),
    }
}

fn write_paths(path: &Path, names: impl Iterator<Item = String>) -> Result<()> {
    let mut bytes = Vec::new();
    for name in names {
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
    }
    write_file(path, bytes)
}

fn write_plan(area: &Path, scope: &Scope, base: &str, bytes: &[u8]) -> Result<()> {
    let mut selection: BTreeMap<String, Box<RawValue>> = decode(bytes)?;
    let roots: Vec<String> =
        serde_json::from_str(selection.get("targets").ok_or("KeyError: 'targets'")?.get())?;
    let mismatch = "ValueError: scope roots differ";
    require(
        policy::historical_root_count(scope.size, roots.len()),
        mismatch,
    )?;
    let programs: Vec<&RawValue> = serde_json::from_str(
        selection
            .get("programs")
            .ok_or("KeyError: 'programs'")?
            .get(),
    )?;
    require(programs.is_empty(), mismatch)?;

    // Each write overwrites its own file. On failure the preceding files survive.
    write_paths(
        &area.join("roots"),
        roots.iter().map(|name| name.replace('.', "/") + ".lean"),
    )?;
    let paths: Vec<String> =
        serde_json::from_str(selection.get("paths").ok_or("KeyError: 'paths'")?.get())?;
    write_paths(&area.join("documents"), paths.into_iter())?;
    write_file(&area.join("targets"), roots.join(" ") + "\n")?;
    selection.insert("base".into(), serde_json::value::to_raw_value(base)?);
    let raw = serde_json::value::to_raw_value(&selection)?;
    write_file(&area.join("plan.json"), json::historical_line(&raw)?)
}

pub(super) fn plan(area: &Path, scope: &Scope) -> Result<()> {
    pinned(scope)?;
    let base = revision("HEAD^1")?;
    let changed = area.join("changed");
    execute(
        Command::new(interpreter())
            .args([
                "tools/scripts/workflow/ci_contract.py",
                "--base",
                &base,
                "--head",
                scope.head,
                "--output",
            ])
            .arg(&changed),
        true,
    )?;
    let mut scribe = Command::new("dotnet");
    scribe
        .args([
            "tools/StrataLint.Scribe/bin/Release/net10.0/StrataLint.Scribe.dll",
            "lean-inputs",
            "--affected",
            "--paths-from",
        ])
        .arg(&changed);
    if !base.is_empty() {
        scribe.args(["--base", &base]);
    }
    write_plan(area, scope, &base, &execute(&mut scribe, false)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn command_exit_and_signal_have_different_diagnostics() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::ExitStatus;
        assert_eq!(
            failure_status(ExitStatus::from_raw(15)),
            "died with <Signals.SIGTERM: 15>."
        );
        assert_eq!(
            failure_status(ExitStatus::from_raw(15 << 8)),
            "returned non-zero exit status 15."
        );
    }

    #[test]
    fn json_offsets_count_characters_even_after_multibyte_text() {
        let error = decode::<Value>("{\n\"\u{6587}\":0,b}".as_bytes()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "json.decoder.JSONDecodeError: Expecting property name enclosed in double quotes: line 2 column 7 (char 8)"
        );
    }

    #[test]
    fn historical_plans_preserve_order_separators_and_extra_fields() -> Result<()> {
        for (size, count) in [(218, 20), (219, 20), (373, 28)] {
            let dir = tempfile::tempdir()?;
            let area = dir.path();
            let scope = Scope::select(size)?;
            let mut targets = vec!["Reg.Item"; count];
            targets[0] = "Reg.Last";
            let mut selection = json!({
                "programs": [], "targets": targets,
                "paths": ["doc/\u{4e2d}", "space here", "doc/\u{4e2d}"],
                "extra": {"z": "\u{7f}\u{10000}", "a": true}, "base": "old"
            });
            fs::write(area.join("targets"), "previous")?;
            write_plan(area, &scope, "parent", &serde_json::to_vec(&selection)?)?;
            assert_eq!(
                fs::read_to_string(area.join("targets"))?,
                targets.join(" ") + "\n"
            );
            assert_eq!(
                fs::read_to_string(area.join("roots"))?,
                "Reg/Last.lean\0".to_owned() + &"Reg/Item.lean\0".repeat(count - 1)
            );
            assert_eq!(
                fs::read_to_string(area.join("documents"))?,
                "doc/\u{4e2d}\0space here\0doc/\u{4e2d}\0"
            );
            let plan = fs::read_to_string(area.join("plan.json"))?;
            assert!(plan.is_ascii() && plan.ends_with("}\n"));
            assert!(plan.starts_with(r#"{"base": "parent", "extra": {"a": true, "z": "\u007f\ud800\udc00"}, "paths": ["doc/\u4e2d", "#));
            selection["base"] = json!("parent");
            assert_eq!(serde_json::from_str::<Value>(&plan)?, selection);
        }
        Ok(())
    }

    #[test]
    fn rejected_selection_leaves_only_changed() -> Result<()> {
        for (count, programs) in [(19, json!([])), (20, json!(["build"])), (21, json!([]))] {
            let dir = tempfile::tempdir()?;
            let area = dir.path();
            fs::write(area.join("changed"), b"a\0")?;
            let data = json!({"targets": vec!["D5.X";count], "programs": programs});
            let error = write_plan(
                area,
                &Scope::select(218)?,
                "parent",
                &serde_json::to_vec(&data)?,
            )
            .unwrap_err();
            assert_eq!(error.to_string(), "ValueError: scope roots differ");
            assert_eq!(fs::read_dir(area)?.count(), 1);
            assert_eq!(fs::read(area.join("changed"))?, b"a\0");
        }
        Ok(())
    }

    #[test]
    fn failed_write_retains_the_exact_prefix() -> Result<()> {
        let files = ["roots", "documents", "targets", "plan.json"];
        let data = json!({"targets": vec!["D5.X";20], "programs": [], "paths": []});
        for (index, name) in files.iter().enumerate() {
            let dir = tempfile::tempdir()?;
            let area = dir.path();
            fs::create_dir(area.join(name))?;
            assert!(
                write_plan(
                    area,
                    &Scope::select(219)?,
                    "parent",
                    &serde_json::to_vec(&data)?
                )
                .is_err()
            );
            for (i, member) in files.iter().enumerate() {
                assert_eq!(area.join(member).is_file(), i < index);
            }
        }
        Ok(())
    }
}
