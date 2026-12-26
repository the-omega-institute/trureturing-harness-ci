//! Exercise the reader supplied by the linked checkout against a dirty donor.
use crate::fixture::{ADAPTER, check_status, checked, git_command, path_error};
use crate::policy::{self, ReaderCheck};
use crate::process::{Commands, decode_text};
use crate::{Report, builds};
use nix::unistd::{AccessFlags, access};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const PACKAGE: &str = ".lake/packages/dep";
const PINNED: &str = "def dep := 1\n";

// which("git") runs in the original repository, before the fixture's bin
// is added. Preserve the actual PATH spelling, even for relative entries.
pub(super) fn find_git(repo: &Path, path: &OsStr) -> io::Result<PathBuf> {
    env::split_paths(path)
        .map(|dir| dir.join("git"))
        .find(|entry| {
            let file = repo.join(entry);
            access(&file, AccessFlags::X_OK).is_ok() && !file.is_dir()
        })
        .ok_or_else(|| {
            io::Error::other("TypeError: expected str, bytes or os.PathLike object, not NoneType")
        })
}

fn prepare(
    repo: &Path,
    donor: &Path,
    reader: &Path,
    commands: &mut impl Commands,
) -> io::Result<String> {
    for package in [donor, reader] {
        let parent = package.parent().expect("package parent");
        fs::create_dir_all(parent).map_err(|error| path_error(error, parent))?;
        fs::create_dir(package).map_err(|error| path_error(error, package))?;
        checked(
            commands,
            &mut git_command(repo, package, &["init", "--quiet"]),
        )?;
    }
    let source = donor.join("Dep.lean");
    fs::write(&source, PINNED).map_err(|error| path_error(error, &source))?;
    checked(
        commands,
        &mut git_command(repo, donor, &["add", "Dep.lean"]),
    )?;
    checked(
        commands,
        &mut git_command(
            repo,
            donor,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--quiet",
                "--no-gpg-sign",
                "-m",
                "dep",
            ],
        ),
    )?;
    // check_output(text=True) forwards stderr and decodes stdout before
    // checking the status. Other Git invocations capture opaque bytes.
    let mut rev = git_command(repo, donor, &["rev-parse", "HEAD"]);
    let output = commands
        .capture(rev.stderr(Stdio::inherit()))
        .map_err(|error| path_error(error, Path::new("git")))?;
    let revision = decode_text(&output.stdout)?;
    check_status(&rev, output.status)?;
    fs::write(&source, "def dep := 2\n").map_err(|error| path_error(error, &source))?;
    let build = donor.join(".lake/build");
    fs::create_dir_all(&build).map_err(|error| path_error(error, &build))?;
    let product = build.join("Dep.olean");
    fs::File::options()
        .create(true)
        .append(true)
        .open(&product)
        .map_err(|error| path_error(error, &product))?;
    checked(
        commands,
        &mut git_command(
            repo,
            reader,
            &["remote", "add", "origin", "https://unreachable.invalid/dep"],
        ),
    )?;
    Ok(revision.trim().to_owned())
}

pub fn run(
    repo: &Path,
    dir: &Path,
    template: &Command,
    commands: &mut impl Commands,
    report: &mut Report,
) -> io::Result<()> {
    let donor = dir.join("main checkout").join(PACKAGE);
    let linked = dir.join("worktree one");
    let reader = linked.join(PACKAGE);
    let revision = prepare(repo, &donor, &reader, commands)?;
    let git = commands.reader_git(repo)?;
    for args in [
        &[
            "fetch",
            "--tags",
            "--force",
            "--filter=tree:0",
            "origin",
            &revision,
        ][..],
        &["checkout", "--detach", &revision],
        &["remote", "prune", "origin"],
    ] {
        let mut adapter = Command::new(linked.join(ADAPTER));
        crate::fixture::copy_environment(template, &mut adapter);
        adapter
            .current_dir(&reader)
            .args(args)
            .env("STRATALINT_LEAN_READER_GIT", &git)
            .env("GIT_ALLOW_PROTOCOL", "file");
        checked(commands, &mut adapter)?;
    }
    let source = reader.join("Dep.lean");
    let bytes = fs::read(&source).map_err(|error| path_error(error, &source))?;
    let actual = decode_text(&bytes)?;
    let matches = policy::exact_line(PINNED.as_bytes(), actual.as_bytes());
    // The second filesystem observation belongs only to the second assertion.
    let products = matches && reader.join(".lake").exists();
    report.failure = match policy::reader_check(matches, products) {
        ReaderCheck::WrongSource => Some(builds::line_difference(PINNED, &actual)),
        ReaderCheck::CopiedProducts => Some("True is not false".into()),
        ReaderCheck::Passed => None,
    };
    Ok(())
}
