//! Work facts and assertions for one invocation of the external recorder.
use crate::{
    diagnostic,
    policy::{self, Case, Check, DirectoryAccess, Reading},
    process::decode_text,
    quoted_os,
    recorder::{Observation, Request},
};
use nix::{
    dir::Dir,
    fcntl::{AtFlags, OFlag},
    sys::stat::{self, FileStat, Mode, SFlag},
    unistd::{AccessFlags, access, geteuid},
};
use serde_json::{Value, value::RawValue};
use std::os::fd::AsFd;
use std::{
    collections::BTreeMap,
    fs, io,
    os::unix::{
        ffi::OsStrExt,
        fs::{FileTypeExt, PermissionsExt, symlink},
        process::ExitStatusExt,
    },
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;
fn path_error(error: io::Error, path: &Path) -> io::Error {
    io::Error::other(format!(
        "{}: {}",
        diagnostic(&error),
        quoted_os(path.as_os_str())
    ))
}

pub fn repository(path: &Path) -> io::Result<PathBuf> {
    let dir = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let directory = dir.canonicalize().map_err(|e| path_error(e, dir))?;
    if !directory.is_dir() {
        return Err(path_error(io::Error::from_raw_os_error(libc::ENOTDIR), dir));
    }
    access(&directory, AccessFlags::X_OK).map_err(|e| path_error(e.into(), dir))?;
    Ok(directory)
}
pub struct Fixture {
    dir: TempDir,
    anchor: Dir,
}

impl Fixture {
    pub fn close(self) -> io::Result<()> {
        cleanup(self.dir, self.anchor)
    }
}

const DIRECTORY: OFlag = OFlag::O_DIRECTORY
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_CLOEXEC);

fn directory_access(info: &FileStat, device: stat::dev_t) -> DirectoryAccess {
    policy::directory_access(
        info.st_mode & SFlag::S_IFMT.bits() == SFlag::S_IFDIR.bits(),
        info.st_dev == device,
        info.st_uid,
        geteuid().as_raw(),
        Mode::from_bits_truncate(info.st_mode).contains(Mode::S_IRWXU),
    )
}

// A probe can leave nonempty read-only directories. Restore only
// directory access, never file permissions (files may have outside hard links).
// Resolve one component at a time relative to an already open directory.
fn restore_directories(root: Dir, device: stat::dev_t) -> io::Result<()> {
    // Keep descriptors for the active path only, even for a wide tree.
    let read = |dir: Dir| -> io::Result<_> {
        match directory_access(&stat::fstat(&dir)?, device) {
            DirectoryAccess::Skip => return Err(io::ErrorKind::PermissionDenied.into()),
            DirectoryAccess::Restore => stat::fchmod(&dir, Mode::S_IRWXU)?,
            DirectoryAccess::Traverse => {}
        }
        let entries = Dir::openat(&dir, c".", DIRECTORY, Mode::empty())?;
        Ok((dir, entries.into_iter()))
    };
    let mut stack = vec![read(root)?];
    while let Some((dir, entries)) = stack.last_mut() {
        let Some(entry) = entries.next() else {
            stack.pop();
            continue;
        };
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let parent = dir.as_fd();
        let info = stat::fstatat(parent, name, AtFlags::AT_SYMLINK_NOFOLLOW)?;
        let action = directory_access(&info, device);
        if action == DirectoryAccess::Skip {
            continue;
        }
        // A directory without owner read permission cannot be opened
        // for enumeration until access is restored.
        if action == DirectoryAccess::Restore && info.st_mode & Mode::S_IRUSR.bits() == 0 {
            stat::fchmodat(
                parent,
                name,
                Mode::S_IRWXU,
                stat::FchmodatFlags::NoFollowSymlink,
            )?;
        }
        let child = Dir::openat(parent, name, DIRECTORY, Mode::empty())?;
        stack.push(read(child)?);
    }
    Ok(())
}

