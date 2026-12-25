//! The synthetic repositories and launcher inputs of LeanBuildLockTests.
use crate::process::Commands;
use crate::{Case, Report, builds};
use nix::sys::signal::Signal;
use nix::unistd::{AccessFlags, access};
use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, symlink};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const WRAPPER: &str = "tools/scripts/worktree/lean-cache-run.sh";
pub const ADAPTER: &str = "tools/scripts/worktree/lean-git/git";
pub const PROFILE: &str = ".config/mise/conf.d/reg-interface.toml";

pub(super) fn path_error(error: io::Error, path: &Path) -> io::Error {
    io::Error::other(format!(
        "{}: {}",
        super::diagnostic(&error),
        super::quoted_os(path.as_os_str())
    ))
}

// Match the runner's chdir before unittest starts, without changing the
// process-wide working directory of a concurrent Rust test.
pub fn repository(path: &Path) -> io::Result<PathBuf> {
    let dir = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let metadata = dir.metadata().map_err(|error| path_error(error, dir))?;
    if !metadata.is_dir() {
        return Err(path_error(io::Error::from_raw_os_error(libc::ENOTDIR), dir));
    }
    access(dir, AccessFlags::X_OK).map_err(|errno| path_error(errno.into(), dir))?;
    dir.canonicalize().map_err(|error| path_error(error, dir))
}

fn copy_input(source: &Path, dest: &Path) -> io::Result<()> {
    let metadata = source
        .metadata()
        .map_err(|error| path_error(error, source))?;
    // copy2 follows links and rejects named pipes before opening the
    // source. Opening a FIFO for reading can wait forever for a writer.
    if metadata.file_type().is_fifo() {
        return Err(io::Error::other(format!(
            "shutil.SpecialFileError: `{}` is a named pipe",
            super::displayed_os(source.as_os_str())
        )));
    }
    if metadata.is_dir() {
        return Err(path_error(
            io::Error::from_raw_os_error(libc::EISDIR),
            source,
        ));
    }
    // Python copyfile opens any non-FIFO source, including a readable device
    // reached through a symlink. Rust fs::copy rejects such a source, so keep
    // the open-and-copy boundary explicit after the FIFO check.
    let mut input = fs::File::open(source).map_err(|error| path_error(error, source))?;
    let mut output = fs::File::create(dest).map_err(|error| path_error(error, dest))?;
    io::copy(&mut input, &mut output).map_err(|error| path_error(error, source))?;
    output
        .set_permissions(metadata.permissions())
        .map_err(|error| path_error(error, dest))?;
    let times = fs::FileTimes::new()
        .set_accessed(metadata.accessed()?)
        .set_modified(metadata.modified()?);
    output.set_times(times)
}

fn copy_sources(repo: &Path, root: &Path) -> io::Result<()> {
    fs::create_dir(root)?;
    for name in ["Makefile", WRAPPER, ADAPTER] {
        let dest = root.join(name);
        fs::create_dir_all(dest.parent().expect("source directory"))?;
        copy_input(&repo.join(name), &dest)?;
    }
    fs::create_dir(root.join("Reg"))?;
    fs::File::create(root.join("Reg/lakefile.toml"))?;
    Ok(())
}

pub fn git_command(repo: &Path, cwd: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo).arg("-C").arg(cwd).args(args);
    cmd
}

pub fn checked(commands: &mut impl Commands, cmd: &mut Command) -> io::Result<()> {
    let output = commands
        .capture(cmd)
        .map_err(|e| path_error(e, Path::new(cmd.get_program())))?;
    check_status(cmd, output.status)
}

pub fn check_status(cmd: &Command, status: std::process::ExitStatus) -> io::Result<()> {
    if !status.success() {
        let argv = std::iter::once(cmd.get_program())
            .chain(cmd.get_args())
            .map(super::quoted_os)
            .collect::<Vec<_>>()
            .join(", ");
        let reason = match status.signal() {
            Some(signal) => match Signal::try_from(signal) {
                Ok(name) => format!("died with <Signals.{name}: {signal}>"),
                Err(_) => format!("died with unknown signal {signal}"),
            },
            None => format!(
                "returned non-zero exit status {}",
                status.code().expect("exit code")
            ),
        };
        return Err(io::Error::other(format!(
            "subprocess.CalledProcessError: Command '[{argv}]' {reason}."
        )));
    }

    Ok(())
}

