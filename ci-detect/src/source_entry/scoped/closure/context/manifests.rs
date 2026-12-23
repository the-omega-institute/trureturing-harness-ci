//! First SL-015 finding edge, evaluated against the original current snapshot.
use super::{CheckedScope, Path, Result, Snapshot, reports};
use crate::{
    policy::{self, ManifestReply},
    source_entry::{git, managed_json, process, scoped::Finding},
};
use serde::Serialize;

mod package;
mod release;
#[cfg(test)]
mod tests;

const ROOT: &str = "lake-manifest.json";
const REG: &str = "Reg/lake-manifest.json";
const LAKE: &str = "Reg/lakefile.toml";
const COMPONENT: &str = ".config/mise/conf.d/reg-interface.toml";
const PROFILE: &str = "Meta/inspector-manifests/mise.toml";
const LIMIT: usize = 64 * 1024;
const HOSTS: [&str; 3] = [
    "tools/lean-inspector-reg",
    "tools/lean-inspector",
    "tools/lean-inspector-interface",
];

fn lakefile(workspace: &str) -> String {
    if workspace == "tools/lean-inspector" {
        format!("{workspace}/lakefile.lean")
    } else {
        format!("{workspace}/lakefile.toml")
    }
}

#[derive(Serialize)]
struct Reg<'a> {
    root_manifest: &'a str,
    reg_manifest: &'a str,
    reg_lakefile: &'a str,
}

#[derive(Serialize)]
struct Host<'a> {
    workspace: &'a str,
    root: Option<&'a str>,
    manifest: Option<&'a str>,
    lakefile: bool,
}

fn reply(reg: bool, output: Result<process::Output<Vec<u8>>>) -> Result<()> {
    let response = output.map_err(|error| {
        let target = if reg {
            "Reg manifest verifier"
        } else {
            "Inspector agreement command"
        };
        format!("REG-MANIFEST-INVALID: cannot run the installed {target}: {error}")
    })?;
    let stderr = String::from_utf8_lossy(&response.error);
    let message = stderr.trim();
    match policy::manifest_reply(
        reg,
        response.code,
        response.data.is_empty() && response.error.is_empty(),
        message.starts_with("REG-MANIFEST-"),
    ) {
        ManifestReply::Pass => Ok(()),
        ManifestReply::Rejected => Err(message.into()),
        ManifestReply::Invalid if reg => Err(format!("REG-MANIFEST-INVALID: {message}")),
        ManifestReply::Invalid => {
            Err("REG-MANIFEST-INVALID: invalid Inspector agreement result".into())
        }
    }
}

impl CheckedScope {
    pub fn declaration_manifests(&self, managed: &Path) -> Result<Vec<Finding>> {
        // The installed launcher binds Inspector to its own executable.
        let inspector = managed.with_file_name("trureturing-admission");
        evaluate(
            &self.inputs.current,
            &inspector,
            || {
                std::env::var_os("TRURETURING_REG_MANIFEST")
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "trureturing-reg-manifest".into())
            },
            |program, args, wire| process::helper(&managed.join(""), program, args, wire, LIMIT),
        )
    }
}

type Runner<'a> = dyn FnMut(&str, &[&str], &[u8]) -> Result<process::Output<Vec<u8>>> + 'a;

fn evaluate(
    current: &Snapshot,
    inspector: &Path,
    verifier: impl FnOnce() -> String,
    mut run: impl FnMut(&str, &[&str], &[u8]) -> Result<process::Output<Vec<u8>>>,
) -> Result<Vec<Finding>> {
    let has = |path: &str| current.files.contains_key(path);
    let text = |path: &str| {
        current
            .files
            .get(path)
            .map(|f| process::strict(f.bytes()))
            .transpose()
    };
    let mut rows = Vec::new();
    let mut emit = |path: &str, message: &str| rows.push(Finding::new(path, message, None));
    let root = text(ROOT)?;
    let reg = text(REG)?;
    let lake = text(LAKE)?;
    let result = if policy::reg_verifier(
        has(COMPONENT),
        root.is_some(),
        reg.is_some(),
        lake.is_some(),
    ) && let (Some(root_manifest), Some(reg_manifest), Some(reg_lakefile)) =
        (root, reg, lake)
    {
        let request = managed_json::encode(&Reg {
            root_manifest,
            reg_manifest,
            reg_lakefile,
        })?;
        reply(true, run(&verifier(), &[], &request))
    } else {
        package::validate(root, reg, lake.is_some())
    };
    if let Err(error) = result {
        emit(REG, &error);
    }

    let mut released = None;
    if policy::inspector_release(has(git::PIN), has(PROFILE))
        && HOSTS
            .iter()
            .any(|w| policy::inspector_untracked(has(&format!("{w}/{ROOT}")), has(&lakefile(w))))
        && let Some(profile) = text(PROFILE)?
    {
        match release::read(profile, &mut run) {
            Ok(files) => released = Some(files),
            Err(error) => emit(
                PROFILE,
                &format!(
                    "REG-MANIFEST-INVALID: cannot read the released inspector inputs: {error}"
                ),
            ),
        }
    }

    for workspace in HOSTS {
        let path = format!("{workspace}/{ROOT}");
        let mut has_lakefile = has(&lakefile(workspace));
        let mut manifest = text(&path)?;
        if policy::inspector_untracked(manifest.is_some(), has_lakefile)
            && let Some(files) = &released
        {
            manifest = Some(
                files
                    .get(&path)
                    .ok_or("missing released Inspector manifest")?,
            );
            has_lakefile = true;
        }
        let request = managed_json::encode(&Host {
            workspace,
            root,
            manifest,
            lakefile: has_lakefile,
        })?;
        if !inspector.is_absolute() {
            emit(
                &path,
                "REG-MANIFEST-INVALID: missing installed Inspector agreement command",
            );
            continue;
        }
        if let Err(error) = reply(
            false,
            run(
                &inspector.to_string_lossy(),
                &["inspector-manifest"],
                &request,
            ),
        ) {
            emit(&path, &error);
        }
    }
    Ok(rows)
}