fn cleanup(dir: tempfile::TempDir, root: Dir) -> io::Result<()> {
    let path = dir.keep();
    let anchor = stat::fstat(&root)?;
    let remove = || -> io::Result<()> {
        let current = match stat::lstat(&path) {
            Err(nix::errno::Errno::ENOENT) => return Ok(()),
            result => result?,
        };
        if (current.st_dev, current.st_ino) != (anchor.st_dev, anchor.st_ino) {
            return Err(io::Error::other("fixture directory was replaced"));
        }
        fs::remove_dir_all(&path)
    };
    match remove() {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            restore_directories(root, anchor.st_dev)?;
            remove()
        }
        result => result,
    }
}

type Verdict = io::Result<Option<String>>;

const PREVIOUS: &[u8] = br#"{"report":999,"programs":999}"#;
const COMPLETE: &str = "Build completed successfully (1 jobs).\n";
const AGGREGATE: &str = "{\"kind\": \"aggregate\", \"count\": 2}\n";
const TIMING: &str = concat!(
    "{\"phase\": \"native-inspect\", \"boundary\": \"start\", \"monotonic_ms\": 100}\n",
    "{\"phase\": \"native-inspect\", \"boundary\": \"finish\", \"monotonic_ms\": 140}\n",
    "{\"phase\": \"native-materials\", \"boundary\": \"duration\", \"elapsed_ns\": 23}\n",
    "{\"phase\": \"native-constant-check\", \"boundary\": \"start\", \"monotonic_ms\": 150}\n",
);
const CAPTIONS: [&str; 4] = [
    "projectProbe",
    "fixture/projectProbe:exe",
    "packageProbe",
    "dependency/packageProbe:exe",
];
const MALFORMED: [&str; 11] = [
    r#"{"kind": "other", "count": 1}"#,
    r#"{"count": 1}"#,
    r#"{"kind": "extract", "count": true}"#,
    r#"{"kind": "aggregate", "count": -1}"#,
    r#"{"kind": "aggregate", "count": "1"}"#,
    r#"{"kind": "extract", "count": 1.5}"#,
    r#"{"kind": "extract", "count": null}"#,
    r#"{"kind": "extract"}"#,
    "[]",
    "null",
    r#""activity""#,
];
const DEFECTS: [&str; 3] = ["parent-file", "destination-directory", "missing-log"];

pub fn run(
    repo: &Path,
    case: Case,
    commands: &mut impl FnMut(Request<'_>) -> io::Result<Observation>,
    fixtures: &mut Vec<Fixture>,
    mut record: impl FnMut(Option<&str>, Verdict) -> io::Result<()>,
) -> io::Result<()> {
    let examples: &[&str] = match case {
        Case::Caption => &CAPTIONS,
        Case::Malformed => &MALFORMED,
        Case::Io => &DEFECTS,
        _ => return record(None, invoke(repo, case, "", commands, fixtures)),
    };
    for example in examples {
        let result = invoke(repo, case, example, commands, fixtures);
        if !matches!(result, Ok(None)) {
            let label = match case {
                Case::Caption => format!("(caption='{example}')"),
                Case::Io => format!("(defect='{example}')"),
                _ => format!(
                    "(row={})",
                    example
                        .replace('"', "'")
                        .replace("true", "True")
                        .replace("null", "None")
                ),
            };
            record(Some(&label), result)?;
        }
    }
    Ok(())
}

fn write(root: &Path, file: &str, data: impl AsRef<[u8]>) -> io::Result<()> {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("fixture filename"))?;
    fs::write(&path, data).map_err(|e| path_error(e, &path))
}

