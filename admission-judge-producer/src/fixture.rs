//! Produce the bundle and observe the installed probe. Only one assertion
//! reads the argument record. Failed exit checks must never open it.
use crate::{
    diagnostic,
    policy::{self, Case, Check, DirectoryAccess},
    process::decode_text,
    quoted_os,
};
use nix::{
    dir::Dir,
    fcntl::{AtFlags, OFlag},
    sys::stat::{self, FileStat, Mode, SFlag},
    unistd::{AccessFlags, access, geteuid},
};
use std::os::fd::AsFd;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt, symlink},
        process::ExitStatusExt,
    },
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

const ENTRY: &str = "tools/scripts/workflow/judge-lean-producer.sh";
const MESSAGE: &str = "LEAN_PRODUCER_FAILED expected lean-utility-input, ensure-cache, with-cache-reader or with-cache-writer";
const MODE: &str = "TRURETURING_JUDGE_PRODUCER_DOUBLE";
const PRODUCER: &str = "StrataLint.Lean.dll";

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

pub(crate) fn arguments(
    mut args: impl Iterator<Item = OsString>,
    mut dst: impl Write,
) -> io::Result<()> {
    let first = args.next().unwrap_or_default();
    for value in std::iter::once(first).chain(args) {
        dst.write_all(value.as_bytes())?;
        dst.write_all(b"\n")?;
    }
    Ok(())
}

// The installed double is a link to this executable. Like the original
// probe fixture, each invocation overwrites the record with its last argv.
pub fn dotnet(args: impl Iterator<Item = OsString>) -> u8 {
    let Some(mode) = env::var_os(MODE) else {
        return 1;
    };
    let Some(record) = env::var_os("PROBE_ARGUMENTS") else {
        return 1;
    };
    let written = fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(record)
        .and_then(|file| arguments(args, file));
    if let Err(e) = written {
        let _ = writeln!(io::stderr(), "dotnet-arguments: {e}");
    }
    let (line, status) = response(&mode);
    let _ = writeln!(io::stderr(), "{line}");
    status
}

pub(crate) fn response(mode: &OsStr) -> (&'static str, u8) {
    if mode == "runnable" {
        (MESSAGE, 2)
    } else if mode == "diagnostic" {
        ("host failure", 2)
    } else {
        ("host failure", 1)
    }
}

