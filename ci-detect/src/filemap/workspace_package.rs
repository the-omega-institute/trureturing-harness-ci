use super::{Result, compiled_judge, facts, lean_report, release};
use std::{os::fd::OwnedFd, path::Path};

pub(super) struct Package {
    pub profile: &'static str,
    pub label: &'static str,
    pub releases: &'static [Release],
}

pub(super) struct Release {
    pub version: &'static str,
    /// Mise platform, release archive checksum and extracted command SHA-256.
    pub assets: &'static [(&'static str, &'static str, &'static str)],
}

impl Package {
    pub(super) fn native_digest(
        &self,
        version: &str,
        platform: &str,
        checksum: &str,
    ) -> Result<&'static str> {
        self.releases
            .iter()
            .find_map(|release| {
                release.assets.iter().find(|&&(name, digest, _)| {
                    crate::policy::filemap_workspace_release(
                        version,
                        platform,
                        checksum,
                        release.version,
                        name,
                        digest,
                    )
                })
            })
            .map(|&(_, _, native)| native)
            .ok_or_else(|| {
                format!(
                    "{}: expected the issued {} workspace",
                    self.profile, self.label
                )
            })
    }

    pub(super) fn identity(
        &self,
        tool: &toml::Table,
        platform: &str,
        asset: &str,
    ) -> Result<(&'static str, bool)> {
        let version = tool
            .get("version")
            .and_then(toml::Value::as_str)
            .unwrap_or("");
        let lake = crate::policy::filemap_native_lake(self.profile, version);
        compiled_judge::verify_transport(tool, platform, asset, lake)?;
        let checksum = tool["platforms"][platform]["checksum"]
            .as_str()
            .unwrap_or_default();
        Ok((self.native_digest(version, platform, checksum)?, lake))
    }

    pub fn open(&self, host: &Path) -> Result<OwnedFd> {
        self.open_selected(host).map(|(package, _)| package)
    }

    pub(super) fn open_selected(&self, host: &Path) -> Result<(OwnedFd, bool)> {
        const TOOL: &str = "http:trureturing-compiled-judge-runtime";
        const PROGRAM: &str = "trureturing-compiled-judge-runtime";
        let profile = self.profile;
        let directory = release::open_root(host)?;
        let source = release::read_plain_source(&directory, profile)?;
        let config: toml::Table = std::str::from_utf8(&source)
            .map_err(|error| error.to_string())?
            .parse()
            .map_err(|error| format!("{profile}: {error}"))?;
        let tool = config
            .get("tools")
            .and_then(|tools| tools.get(TOOL))
            .and_then(toml::Value::as_table)
            .ok_or_else(|| format!("{profile}: missing {TOOL}"))?;
        let (platform, asset, _) = compiled_judge::runtime_platform()?;
        let (native, lake) = self.identity(tool, platform, asset)?;
        let executable = lean_report::scoped_executable(host, profile, TOOL, PROGRAM)?;
        let package = release::open_root(executable.parent().unwrap())?;
        release::verified_package_member(&package, PROGRAM, Some(0o755), native)?;
        if lake {
            release::verified_package_member(
                &package,
                "runtime-files.txt",
                Some(0o644),
                "2731a22c3d95901a95af40b78ced5c8686487db54513345b8453677adc64af4a",
            )?;
        }
        Ok((package, lake))
    }
}

// Public builds can leave an ignored executable from the same snapshot.
// A tracked path or staged deletion always belongs to the checkout.
pub(super) fn staged_program_matches(
    host: &Path,
    path: &str,
    digest: &str,
    claimed: &std::collections::BTreeSet<String>,
) -> Result<bool> {
    let claimed = facts::claimed_path(path, claimed);
    let mut executable = true;
    let observed = if claimed {
        None
    } else {
        let root = release::open_root(host)?;
        release::read_package_member(&root, path, |mode| {
            executable = mode & 0o7777 == 0o755;
            true
        })?
        .map(|bytes| crate::sha256_hex(&bytes))
    };
    let selected = crate::policy::filemap_workspace_input(
        claimed,
        observed.as_deref().map(str::as_bytes),
        digest.as_bytes(),
    );
    if selected && !executable {
        return Err(format!("{path}: expected the published mode"));
    }
    Ok(selected)
}

pub(super) fn supply_plain_snapshot(
    host: &Path,
    rows: &mut Vec<facts::WorktreeRow>,
    files: Vec<(String, Vec<u8>)>,
) -> Result<()> {
    supply_snapshot(
        host,
        rows,
        files
            .into_iter()
            .map(|(path, bytes)| (path, facts::Mode::Plain, bytes)),
    )
}

// A workspace stages an ignored copy in tools/. Only an exact copy of a
// verified package member can stand in for an absent path on a later run.
pub(super) fn supply_snapshot(
    host: &Path,
    rows: &mut Vec<facts::WorktreeRow>,
    files: impl IntoIterator<Item = (String, facts::Mode, Vec<u8>)>,
) -> Result<()> {
    let root = release::open_root(host)?;
    facts::supply_files(host, rows, files, |name, mode, bytes, claimed| {
        let claimed = facts::claimed_path(name, claimed);
        let permissions = match mode {
            facts::Mode::Plain => 0o644,
            facts::Mode::Executable => 0o755,
            facts::Mode::Symlink => return Err(format!("{name}: unexpected link in workspace")),
        };
        let installed = if claimed {
            None
        } else {
            release::read_package_file(&root, name, Some(permissions))?
        };
        let usable = crate::policy::filemap_workspace_input(claimed, installed.as_deref(), bytes);
        if !claimed && !usable {
            return Err(format!(
                "{name}: staged workspace input differs from its release"
            ));
        }
        Ok(!usable)
    })
}

pub(super) fn require_registered_sources(
    package: &OwnedFd,
    sources: &[(&str, u32)],
    label: &str,
) -> Result<()> {
    let registration = release::read_plain_source(package, "runtime-files.txt")?;
    let paths: std::collections::BTreeSet<_> = std::str::from_utf8(&registration)
        .map_err(|error| format!("runtime-files.txt: {error}"))?
        .lines()
        .collect();
    if let Some((path, _)) = sources.iter().find(|(path, _)| !paths.contains(path)) {
        return Err(format!("runtime-files.txt: missing {label} source {path}"));
    }
    Ok(())
}