fn prepare(root: &Path, logs: &Path, case: Case, example: &str) -> io::Result<()> {
    let output = match case {
        Case::Aggregate => format!("✔ [1/1] Built Probe\n{COMPLETE}"),
        Case::Caption => format!("✔ [1/1] Built {example}\n{COMPLETE}"),
        Case::LowerBound => "✔ [1/2] Built Probe\n✔ [2/2] Built UnknownTarget\nBuild completed successfully (2 jobs).\n".into(),
        _ => COMPLETE.into(),
    };
    let activity = match case {
        Case::Aggregate => format!(
            "{AGGREGATE}{{\"kind\": \"extract\", \"count\": 3}}\n{{\"kind\": \"aggregate\", \"count\": 0}}\n"
        ),
        Case::Atomic => AGGREGATE.into(),
        Case::Malformed => format!("{example}\n"),
        _ => String::new(),
    };
    write(logs, "report.exit.log", "0")?;
    write(logs, "report.stdout.log", output)?;
    write(logs, "report.stderr.log", "")?;
    write(logs, "native-work.jsonl", activity)?;
    write(root, ".lake/build/lib/lean/Probe.olean", "project artifact")?;
    write(root, "work/build-work.json", PREVIOUS)?;
    if case == Case::Timing {
        write(logs, "native-phases.jsonl", TIMING)?;
    }
    if case == Case::Caption {
        for name in [
            ".lake/build/bin/projectProbe",
            ".lake/packages/dependency/.lake/build/bin/packageProbe",
        ] {
            // Inert executable-shaped input bytes, never launched.
            write(root, name, "#!/bin/sh\nexit 0\n")?;
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

fn invoke(
    repo: &Path,
    case: Case,
    example: &str,
    commands: &mut impl FnMut(Request<'_>) -> io::Result<Observation>,
    fixtures: &mut Vec<Fixture>,
) -> Verdict {
    let dir = tempfile::Builder::new()
        .prefix("build-work-contract-")
        .rand_bytes(8)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let root = dir.path().to_owned();
    let anchor = Dir::open(&root, DIRECTORY, Mode::empty())?;
    fixtures.push(Fixture { dir, anchor });
    let source = repo.join("tools/lean-inspector/build_work.py");
    let kind = fs::metadata(&source)
        .map_err(|e| path_error(e, &source))?
        .file_type();
    if kind.is_fifo() {
        return Err(io::Error::other(format!(
            "shutil.SpecialFileError: `{}` is a named pipe",
            source.display()
        )));
    }
    if kind.is_dir() {
        return Err(path_error(
            io::Error::from_raw_os_error(libc::EISDIR),
            &source,
        ));
    }
    fs::copy(&source, root.join("build_work.py")).map_err(|e| path_error(e, &source))?;
    let logs = root.join("logs");
    let fact = root.join("work/build-work.json");
    let retained = root.join("work/previous-work.json");
    prepare(&root, &logs, case, example)?;
    let mut address = root.clone();
    let mut destination = fact.clone();
    match case {
        Case::Canonical => {
            address = root.join("repository-link");
            symlink(&root, &address)?;
        }
        Case::Atomic => fs::hard_link(&fact, &retained)?,
        Case::Io if example == "parent-file" => {
            write(&root, "blocked", "not a directory")?;
            destination = root.join("blocked/build-work.json");
        }
        Case::Io if example == "destination-directory" => {
            write(&root, "work/blocked/keep", PREVIOUS)?;
            destination = root.join("work/blocked");
        }
        Case::Io => fs::remove_file(logs.join("report.stdout.log"))?,
        _ => {}
    }
    let observation = if case == Case::Present {
        commands(Request::Direct {
            repo,
            root: &root,
            logs: &logs,
            fact: &fact,
            previous: PREVIOUS,
        })?
    } else {
        let mut cmd = Command::new("python3");
        cmd.current_dir(repo)
            .arg("-B")
            .arg(address.join("build_work.py"))
            .arg(&address)
            .arg(&logs)
            .arg(&destination)
            .arg("report");
        commands(Request::Command(&mut cmd))?
    };
    match (case, observation) {
        (Case::Present, Observation::Assertion(message)) => return Ok(Some(message)),
        (Case::Present, Observation::Replaced(n)) => {
            if !policy::one_replace(n) {
                return Ok(Some(format!(
                    "Expected 'replace' to have been called once. Called {n} times."
                )));
            }
        }
        (Case::Present, _) | (_, Observation::Assertion(_) | Observation::Replaced(_)) => {
            return Err(io::Error::other("unexpected recorder observation"));
        }
        (_, Observation::Completed(result)) => {
            let problem = check_output(case, result)?;
            if problem.is_some() || case == Case::Timing {
                return Ok(problem);
            }
        }
    }
    match case {
        Case::Malformed => unchanged(&fact),
        Case::Io => {
            if let Some(problem) = unchanged(&fact)? {
                return Ok(Some(problem));
            }
            if let Some(problem) = residue(&root)? {
                return Ok(Some(problem));
            }
            if example == "destination-directory" {
                return unchanged(&destination.join("keep"));
            }
            Ok(None)
        }
        Case::Canonical => check_repository(&root, &read(&fact)?),
        _ => {
            let text = read(&fact)?;
            let document = json(&text)?;
            let report = field(&document, "report")?;
            let project = matches!(example, "projectProbe" | "fixture/projectProbe:exe");
            let matches = policy::report(case, project, reading(report)?);
            if case == Case::Aggregate {
                let programs = field(&document, "programs")?;
                if !matches || !policy::no_programs(reading(programs)?) {
                    return Ok(Some(format!("(6, 0) != ({report}, {programs})")));
                }
            } else if !matches {
                return Ok(Some(format!("unexpected report count: {report}")));
            }
            if case == Case::Atomic {
                if let Some(problem) = unchanged(&retained)? {
                    return Ok(Some(problem));
                }
                return residue(&root);
            }
            Ok(None)
        }
    }
}

fn check_output(case: Case, result: Output) -> Verdict {
    let stdout = decode_text(&result.stdout)?;
    let stderr = decode_text(&result.stderr)?;
    let status = result
        .status
        .code()
        .unwrap_or_else(|| -result.status.signal().unwrap_or(1));
    let malformed = "LEAN_BUILD_WORK_UNKNOWN invalid native build activity";
    let unknown = "LEAN_BUILD_WORK_UNKNOWN ";
    let success = "LEAN_BUILD_WORK ";
    match policy::command(
        case,
        status,
        stdout.as_bytes(),
        stderr.as_bytes(),
        malformed.as_bytes(),
        unknown.as_bytes(),
        success.as_bytes(),
    ) {
        Check::Status => {
            let wanted = if matches!(case, Case::Malformed | Case::Io) {
                2
            } else {
                0
            };
            Ok(Some(format!("{wanted} != {status} : {stderr}")))
        }
        Check::Diagnostic => {
            let marker = if case == Case::Malformed {
                malformed
            } else {
                unknown
            };
            Ok(Some(format!("'{marker}' not found in {stderr:?}")))
        }
        Check::SuccessMarker => Ok(Some(format!(
            "'{success}' unexpectedly found in {stdout:?}"
        ))),
        Check::Continue if case == Case::Timing => check_timing(&stdout),
        Check::Continue => Ok(None),
    }
}

fn check_timing(stdout: &str) -> Verdict {
    let text = stdout
        .split([
            '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ])
        .find_map(|line| line.strip_prefix("LEAN_INSPECTOR_TIMING "))
        .ok_or_else(|| io::Error::other("StopIteration"))?;
    let row = json(text)?;
    use policy::Phase;
    for (key, phase) in [
        ("native-inspect", Phase::Inspect),
        ("native-materials", Phase::Materials),
        ("native-constant-check", Phase::Constant),
    ] {
        let entry = json(field(&row, key)?.get())?;
        let observed = field(&entry, "elapsed_ns")?;
        if !policy::timing(phase, reading(observed)?) {
            return Ok(Some(format!("{key} elapsed_ns: {observed}")));
        }
    }
    Ok(None)
}

fn read(path: &Path) -> io::Result<String> {
    decode_text(&fs::read(path).map_err(|e| path_error(e, path))?)
}

// serde_json's byte visitor combines paired escapes but keeps lone surrogates
// as WTF-8. This also lets us ignore unfamiliar keys without losing their identity.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct JsonString(Vec<u8>);

impl<'de> serde::Deserialize<'de> for JsonString {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Bytes;
        impl serde::de::Visitor<'_> for Bytes {
            type Value = JsonString;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON string")
            }

            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<JsonString, E> {
                Ok(JsonString(bytes.to_vec()))
            }
        }
        decoder.deserialize_bytes(Bytes)
    }
}

type Object<'a> = BTreeMap<JsonString, &'a RawValue>;

fn json_error(error: serde_json::Error) -> io::Error {
    io::Error::other(format!("JSONDecodeError: {error}"))
}

fn json(text: &str) -> io::Result<Object<'_>> {
    // Validate the entire document, including control characters in keys,
    // before requesting byte strings or selecting just the contract fields.
    let raw: &RawValue = serde_json::from_str(text).map_err(json_error)?;
    if !raw.get().starts_with('{') {
        return Err(io::Error::other("TypeError: expected a JSON object"));
    }
    serde_json::from_str(raw.get()).map_err(json_error)
}

fn field<'a>(value: &Object<'a>, key: &str) -> io::Result<&'a RawValue> {
    value
        .get(&JsonString(key.as_bytes().to_vec()))
        .copied()
        .ok_or_else(|| io::Error::other(format!("KeyError: '{key}'")))
}

