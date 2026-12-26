//! Per-method repository construction and observations of the supplied inputs.
use crate::{
    diagnostic,
    policy::{self, Case, DirectoryAccess},
    process::decode_text,
    quoted_os,
    subject::{Fields, Subject},
};
use nix::{
    dir::Dir,
    fcntl::{AtFlags, OFlag},
    sys::stat::{self, FileStat, Mode, SFlag},
    unistd::{AccessFlags, access, geteuid},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    os::{
        fd::AsFd,
        unix::{
            fs::{FileTypeExt, PermissionsExt},
            process::ExitStatusExt,
        },
    },
    path::{Path, PathBuf},
    process::Command,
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

fn write(root: &Path, file: &str, data: impl AsRef<[u8]>) -> io::Result<()> {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("fixture filename"))?;
    fs::write(&path, data).map_err(|e| path_error(e, &path))
}

const REV: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "ffffffffffffffffffffffffffffffffffffffff";
const SOURCE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DISPATCH: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const TOOLCHAIN: &str = "leanprover/lean4:v4.33.0\n";
const SCRIPT: &str = "tools/scripts/worktree";
const LAYERS: [&str; 2] = ["dependency", "project"];

enum Problem {
    Failure(String),
    Error(io::Error),
}

impl From<io::Error> for Problem {
    fn from(e: io::Error) -> Self {
        Self::Error(e)
    }
}

type Check<T = ()> = Result<T, Problem>;

fn require(ok: bool, detail: impl Into<String>) -> Check {
    if ok {
        Ok(())
    } else {
        Err(Problem::Failure(detail.into()))
    }
}

fn verdict(result: Check) -> io::Result<Option<String>> {
    match result {
        Ok(()) => Ok(None),
        Err(Problem::Failure(reason)) => Ok(Some(reason)),
        Err(Problem::Error(error)) => Err(error),
    }
}

