use super::{Result, ordinal};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use std::{fs, io, path::Path, process::Command};

const RELEASE_PIN: &str = "Meta/tools-release.json";

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum FileKind {
    Regular,
    Symlink,
    Absent,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
pub(super) enum Mode {
    #[serde(rename = "100644")]
    Plain,
    #[serde(rename = "100755")]
    Executable,
    #[serde(rename = "120000")]
    Symlink,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "100644",
            Self::Executable => "100755",
            Self::Symlink => "120000",
        }
    }
}

fn nullable<'de, D, T>(deserializer: D) -> std::result::Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WorktreeRow {
    pub path: String,
    #[serde(deserialize_with = "nullable")]
    pub index_mode: Option<Mode>,
    pub kind: FileKind,
    #[serde(deserialize_with = "nullable")]
    pub effective_mode: Option<Mode>,
    #[serde(deserialize_with = "nullable")]
    pub link_target: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GeneratedRow {
    pub path: String,
    pub producer: String,
    pub artifact_id: String,
}

pub(super) fn repo_path(path: &str) -> bool {
    !path.contains(['\\', '\0']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn read<T: DeserializeOwned>(command: &str, args: &[&str]) -> Result<T> {
    let name = format!("{command} {}", args.join(" "));
    let output = Command::new(command)
        .args(args)
        .output()
        .map_err(|error| format!("{name}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{name} failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    serde_json::from_slice(&output.stdout).map_err(|error| format!("{name}: {error}"))
}

fn ordered_paths<'a>(label: &str, paths: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut previous = None;
    for path in paths {
        if !repo_path(path) {
            return Err(format!(
                "{label} inventory contains an invalid repository path: {path}"
            ));
        }
        if previous.is_some_and(|previous| !ordinal(previous, path).is_lt()) {
            return Err(format!(
                "{label} inventory paths must be unique and ordinally sorted: {path}"
            ));
        }
        previous = Some(path);
    }
    previous
        .map(|_| ())
        .ok_or_else(|| format!("{label} inventory is empty"))
}

pub(super) fn require_git_root() -> Result<()> {
    let marker = Path::new(".git");
    if marker.is_dir() || marker.is_file() {
        Ok(())
    } else {
        Err("filemap-conform must run at the candidate Git worktree root".into())
    }
}

pub(super) fn require_unpinned() -> Result<()> {
    match fs::metadata(RELEASE_PIN) {
        Ok(metadata) if metadata.is_dir() => Ok(()), // File.Exists returns false for directories.
        Ok(_) => Err(format!(
            "{RELEASE_PIN} requires authenticated tools-release members and installed-file observations"
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{RELEASE_PIN}: {error}")),
    }
}

pub(super) fn read_worktree() -> Result<Vec<WorktreeRow>> {
    let worktree: Vec<WorktreeRow> = read("chrono-ci", &["worktree-inventory"])?;
    validate_worktree(&worktree)?;
    Ok(worktree)
}

fn validate_worktree(worktree: &[WorktreeRow]) -> Result<()> {
    ordered_paths("worktree", worktree.iter().map(|row| row.path.as_str()))?;
    for row in worktree {
        let valid = match row.kind {
            FileKind::Regular => {
                matches!(row.effective_mode, Some(Mode::Plain | Mode::Executable))
                    && row.link_target.is_none()
            }
            FileKind::Symlink => {
                row.effective_mode == Some(Mode::Symlink) && row.link_target.is_some()
            }
            FileKind::Absent => row.effective_mode.is_none() && row.link_target.is_none(),
        };
        if !valid {
            return Err(format!(
                "inconsistent worktree inventory facts for {}",
                row.path
            ));
        }
    }
    Ok(())
}

pub(super) fn read_generated() -> Result<Vec<GeneratedRow>> {
    // The current Scribe launcher enters the Git root, but its C# command can
    // still search ancestor directories if these candidate markers are missing.
    if !Path::new("global.json").is_file() || !Path::new("Blueprint").is_dir() {
        return Err("trureturing-scribe filemap --generated-artifacts requires the candidate's global.json and Blueprint/ to keep repository discovery at the candidate root".into());
    }
    let mut generated: Vec<GeneratedRow> =
        read("trureturing-scribe", &["filemap", "--generated-artifacts"])?;
    generated.sort_by(|left, right| ordinal(&left.path, &right.path));
    ordered_paths(
        "generated artifact",
        generated.iter().map(|row| row.path.as_str()),
    )?;
    for row in &generated {
        super::canonical_name(&row.producer, &row.path)?;
        super::canonical_name(&row.artifact_id, &row.path)?;
    }
    Ok(generated)
}

pub(super) fn read_bytes(path: &str) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| {
        let absolute = std::path::absolute(path).unwrap_or_else(|_| Path::new(path).to_owned());
        match error.kind() {
            io::ErrorKind::NotFound if !absolute.parent().is_some_and(Path::is_dir) => {
                format!(
                    "Could not find a part of the path '{}'.",
                    absolute.display()
                )
            }
            io::ErrorKind::NotFound => format!("Could not find file '{}'.", absolute.display()),
            io::ErrorKind::PermissionDenied | io::ErrorKind::IsADirectory => {
                format!("Access to the path '{}' is denied.", absolute.display())
            }
            _ => format!("{}: {error}", absolute.display()),
        }
    })
}

// File.ReadAllText detects Unicode BOMs and replaces malformed code units.
pub(super) fn read_text(path: &str) -> Result<String> {
    let bytes = read_bytes(path)?;
    Ok(match bytes.as_slice() {
        [0xff, 0xfe, 0, 0, rest @ ..] => utf32(rest, u32::from_le_bytes),
        [0, 0, 0xfe, 0xff, rest @ ..] => utf32(rest, u32::from_be_bytes),
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] | [rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
    })
}

fn utf16(bytes: &[u8], decode: fn([u8; 2]) -> u16) -> String {
    char::decode_utf16(
        bytes
            .chunks_exact(2)
            .map(|chunk| decode(chunk.try_into().unwrap())),
    )
    .map(|character| character.unwrap_or(char::REPLACEMENT_CHARACTER))
    .chain((bytes.len() % 2 != 0).then_some(char::REPLACEMENT_CHARACTER))
    .collect()
}

fn utf32(bytes: &[u8], decode: fn([u8; 4]) -> u32) -> String {
    bytes
        .chunks_exact(4)
        .map(|chunk| {
            char::from_u32(decode(chunk.try_into().unwrap())).unwrap_or(char::REPLACEMENT_CHARACTER)
        })
        .chain((bytes.len() % 4 != 0).then_some(char::REPLACEMENT_CHARACTER))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_requires_explicit_fields_and_consistent_observations() {
        let payload = r#"[{"path":"file","index_mode":"100644","kind":"absent","effective_mode":null,"link_target":null}]"#;
        let parsed: Vec<WorktreeRow> = serde_json::from_str(payload).unwrap();
        assert!(validate_worktree(&parsed).is_ok());
        assert!(
            serde_json::from_str::<Vec<WorktreeRow>>(
                &payload.replace(r#","link_target":null"#, "")
            )
            .is_err()
        );
        let inconsistent: Vec<WorktreeRow> =
            serde_json::from_str(&payload.replace(r#""absent""#, r#""regular""#)).unwrap();
        assert!(validate_worktree(&inconsistent).is_err());
        assert!(validate_worktree(&[]).is_err());
    }

    #[test]
    fn worktree_paths_use_utf16_ordinal_order() {
        assert!(ordered_paths("worktree", ["😀", "\u{e000}"]).is_ok());
        assert!(ordered_paths("worktree", ["\u{e000}", "😀"]).is_err());
        assert!(ordered_paths("worktree", ["Same", "Same"]).is_err());
        assert!(ordered_paths("worktree", ["a/../b"]).is_err());
    }
}