pub(crate) fn check_repository(root: &Path, text: &str) -> Verdict {
    let repository = field(&json(text)?, "repository")?;
    let expected = root.canonicalize()?;
    // Compare in the recorder's string domain. Decoding any sequence of
    // surrogate escapes back to bytes would conflate "\udcc3\udca9" with "é".
    let mut path = Vec::new();
    for chunk in expected.as_os_str().as_bytes().utf8_chunks() {
        path.extend_from_slice(chunk.valid().as_bytes());
        for &byte in chunk.invalid() {
            let (a, b, c) = policy::escaped_byte(byte);
            path.extend_from_slice(&[a, b, c]);
        }
    }
    if repository.get().starts_with('"') {
        let actual: JsonString = serde_json::from_str(repository.get()).map_err(json_error)?;
        if policy::exact(&actual.0, &path) {
            return Ok(None);
        }
    }
    Ok(Some(format!(
        "{} != {repository}",
        quoted_os(expected.as_os_str())
    )))
}

fn reading(raw: &RawValue) -> io::Result<Reading> {
    if matches!(raw.get().as_bytes()[0], b'"' | b'[' | b'{') {
        return Ok(Reading::Other);
    }
    let value: Value = serde_json::from_str(raw.get()).map_err(json_error)?;
    Ok(match &value {
        Value::Null => Reading::Null,
        Value::Bool(flag) => Reading::Integer(i64::from(*flag)),
        Value::Number(n) => match n.as_f64() {
            Some(v) if v.fract() == 0.0 => Reading::Integer(v as i64),
            _ => Reading::Other,
        },
        _ => Reading::Other,
    })
}

fn unchanged(path: &Path) -> Verdict {
    let actual = fs::read(path).map_err(|e| path_error(e, path))?;
    Ok((!policy::exact(&actual, PREVIOUS))
        .then(|| format!("previous bytes changed at {}", path.display())))
}

fn residue(root: &Path) -> Verdict {
    let mut entries = Vec::new();
    for item in fs::read_dir(root.join("work"))? {
        let name = item?.file_name();
        if name.as_encoded_bytes().starts_with(b".build-work-") {
            entries.push(name);
        }
    }
    Ok((!policy::clean(entries.len())).then(|| format!("[] != {entries:?}")))
}