fn manifest(root: &Path, packages: &str, version: bool) -> io::Result<()> {
    let metadata = if version {
        r#", "version": "metadata""#
    } else {
        ""
    };
    write(
        root,
        "lake-manifest.json",
        format!(r#"{{"packages": [{packages}]{metadata}}}"#),
    )
}

fn mathlib(rev: &str, tag: &str) -> String {
    format!(r#"{{"name": "mathlib", "rev": "{rev}", "inputRev": "{tag}"}}"#)
}

fn prepare(repo: &Path, fixture: &mut Option<Fixture>) -> io::Result<PathBuf> {
    let dir = tempfile::Builder::new()
        .prefix("tmp")
        .rand_bytes(8)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let root = dir.path().to_owned();
    let anchor = Dir::open(&root, DIRECTORY, Mode::empty())?;
    *fixture = Some(Fixture { dir, anchor });
    manifest(&root, &mathlib(REV, "v1"), false)?;
    write(&root, "lean-toolchain", TOOLCHAIN)?;
    write(
        &root,
        "lakefile.toml",
        "name = \"fixture\"\n[leanOptions]\nmaxRecDepth = 1000\n",
    )?;
    write(&root, "Trureturing.lean", "import D5.A\n")?;
    write(&root, "D5/A.lean", "def a := 1\n")?;
    write(
        &root,
        "Meta/FILEMAP.toml",
        "files = [{pattern = \"Meta/ci-cache-paths.json\"}]\n",
    )?;
    let file = repo.join("Meta/ci-cache-paths.json");
    let info = fs::metadata(&file).map_err(|e| path_error(e, &file))?;
    if info.file_type().is_fifo() {
        return Err(io::Error::other(format!(
            "cache registration is a named pipe: {}",
            file.display()
        )));
    }
    let bytes = fs::read(&file).map_err(|e| path_error(e, &file))?;
    write(&root, "Meta/ci-cache-paths.json", decode_text(&bytes)?)?;
    Ok(root)
}

pub fn run(
    repo: &Path,
    case: Case,
    subject: &mut impl Subject,
    fixture: &mut Option<Fixture>,
    mut record: impl FnMut(Option<&str>, io::Result<Option<String>>) -> io::Result<()>,
) -> io::Result<()> {
    let root = match prepare(repo, fixture) {
        Ok(root) => root,
        Err(e) => return record(None, Err(e)),
    };
    let mut inputs = Inputs {
        repo,
        root: &root,
        subject,
    };
    let result = match case {
        Case::Snapshots => inputs.snapshots(),
        Case::Invalid => inputs.invalid(),
        Case::Revision => inputs.revisions(),
        Case::Platforms | Case::Manual => {
            if let Err(e) = inputs.subject.load(repo, case == Case::Platforms) {
                return record(None, Err(e));
            }
            if case == Case::Platforms {
                for (system, machine, expected) in [
                    ("Linux", "x86_64", "linux-x64"),
                    ("Linux", "aarch64", "linux-arm64"),
                    ("Darwin", "arm64", "darwin-arm64"),
                ] {
                    if let Err(e) = inputs.platform(system, machine, expected) {
                        record(Some(&format!("(platform='{expected}')")), verdict(Err(e)))?;
                    }
                }
                return Ok(());
            }
            let mut keys = match inputs.manual_keys(&[]) {
                Ok(keys) => keys,
                Err(error) => return record(None, Err(error)),
            };
            if let Err(problem) = permissions(&keys, 0) {
                return record(None, verdict(Err(problem)));
            }
            for &defect in DEFECTS {
                // Only the assignment is inside the defect subtest. A raised
                // call leaves the last successful result bound to keys.
                match inputs.manual_keys(defect) {
                    Ok(next) => keys = next,
                    Err(error) => {
                        let description = defect
                            .iter()
                            .map(|(k, v)| format!("'{k}': '{v}'"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        record(Some(&format!("(defect={{{description}}})")), Err(error))?;
                    }
                }
                if let Err(problem) = permissions(&keys, defect.len()) {
                    return record(None, verdict(Err(problem)));
                }
            }
            return Ok(());
        }
    };
    record(None, verdict(result))
}

const DEFECTS: &[&[(&str, &str)]] = &[
    &[("STRATALINT_CACHE_SOURCE_VALIDATED", "false")],
    &[
        ("STRATALINT_CACHE_SOURCE_REF", "refs/heads/integration-seed"),
        ("GITHUB_REF", "refs/heads/dev"),
    ],
    &[("STRATALINT_CACHE_SOURCE_REF", "refs/heads/topic")],
    &[("STRATALINT_CACHE_SOURCE_COMMIT", DISPATCH)],
    &[(
        "STRATALINT_CACHE_CHECKED_OUT_SHA",
        "cccccccccccccccccccccccccccccccccccccccc",
    )],
    &[(
        "STRATALINT_CACHE_SOURCE_COMMIT",
        "0000000000000000000000000000000000000000",
    )],
];

struct Inputs<'a, S> {
    repo: &'a Path,
    root: &'a Path,
    subject: &'a mut S,
}

fn permissions(keys: &impl Fields, overrides: usize) -> Check {
    for name in ["save_allowed", "project_save_allowed"] {
        let observed = keys.truth(name)?;
        require(
            policy::manual(overrides, observed),
            format!("unexpected {name}: {observed}"),
        )?;
    }
    Ok(())
}

impl<S: Subject> Inputs<'_, S> {
    fn manual_keys(&mut self, defect: &[(&str, &str)]) -> io::Result<S::Keys> {
        let mut env = BTreeMap::from([
            ("GITHUB_RUN_ID", "17"),
            ("GITHUB_RUN_ATTEMPT", "2"),
            ("STRATALINT_CACHE_WRITES", "true"),
            ("STRATALINT_CHECK_SUCCEEDED", "true"),
            ("STRATALINT_REPORT_SUCCEEDED", "true"),
            ("GITHUB_EVENT_NAME", "workflow_dispatch"),
            ("GITHUB_REF", "refs/heads/dev"),
            ("GITHUB_SHA", DISPATCH),
            ("STRATALINT_CACHE_CHECKED_OUT_SHA", SOURCE),
            ("STRATALINT_CACHE_SOURCE_REF", "refs/heads/dev"),
            ("STRATALINT_CACHE_SOURCE_COMMIT", SOURCE),
            ("STRATALINT_CACHE_SOURCE_VALIDATED", "true"),
        ]);
        env.extend(defect.iter().copied());
        self.subject
            .keys(self.root, &env.into_iter().collect::<Vec<_>>(), None)
    }

    fn platform(&mut self, system: &'static str, machine: &'static str, expected: &str) -> Check {
        let keys = self.subject.keys(
            self.root,
            &[("GITHUB_RUN_ID", "12"), ("GITHUB_RUN_ATTEMPT", "1")],
            Some((system, machine)),
        )?;
        let check = |path: &[&str], wanted: &str| {
            let value = keys.text(path)?;
            let ok = policy::platform_field(
                value.is_some(),
                value.as_deref().unwrap_or_default().as_bytes(),
                wanted.as_bytes(),
            );
            require(
                ok,
                format!("{}: expected {wanted}, got {value:?}", path.join(".")),
            )
        };
        check(&["partition"], &format!("{REV}/{expected}"))?;
        check(
            &["release_prefix"],
            &format!("lean-cache-v2-{REV}-{expected}-"),
        )?;
        for (layer, generation) in [("dependency", "dependency-v4"), ("project", "project-push")] {
            let prefix = format!("lean-{generation}-{REV}-{expected}-");
            check(&[layer, "restore_prefix"], &prefix)?;
            check(&[layer, "key"], &format!("{prefix}12-1"))?;
        }
        Ok(())
    }

    fn execute(&mut self, command: &mut Command) -> Check<(i32, String, String)> {
        let result = self.subject.command(command.current_dir(self.repo))?;
        Ok((
            result
                .status
                .code()
                .unwrap_or_else(|| -result.status.signal().unwrap_or(1)),
            decode_text(&result.stdout)?,
            decode_text(&result.stderr)?,
        ))
    }

    fn partition(&mut self) -> Check<(i32, String, String)> {
        self.execute(
            Command::new("bash")
                .arg(self.repo.join(SCRIPT).join("lean-cache-input.sh"))
                .args(["partition", "--repository"])
                .arg(self.root),
        )
    }

    fn invalid(&mut self) -> Check {
        let resolved = format!(r#"{{"name": "mathlib", "rev": "{REV}"}}"#);
        for packages in [
            String::new(),
            format!(r#"{{"name": "mathlib", "inputRev": "{REV}"}}"#),
            r#"{"name": "mathlib", "rev": "v4.33.0"}"#.to_owned(),
            format!("{resolved}, {resolved}"),
        ] {
            manifest(self.root, &packages, false)?;
            let (code, stdout, stderr) = self.partition()?;
            require(
                policy::reject_invalid(code, stdout.as_bytes()),
                format!("expected status 2 and empty stdout, got {code}: {stdout}{stderr}"),
            )?;
        }
        Ok(())
    }

    fn revisions(&mut self) -> Check {
        self.check_revision(false)?;
        manifest(self.root, &mathlib(REV, "another-tag"), true)?;
        write(self.root, "lean-toolchain", "different spelling\n")?;
        write(self.root, "D5/A.lean", "def a := 2\n")?;
        write(self.root, "lakefile.toml", "keywords = [\"different\"]\n")?;
        self.check_revision(false)?;
        manifest(self.root, &mathlib(OTHER, "another-tag"), true)?;
        self.check_revision(true)
    }

    fn check_revision(&mut self, changed: bool) -> Check {
        let (code, out, err) = self.partition()?;
        require(policy::status(code, false), format!("0 != {code}: {err}"))?;
        let actual = out.trim_matches(is_space);
        require(
            policy::revision(actual.as_bytes(), REV.as_bytes(), OTHER.as_bytes(), changed),
            format!("unexpected partition: {actual:?}"),
        )
    }

    fn keys_cli(
        &mut self,
        run: &str,
        attempt: &str,
        event: &str,
        reference: &str,
        success: &str,
    ) -> Check<Snapshot> {
        let (code, out, err) = self.execute(
            Command::new("python3")
                .arg(self.repo.join(SCRIPT).join("lean_actions.py"))
                .args(["keys", "--repository"])
                .arg(self.root)
                .envs([
                    ("GITHUB_RUN_ID", run),
                    ("GITHUB_RUN_ATTEMPT", attempt),
                    ("GH_TOKEN", ""),
                    ("GITHUB_EVENT_NAME", event),
                    ("GITHUB_REF", reference),
                    ("GITHUB_REF_PROTECTED", "true"),
                    ("GITHUB_SHA", SOURCE),
                    ("CANDIDATE_SHA", SOURCE),
                    ("STRATALINT_CACHE_WRITES", "true"),
                    ("STRATALINT_CHECK_SUCCEEDED", success),
                ]),
        )?;
        require(policy::status(code, false), format!("0 != {code}: {err}"))?;
        Snapshot::parse(&out)
    }

    fn snapshots(&mut self) -> Check {
        let first = self.keys_cli("12", "1", "push", "refs/heads/dev", "true")?;
        let update = |revision| {
            manifest(
                self.root,
                &format!(
                    r#"{}, {{"name": "other", "rev": "{OTHER}"}}"#,
                    mathlib(revision, "another-tag")
                ),
                false,
            )
        };
        update(REV)?;
        write(self.root, "lean-toolchain", "changed\n")?;
        write(
            self.root,
            "lakefile.toml",
            "[leanOptions]\nmaxRecDepth = 2000\n",
        )?;
        write(self.root, "D5/A.lean", "def a := 2\n")?;
        let second = self.keys_cli("13", "2", "pull_request", "refs/pull/42/merge", "true")?;
        require(
            policy::snapshot_write(true, true, first.allowed),
            "protected push must permit saving",
        )?;
        let (system, arch) = (first.get("os")?, first.get("arch")?);
        use std::fmt::Write;
        let mut pinned = format!("elan-pinned-{system}-{arch}-");
        for byte in Sha256::digest(TOOLCHAIN.as_bytes()) {
            write!(pinned, "{byte:02x}").expect("writing to a String");
        }
        let elan = first.get("elan_key")?;
        require(
            policy::exact(elan.as_bytes(), pinned.as_bytes()),
            "incorrect pinned Elan key",
        )?;
        first.forbid(b"elan_restore")?;
        require(
            policy::separate(elan.as_bytes(), second.get("elan_key")?.as_bytes()),
            "unchanged Elan key",
        )?;
        require(
            policy::snapshot_write(false, true, second.allowed),
            "pull request can save",
        )?;
        for (run, event, reference, success) in [
            ("14", "push", "refs/heads/dev", "false"),
            ("16", "pull_request", "refs/pull/42/head", "true"),
            ("17", "pull_request", "refs/pull/0/merge", "true"),
            ("18", "pull_request", "refs/heads/dev", "true"),
        ] {
            let row = self.keys_cli(run, "1", event, reference, success)?;
            require(
                policy::snapshot_write(event == "push", success == "true", row.allowed),
                format!("unexpected save_allowed for run {run}"),
            )?;
        }
        update(OTHER)?;
        let upgraded = self.keys_cli("15", "1", "push", "refs/heads/dev", "true")?;
        let release = first.get("release_prefix")?.as_bytes();
        require(
            policy::exact(release, second.get("release_prefix")?.as_bytes()),
            "release prefix changed without revision",
        )?;
        require(
            policy::separate(release, upgraded.get("release_prefix")?.as_bytes()),
            "release prefix did not change with revision",
        )?;
        for layer in LAYERS {
            let prefix = format!("{layer}_restore_prefix");
            let key = format!("{layer}_key");
            let original = first.get(&prefix)?.as_bytes();
            require(
                policy::layer_prefix(original, second.get(&prefix)?.as_bytes(), REV.as_bytes()),
                format!("unexpected {layer} restore prefix"),
            )?;
            require(
                policy::run_keys(
                    first.get(&key)?.as_bytes(),
                    second.get(&key)?.as_bytes(),
                    b"12-1",
                    b"13-2",
                ),
                format!("unexpected {layer} run keys"),
            )?;
            require(
                policy::separate(original, upgraded.get(&prefix)?.as_bytes()),
                format!("{layer} prefix did not change with revision"),
            )?;
        }
        Ok(())
    }
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

struct Snapshot {
    fields: BTreeMap<String, String>,
    allowed: bool,
}

impl Snapshot {
    fn parse(text: &str) -> Check<Self> {
        let mut row = Self {
            fields: BTreeMap::new(),
            allowed: false,
        };
        // Captured text already has universal newlines. Ignore only the
        // receipt prefix, split on the first '=' and keep the last duplicate.
        for line in text.split_terminator([
            '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ]) {
            if line.starts_with("LEAN_ACTIONS_CACHE ") {
                continue;
            }
            let (name, value) = line
                .split_once('=')
                .ok_or_else(|| io::Error::other("ValueError: expected a key=value line"))?;
            row.fields.insert(name.into(), value.into());
        }
        require(
            policy::exact(
                row.get("project_key")?.as_bytes(),
                row.get("project_restore_key")?.as_bytes(),
            ),
            "project restore key mismatch",
        )?;
        row.forbid(b"report_")?;
        row.allowed = policy::save(row.get("save_allowed")?.as_bytes());
        for layer in LAYERS {
            for key in ["restore_prefix", "key", "path"] {
                row.get(&format!("{layer}_{key}"))?;
            }
        }
        Ok(row)
    }

    fn forbid(&self, prefix: &[u8]) -> Check {
        for name in self.fields.keys() {
            if policy::prefix(name.as_bytes(), prefix) {
                return Err(Problem::Failure(format!("unexpected field {name}")));
            }
        }
        Ok(())
    }

    fn get(&self, key: &str) -> Check<&str> {
        self.fields
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| Problem::Error(io::Error::other(format!("KeyError: '{key}'"))))
    }
}