pub fn copy_environment(template: &Command, cmd: &mut Command) {
    for (key, value) in template.get_envs() {
        if let Some(value) = value {
            cmd.env(key, value);
        } else {
            cmd.env_remove(key);
        }
    }
}

fn scenario(
    repo: &Path,
    dir: &Path,
    commands: &mut impl Commands,
    report: &mut Report,
    selected: Case,
) -> io::Result<()> {
    let root = dir.join("main checkout");
    copy_sources(repo, &root)?;
    let mut git = |cwd: &Path, args: &[&str], checkout: Option<&Path>| {
        let mut cmd = git_command(repo, cwd, args);
        if let Some(path) = checkout {
            cmd.arg(path).arg("HEAD");
        }
        checked(commands, &mut cmd)
    };
    git(&root, &["init", "--quiet"], None)?;
    git(&root, &["add", "."], None)?;
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--quiet",
            "--no-gpg-sign",
            "-m",
            "fixture",
        ],
        None,
    )?;
    for name in ["worktree one", "worktree two"] {
        git(
            &root,
            &["worktree", "add", "--quiet", "--detach"],
            Some(&dir.join(name)),
        )?;
    }

    let bin = dir.join("bin");
    fs::create_dir(&bin)?;
    symlink(env::current_exe()?, bin.join("dotnet"))?;
    let mut path = bin.into_os_string();
    path.push(":");
    path.push(env::var_os("PATH").ok_or_else(|| io::Error::other("KeyError: 'PATH'"))?);
    let program = if matches!(selected, Case::MissingIdentity) {
        "bash"
    } else {
        "make"
    };
    let mut cmd = Command::new(program);
    cmd.env("FULL_BUILD", "1")
        .env("PATH", path)
        .env("STRATALINT_LEAN_PRODUCER_DLL", "")
        .env("STRATALINT_LEAN_CACHE_DONOR_REPOSITORY", "");
    if repo.join(PROFILE).is_file() {
        let profile = dir.join("reg-interface");
        fs::create_dir(&profile)?;
        copy_input(&repo.join(PROFILE), &profile.join("reg-interface.toml"))?;
        let mut trusted = env::var_os("MISE_TRUSTED_CONFIG_PATHS").unwrap_or_default();
        if !trusted.is_empty() {
            trusted.push(":");
        }
        trusted.push(&profile);
        cmd.env("TRURETURING_REG_CONFIG_DIR", profile)
            .env("MISE_TRUSTED_CONFIG_PATHS", trusted)
            .env("MISE_QUIET", "1")
            .env("MISE_LOG_LEVEL", "error");
    }
    for key in [
        "MAKEFLAGS",
        "MFLAGS",
        "MAKELEVEL",
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "LEAN_SKIP_LOCK",
    ] {
        cmd.env_remove(key);
    }

    if let Case::Unrelated = selected {
        let other = dir.join("other repository");
        copy_sources(repo, &other)?;
        git(&other, &["init", "--quiet"], None)?;
    }
    if matches!(selected, Case::Reader) {
        return crate::reader::run(repo, dir, &cmd, commands, report);
    }
    if !matches!(selected, Case::MissingIdentity) {
        builds::run(dir, &cmd, commands, report, selected);
        return Ok(());
    }

    let other = dir.join("not a repository");
    copy_sources(repo, &other)?;
    cmd.current_dir(other)
        .args([WRAPPER, "--build", "D5.Probe"]);
    commands
        .start(cmd)
        .map_err(|error| path_error(error, Path::new("bash")))?
        .missing_identity(report);
    Ok(())
}

pub fn run(repo: &Path, commands: &mut impl Commands, selected: Case) -> Report {
    let mut report = Report::default();
    let dir = match tempfile::Builder::new()
        .prefix("lean-build-lock-")
        // The random suffix length is visible in shortened Make diagnostics.
        .rand_bytes(8)
        .tempdir()
    {
        Ok(dir) => dir,
        Err(error) => {
            report.errors.push(error);
            return report;
        }
    };
    if let Err(error) = scenario(repo, dir.path(), commands, &mut report, selected) {
        report.errors.push(error);
    }
    if let Err(error) = dir.close() {
        report.errors.push(error);
    }
    report
}
