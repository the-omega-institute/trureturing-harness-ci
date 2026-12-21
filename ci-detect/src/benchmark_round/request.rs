use super::{REPORT, Result, absent, checked, inputs, output, policy, program, require, write_new};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Restored {
    pub hits: Vec<String>,
    pub bytes: u64,
}

pub(super) fn artifact_id(value: &str) -> bool {
    !value.starts_with('0') && !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn repository_part(value: &str) -> bool {
    !value.is_empty()
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn restore(
    root: &Path,
    area: &Path,
    scenario: &str,
    artifact: &str,
    driver: &str,
    reviewed: bool,
) -> Result<Restored> {
    let repo = env::var("GITHUB_REPOSITORY")?;
    require(
        repo.split_once('/')
            .is_some_and(|(owner, project)| repository_part(owner) && repository_part(project)),
        "invalid Actions repository",
    )?;
    let stage = tempfile::tempdir_in(area)?;
    let directory = stage.path();
    let archive = directory.join("download.zip");
    checked(
        Command::new("gh")
            .args([
                "api",
                &format!("repos/{repo}/actions/artifacts/{artifact}/zip"),
            ])
            .stdout(Stdio::from(fs::File::create_new(&archive)?)),
    )?;
    let bytes = archive.metadata()?.len();
    let members = output(Command::new("/usr/bin/unzip").arg("-Z1").arg(&archive))?;
    let mut listed = std::str::from_utf8(&members)?.lines().collect::<Vec<_>>();
    listed.sort_unstable();
    require(
        listed == ["index.json", "report.tar.gz"],
        "unexpected Actions artifact members",
    )?;
    // Read exact named members to exclusive files, so ZIP paths and attributes
    // never take part in filesystem extraction.
    for member in listed {
        checked(
            Command::new("/usr/bin/unzip")
                .arg("-p")
                .arg(&archive)
                .arg(member)
                .stdout(Stdio::from(fs::File::create_new(directory.join(member))?)),
        )?;
    }
    fs::remove_file(archive)?;
    let mut restore = Command::new(program("BENCH_ROUND_RESTORE")?);
    if reviewed {
        restore.arg("reviewed-restore").arg(root);
    } else {
        restore
            .arg("restore")
            .arg(root)
            .arg(program("BENCH_ROUND_WORKSPACE")?);
    }
    let result = output(
        restore
            .arg(area.join("reference.json"))
            .arg(directory)
            .arg(area.join(format!("{scenario}.sha256")))
            .args([scenario, driver]),
    )?;
    Ok(Restored {
        hits: serde_json::from_slice(&result)?,
        bytes,
    })
}

pub(super) fn run(root: &Path, area: &Path, directory: &Path, scenario: usize) -> Result<()> {
    inputs::independent(root)?;
    let driver = env::var("STRATALINT_SCOPED_REPORT_DRIVER")?;
    let workers = env::var("STRATALINT_NATIVE_REPORT_WORKERS")?.parse()?;
    let artifact = env::var("BENCH_ARTIFACT")?;
    require(
        matches!(driver.as_str(), "direct" | "lake")
            && policy::request_mode(scenario, driver == "direct", workers, !artifact.is_empty())
            && (artifact.is_empty() || artifact_id(&artifact)),
        "invalid request driver, workers or artifact",
    )?;
    let workspace = program("BENCH_ROUND_WORKSPACE")?;
    let utility = workspace
        .canonicalize()?
        .parent()
        .ok_or("missing workspace directory")?
        .join("managed/StrataLint.Lean.dll");
    require(utility.is_file(), "missing workspace utility reader")?;
    let inspector = program("BENCH_ROUND_INSPECTOR")?;
    let path = env::join_paths(
        std::iter::once(
            inspector
                .parent()
                .ok_or("missing Inspector directory")?
                .to_owned(),
        )
        .chain(env::split_paths(
            &env::var_os("PATH").ok_or("missing fenced PATH")?,
        )),
    )?;
    let roots = fs::read_to_string(area.join("targets"))?;
    require(!roots.trim().is_empty(), "empty scoped report targets")?;
    require(
        absent(&directory.join(REPORT))?
            && absent(&directory.join("restored.json"))?
            && absent(&directory.join("logs"))?,
        "request output directory already used",
    )?;
    let restored = if artifact.is_empty() {
        Restored {
            hits: Vec::new(),
            bytes: 0,
        }
    } else {
        restore(
            root,
            area,
            super::SCENARIOS[scenario],
            &artifact,
            &driver,
            false,
        )?
    };
    write_new(&directory.join("restored.json"), &restored)?;
    checked(
        Command::new(workspace)
            .arg("--host-root")
            .arg(root)
            .args(["report", roots.trim()])
            .env("PATH", path)
            .env("STRATALINT_LEAN_PRODUCER_DLL", utility)
            .env("LEAN_REPORT", directory.join(REPORT))
            .env("STRATALINT_LEAN_REPORT_LOG_DIR", directory.join("logs")),
    )
}

/// The selected historical Makefile owns the report producer and its registered inputs.
pub(super) fn reviewed(root: &Path, area: &Path, directory: &Path, scenario: usize) -> Result<()> {
    inputs::reviewed_pin(root)?;
    let driver = env::var("STRATALINT_SCOPED_REPORT_DRIVER")?;
    let workers = env::var("STRATALINT_NATIVE_REPORT_WORKERS")?.parse()?;
    let artifact = env::var("BENCH_ARTIFACT")?;
    require(
        matches!(driver.as_str(), "direct" | "lake")
            && policy::request_mode(scenario, driver == "direct", workers, !artifact.is_empty())
            && (artifact.is_empty() || artifact_id(&artifact)),
        "invalid reviewed request",
    )?;
    let targets = fs::read_to_string(area.join("targets"))?;
    require(
        !targets.trim().is_empty()
            && absent(&directory.join(REPORT))?
            && absent(&directory.join("logs"))?,
        "empty targets or reused reviewed output",
    )?;
    let _: serde_json::Value = super::read(&area.join("reference.json"))?;
    let restored = if artifact.is_empty() {
        Restored {
            hits: Vec::new(),
            bytes: 0,
        }
    } else {
        restore(
            root,
            area,
            super::SCENARIOS[scenario],
            &artifact,
            &driver,
            true,
        )?
    };
    write_new(&directory.join("restored.json"), &restored)?;
    checked(
        Command::new("make")
            .current_dir(root)
            .arg("lean-report-scoped")
            .arg(format!("LEAN_TARGETS={}", targets.trim()))
            .env("LEAN_REPORT", directory.join(REPORT))
            .env("STRATALINT_LEAN_REPORT_LOG_DIR", directory.join("logs")),
    )
}

pub(super) fn prepare_state(root: &Path, area: &Path, names: &[String], local: bool) -> Result<()> {
    let state = root.join(inputs::STATE);
    for name in [
        "modules",
        "judge-inputs",
        "inputs",
        "report-candidates",
        "module-inputs.json",
        "report-format",
    ] {
        let path = state.join(name);
        if !absent(&path)? {
            if fs::symlink_metadata(&path)?.is_dir() {
                fs::remove_dir_all(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
    }
    if local {
        let source = area.join("local");
        let modules = state.join("modules");
        fs::create_dir_all(&modules)?;
        for name in names {
            for suffix in [".zip", ".zip.hash", ".zip.trace"] {
                let file = format!("{name}{suffix}");
                fs::copy(source.join(&file), modules.join(file))?;
            }
        }
        for name in ["judge-inputs", "report-candidates"] {
            let from = source.join(name);
            if !absent(&from)? {
                copy_tree(&from, &state.join(name))?;
            }
        }
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    require(
        fs::symlink_metadata(from)?.is_dir(),
        "unsafe local report directory",
    )?;
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            require(kind.is_file(), "unsafe local report member")?;
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

// This sandbox owns an ephemeral toolchain. Rename atomically beside Lake to
// reach toolchain-absolute invocations as well as PATH and LAKE_BIN.
pub(super) struct LakeGuard {
    lake: PathBuf,
    saved: PathBuf,
    marker: PathBuf,
    shim: PathBuf,
    _dir: tempfile::TempDir,
    active: bool,
}

impl LakeGuard {
    pub fn install(area: &Path) -> Result<Self> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let prefix = String::from_utf8(output(Command::new("lean").arg("--print-prefix"))?)?;
        let prefix = Path::new(prefix.trim());
        require(prefix.is_absolute(), "invalid Lean toolchain prefix")?;
        let lake = prefix.join("bin/lake");
        let saved = lake.with_file_name("lake.scoped-benchmark-original");
        require(
            lake.is_file() && absent(&saved)?,
            "missing Lake or existing Lake backup",
        )?;
        let dir = tempfile::tempdir_in(area)?;
        let shim = dir.path().join("lake");
        let marker = dir.path().join("attempts");
        fs::write(
            &shim,
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$BENCH_LAKE_MARKER\"\nexit 97\n",
        )?;
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755))?;
        // Reserve the backup without replacing a concurrent backup.
        fs::hard_link(&lake, &saved)?;
        let guard = Self {
            lake,
            saved,
            marker,
            shim,
            _dir: dir,
            active: true,
        };
        let link = guard._dir.path().join("toolchain-lake");
        // The replacement itself must live on the toolchain filesystem.
        let staging = tempfile::tempdir_in(guard.lake.parent().unwrap())?;
        let replacement = staging.path().join("lake");
        symlink(&guard.shim, &replacement)?;
        fs::rename(replacement, &guard.lake)?;
        let mut probe = Command::new(&guard.lake);
        guard.apply(probe.arg("probe"))?;
        require(
            probe.status()?.code() == Some(97) && guard.marker.is_file(),
            "Lake guard probe failed",
        )?;
        fs::rename(&guard.marker, link)?;
        Ok(guard)
    }

    pub fn apply(&self, command: &mut Command) -> Result<()> {
        let path = env::join_paths(std::iter::once(self._dir.path().to_owned()).chain(
            env::split_paths(&env::var_os("PATH").ok_or("missing fenced PATH")?),
        ))?;
        command
            .env("PATH", path)
            .env("LAKE_BIN", &self.shim)
            .env("BENCH_LAKE_MARKER", &self.marker);
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.restore()?;
        require(
            absent(&self.marker)?,
            "Lake invocation attempted during direct request",
        )
    }

    fn restore(&mut self) -> Result<()> {
        fs::rename(&self.saved, &self.lake)?;
        self.active = false;
        Ok(())
    }
}

impl Drop for LakeGuard {
    fn drop(&mut self) {
        if self.active {
            if let Err(error) = self.restore() {
                eprintln!("cannot restore Lake from {}: {error}", self.saved.display());
            }
        }
    }
}
