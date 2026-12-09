use super::{Result, compiled_judge, lean_report, release};
use std::{os::fd::OwnedFd, path::Path};

pub(super) struct Package {
    pub profile: &'static str,
    pub label: &'static str,
    pub version: &'static str,
    /// Mise platform, release archive checksum and extracted command SHA-256.
    pub assets: &'static [(&'static str, &'static str, &'static str)],
}

impl Package {
    pub fn open(&self, host: &Path) -> Result<OwnedFd> {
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
        compiled_judge::verify_runtime_pin(tool, platform, asset)?;
        let &(_, checksum, native) = self
            .assets
            .iter()
            .find(|entry| entry.0 == platform)
            .ok_or_else(|| format!("{profile}: unsupported platform {platform}"))?;
        if tool.get("version").and_then(toml::Value::as_str) != Some(self.version)
            || tool["platforms"][platform]
                .get("checksum")
                .and_then(toml::Value::as_str)
                != Some(checksum)
        {
            return Err(format!(
                "{profile}: expected the issued {} workspace",
                self.label
            ));
        }
        let executable = lean_report::scoped_executable(host, profile, TOOL, PROGRAM)?;
        let package = release::open_root(executable.parent().unwrap())?;
        release::verified_package_member(&package, PROGRAM, Some(0o755), native)?;
        Ok(package)
    }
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
