use super::{RUN_IN_DIRECTORY, Result, admission, facts};
use std::process::Command;

pub(super) const CATALOG: &str = "Golden/gate-authority-roots.toml";
pub(super) const LOADER: &str = "GateAuthorityRootCatalogLoader";
pub(super) const SOURCE: &str =
    "tools/StrataLint.Cli/GateAuthority/GateAuthorityRootCatalogLoader.cs";

pub(super) fn observe() -> Result<admission::Observation> {
    if !admission::pinned()? {
        return Ok(admission::Observation::Absent);
    }
    let root = std::env::current_dir().map_err(|error| error.to_string())?;
    let output = Command::new("mise")
        .args([
            "-C",
            "Meta/current-admission",
            "exec",
            "http:trureturing-admission",
            "--",
        ])
        .args(RUN_IN_DIRECTORY)
        .arg(root)
        .args([admission::VERIFIER, "gate-authority", "--check"])
        .output()
        .map_err(|error| format!("gate-authority --check: {error}"))?;
    let prefix = match output.status.code() {
        Some(1) => Some("GATE_AUTHORITY_STALE "),
        Some(2) => Some("GATE_AUTHORITY_INVALID "),
        _ => None,
    };
    if let Some(prefix) = prefix
        && output.stdout.is_empty()
    {
        let messages: Vec<_> = String::from_utf8_lossy(&output.stderr)
            .lines()
            .filter(|line| line.starts_with(prefix))
            .map(str::to_owned)
            .collect();
        if !messages.is_empty() {
            return Ok(admission::Observation::Rejected(messages.join("\n")));
        }
    }
    facts::decode_output("gate-authority --check", &output, |bytes| {
        let line = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let fields = line
            .strip_prefix("GATE_AUTHORITY_CHECK roots=")
            .and_then(|rest| rest.strip_suffix('\n'))
            .and_then(|rest| rest.split_once(" authority_sha256="));
        if let Some((count, digest)) = fields
            && count.parse::<usize>().is_ok_and(|roots| roots > 0)
            && digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            Ok(admission::Observation::Verified)
        } else {
            Err("invalid gate authority receipt".into())
        }
    })
}