fn split_lines(text: &str) -> Vec<&str> {
    // Universal newlines have already folded CRLF and CR.
    text.split_terminator([
        '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ])
    .collect()
}

fn check(case: Case, output: Output, bundle: &Path) -> io::Result<Option<String>> {
    let stdout = decode_text(&output.stdout)?;
    let stderr = decode_text(&output.stderr)?;
    let status = output
        .status
        .code()
        .unwrap_or_else(|| -output.status.signal().unwrap_or(1));
    let producer = if status == 0 && matches!(case, Case::Arguments | Case::Runnable) {
        // resolve() retains a missing final component if the probe removed it.
        match bundle.canonicalize() {
            Ok(dir) => dir,
            Err(e) if e.kind() == io::ErrorKind::NotFound => bundle
                .parent()
                .unwrap()
                .canonicalize()?
                .join(bundle.file_name().unwrap()),
            Err(e) => return Err(e),
        }
        .join(PRODUCER)
    } else {
        PathBuf::new()
    };
    let mut line = producer.as_os_str().to_owned();
    line.push("\n");
    let expected = match case {
        Case::Absent => "JUDGE_LEAN_PRODUCER fallback reason=bundle-absent\n",
        Case::Diagnostic => "JUDGE_LEAN_PRODUCER fallback reason=bundle-not-runnable",
        _ => "JUDGE_LEAN_PRODUCER fallback",
    };
    let result = policy::decide(
        case,
        status,
        stdout.as_bytes(),
        stderr.as_bytes(),
        line.as_bytes(),
        expected.as_bytes(),
    );
    Ok(match result {
        Check::Passed => None,
        Check::Status => {
            let code = if case == Case::Invalid { 2 } else { 0 };
            let message = if stderr.is_empty() {
                String::new()
            } else {
                format!(" : {stderr}")
            };
            Some(format!("{code} != {status}{message}"))
        }
        Check::Stdout => {
            let wanted = if case == Case::Runnable {
                line.as_os_str()
            } else {
                OsStr::new("")
            };
            Some(format!(
                "{} != {}",
                quoted_os(wanted),
                quoted_os(stdout.as_ref())
            ))
        }
        Check::Stderr => {
            let why = if case == Case::Absent {
                "!="
            } else {
                "not found in"
            };
            Some(format!(
                "{} {why} {}",
                quoted_os(expected.as_ref()),
                quoted_os(stderr.as_ref())
            ))
        }
        Check::ReadArguments => {
            let path = bundle.parent().unwrap().join("dotnet-arguments");
            let text = decode_text(&fs::read(&path).map_err(|e| path_error(e, &path))?)?;
            let args = split_lines(&text);
            let first = args.first().copied().unwrap_or_default();
            (!policy::single_argument(
                args.len(),
                first.as_bytes(),
                producer.as_os_str().as_bytes(),
            ))
            .then(|| {
                format!(
                    "Lists differ: [{}] != {args:?}",
                    quoted_os(producer.as_os_str())
                )
            })
        }
    })
}

type ResultOfCheck = io::Result<Option<String>>;

fn invoke(
    repo: &Path,
    case: Case,
    missing: Option<&str>,
    commands: &mut impl FnMut(&mut Command) -> io::Result<Output>,
    fixtures: &mut Vec<Fixture>,
) -> ResultOfCheck {
    let mut command = Command::new("bash");
    command.current_dir(repo).arg(repo.join(ENTRY));
    let mut bundle = PathBuf::new();
    if case != Case::Invalid {
        let dir = tempfile::Builder::new()
            .prefix("judge-producer-contract-")
            .rand_bytes(8)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let root = dir.path().to_owned();
        let anchor = Dir::open(dir.path(), DIRECTORY, Mode::empty())?;
        fixtures.push(Fixture { dir, anchor });
        bundle = root.join(if case == Case::Absent {
            "absent bundle"
        } else {
            "judge output"
        });
        command.arg(&bundle);
        if case != Case::Absent {
            fs::create_dir(&bundle)?;
            for suffix in ["dll", "deps.json", "runtimeconfig.json"] {
                if missing != Some(suffix) {
                    fs::write(bundle.join(format!("StrataLint.Lean.{suffix}")), b"fixture")?;
                }
            }
            let mode = match case {
                Case::Diagnostic => "diagnostic",
                Case::Fallback if missing.is_none() => "nonrunnable",
                _ => "runnable",
            };
            symlink(env::current_exe()?, root.join("dotnet"))?;
            let path = env::var_os("PATH").ok_or_else(|| io::Error::other("KeyError: 'PATH'"))?;
            let search =
                env::join_paths(std::iter::once(root.clone()).chain(env::split_paths(&path)))
                    .map_err(io::Error::other)?;
            command
                .env("PATH", search)
                .env("PROBE_ARGUMENTS", root.join("dotnet-arguments"))
                .env(MODE, mode);
        }
    }
    let output = commands(&mut command).map_err(|e| path_error(e, Path::new("bash")))?;
    check(case, output, &bundle)
}

pub fn run(
    repo: &Path,
    case: Case,
    commands: &mut impl FnMut(&mut Command) -> io::Result<Output>,
    fixtures: &mut Vec<Fixture>,
    mut record: impl FnMut(Option<&str>, ResultOfCheck) -> io::Result<()>,
) -> io::Result<()> {
    if case != Case::Fallback {
        return record(None, invoke(repo, case, None, commands, fixtures));
    }
    for missing in [
        Some("dll"),
        Some("deps.json"),
        Some("runtimeconfig.json"),
        None,
    ] {
        let result = invoke(repo, case, missing, commands, fixtures);
        if !matches!(result, Ok(None)) {
            let label = missing.map_or_else(
                || "(missing=None, runnable=False)".into(),
                |suffix| format!("(missing='{suffix}', runnable=True)"),
            );
            record(Some(&label), result)?;
        }
    }
    Ok(())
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
