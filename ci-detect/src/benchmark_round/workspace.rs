//! Keep the measured checkout at its prepared absolute path while the released
//! request runtime owns tools/. Admission uses its separate paired Git checkout.
use super::{LOCK, Result, absent, checked, output, policy, require};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const SLOT: &str = "Meta/lean-report-slot";
const CONFIG: &str = "tools/lean-inspector-reg/.lake/config";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Originals {
    tools: bool,
    release: bool,
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(kind) if kind.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn real_directory(path: &Path) -> Result<()> {
    require(
        fs::symlink_metadata(path)?.is_dir(),
        format!("expected a directory at {}", path.display()),
    )
}

struct Workspace<'a> {
    root: &'a Path,
    state: PathBuf,
    _lock: fs::File,
}

impl<'a> Workspace<'a> {
    fn acquire(root: &'a Path) -> Result<Self> {
        // This lock is per checkout. Keep it across the whole round, including
        // child requests that can briefly outlive the coordinating process.
        let lock = fs::File::open(root)?;
        lock.lock()?;
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            if unsafe { libc::fcntl(lock.as_raw_fd(), libc::F_SETFD, 0) } == -1 {
                return Err(io::Error::last_os_error().into());
            }
        }
        real_directory(&root.join("Meta"))?;
        let git = |option: &str| -> Result<PathBuf> {
            let bytes = output(
                Command::new("git")
                    .current_dir(root)
                    .args(["rev-parse", option]),
            )?;
            use std::os::unix::ffi::OsStrExt;
            Ok(PathBuf::from(std::ffi::OsStr::from_bytes(
                bytes.strip_suffix(b"\n").unwrap_or(&bytes),
            )))
        };
        require(
            git("--show-toplevel")? == root,
            "round requires the checkout root",
        )?;
        // Keep recovery instructions outside the contents supplied by the checkout.
        let state = git("--absolute-git-dir")?.join("benchmark-round-workspace");
        let workspace = Self {
            root,
            state,
            _lock: lock,
        };
        workspace.restore()?;
        Ok(workspace)
    }

    fn restore(&self) -> Result<()> {
        if absent(&self.state)? {
            return Ok(());
        }
        real_directory(&self.state)?;
        let originals: Originals = super::read(&self.state.join("originals.json"))?;
        for (name, backup, present) in [
            ("tools", "tools", originals.tools),
            (LOCK, "release", originals.release),
        ] {
            let saved = self.state.join(backup);
            let active = self.root.join(name);
            let has_backup = !absent(&saved)?;
            match policy::restore_workspace_path(present, has_backup) {
                Some(true) => {
                    remove(&active)?;
                    fs::rename(saved, active)?;
                }
                Some(false) => remove(&active)?,
                None => require(
                    !absent(&active)?,
                    "missing original benchmark workspace entry",
                )?,
            }
        }
        remove(&self.root.join(SLOT))?;
        // Atomically retire the recovery record before deleting it. An interruption
        // after this rename leaves the restored checkout fully usable.
        let finished = tempfile::tempdir_in(self.state.parent().unwrap())?;
        fs::rename(&self.state, finished.path().join("restored"))?;
        Ok(())
    }

    fn activate(&self, area: &Path, profile: &Path) -> Result<()> {
        let root = self.root;
        require(
            output(
                Command::new("git")
                    .current_dir(root)
                    .args(["ls-files", "-z", "--", "tools"]),
            )?
            .is_empty(),
            "historical tools are tracked in the request checkout",
        )?;
        require(
            absent(&root.join(SLOT))?,
            "request checkout already contains the report slot",
        )?;
        require(
            profile.is_absolute() && fs::symlink_metadata(profile)?.is_file(),
            "expected a regular report slot profile",
        )?;
        let config = area.join("prepared-lake-config");
        real_directory(&config)?;
        let originals = Originals {
            tools: !absent(&root.join("tools"))?,
            release: !absent(&root.join(LOCK))?,
        };
        let staged = tempfile::tempdir_in(self.state.parent().unwrap())?;
        super::write_new(&staged.path().join("originals.json"), &originals)?;
        fs::rename(staged.path(), &self.state)?;
        if originals.tools {
            fs::rename(root.join("tools"), self.state.join("tools"))?;
        }
        if originals.release {
            fs::rename(root.join(LOCK), self.state.join("release"))?;
        }
        super::inputs::independent(root)?;
        let destination = root.join(CONFIG);
        fs::create_dir_all(destination.parent().unwrap())?;
        checked(Command::new("cp").arg("-a").arg(config).arg(destination))?;
        fs::create_dir(root.join(SLOT))?;
        fs::copy(profile, root.join(SLOT).join("mise.toml"))?;
        Ok(())
    }
}

pub(super) fn with_request_workspace<T>(
    root: &Path,
    area: &Path,
    profile: &Path,
    run: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let workspace = Workspace::acquire(root)?;
    let result = workspace.activate(area, profile).and_then(|()| run());
    workspace.restore()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn restores_tools_lock_and_slot_on_failure_and_retry() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path().canonicalize()?;
        let area = tempfile::tempdir()?;
        checked(Command::new("git").current_dir(&root).args(["init", "-q"]))?;
        fs::create_dir(root.join("Meta"))?;
        let config = area.path().join("prepared-lake-config");
        fs::create_dir(&config)?;
        fs::write(config.join("trace"), "trace")?;
        let profile = area.path().join("mise.toml");
        fs::write(&profile, "control")?;
        for (tools, lock) in [(false, false), (true, true), (true, false), (false, true)] {
            if tools {
                fs::create_dir_all(root.join("tools/benchmarks"))?;
                fs::write(root.join("tools/benchmarks/scoped_report.py"), "historical")?;
            }
            if lock {
                symlink("original-missing-target", root.join(LOCK))?;
            }
            let run = || -> Result<()> {
                require(absent(&root.join(LOCK))?, "old lock active")?;
                assert_eq!(fs::read(root.join(CONFIG).join("trace"))?, b"trace");
                assert_eq!(fs::read(root.join(SLOT).join("mise.toml"))?, b"control");
                assert!(absent(&root.join("tools/benchmarks"))?);
                fs::write(root.join("tools/generated"), "generated")?;
                Err("measured consumer failed".into())
            };
            let failed = with_request_workspace(&root, area.path(), &profile, run).unwrap_err();
            assert_eq!(failed.to_string(), "measured consumer failed");
            // Reopen a round that terminated after activation, before normal cleanup.
            let interrupted = Workspace::acquire(&root)?;
            interrupted.activate(area.path(), &profile)?;
            drop(interrupted);
            with_request_workspace(&root, area.path(), &profile, || Ok(()))?;
            assert!(absent(&root.join(SLOT))? && absent(&root.join("tools/generated"))?);
            assert_eq!(!absent(&root.join(LOCK))?, lock);
            assert_eq!(!absent(&root.join("tools"))?, tools);
            if tools {
                assert_eq!(
                    fs::read(root.join("tools/benchmarks/scoped_report.py"))?,
                    b"historical"
                );
                remove(&root.join("tools"))?;
            }
            if lock {
                assert_eq!(
                    fs::read_link(root.join(LOCK))?,
                    Path::new("original-missing-target")
                );
                remove(&root.join(LOCK))?;
            }
        }
        // Pre-existing slots and tracked tools fail before any caller files move.
        fs::create_dir(root.join(SLOT))?;
        fs::write(root.join(SLOT).join("owned"), b"keep")?;
        assert!(with_request_workspace(&root, area.path(), &profile, || Ok(())).is_err());
        assert_eq!(fs::read(root.join(SLOT).join("owned"))?, b"keep");
        remove(&root.join(SLOT))?;
        fs::create_dir(root.join("tools"))?;
        fs::write(root.join("tools/tracked"), b"keep")?;
        checked(
            Command::new("git")
                .current_dir(&root)
                .args(["add", "tools/tracked"]),
        )?;
        assert!(with_request_workspace(&root, area.path(), &profile, || Ok(())).is_err());
        assert_eq!(fs::read(root.join("tools/tracked"))?, b"keep");
        Ok(())
    }
}
