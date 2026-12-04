//! Resolve the registered decoder from Scribe's installed production source.
use super::{Result, facts, release};
use crate::policy;
use std::{path::Path, process::Command};

pub(super) const PROFILE: &str = "Meta/filemap-producer/mise.toml";
pub(super) const SOURCE: &str = "tools/StrataLint.Engine/Snapshot/RepositorySnapshot.cs";
pub(super) const VERIFIER: &str = "SnapshotDecoder";
const DIGEST: &str = "TRURETURING_FILEMAP_SNAPSHOT_DECODER_SHA256";
const TOOL: &str = "http:trureturing-scribe-filemap";

fn verify_source(package: &Path, digest: &str) -> Result<()> {
    if !package.is_absolute() || !policy::tools_release_digest(digest.as_bytes()) {
        return Err(
            "expected an absolute Scribe installation and a snapshot source SHA-256".into(),
        );
    }
    let root = release::open_root(package)?;
    let bytes = release::verified_package_member(&root, SOURCE, None, digest)?;
    // Apply the same C# declaration grammar as the repository source inventory.
    if !super::actors::declares_type(&bytes, VERIFIER)? {
        return Err(format!("{SOURCE} does not declare {VERIFIER}"));
    }
    Ok(())
}

pub(super) fn selected(worktree: &[facts::WorktreeRow]) -> Result<bool> {
    let Some(digest) = std::env::var_os(DIGEST) else {
        return Ok(false);
    };
    let root = Path::new(".");
    let pinned = facts::entry_exists(&root.join(release::PIN))?;
    let mut claimed = facts::staged_tools_deletions(root)?;
    let source = Path::new(SOURCE);
    claimed.extend(
        worktree
            .iter()
            .filter(|row| {
                let path = Path::new(&row.path);
                row.index_mode.is_some() && (path.starts_with(source) || source.starts_with(path))
            })
            .map(|row| row.path.clone()),
    );
    if !policy::filemap_package_source_selected(pinned, facts::host_owns(root, SOURCE, &claimed)?) {
        return Ok(false);
    }
    let digest = digest
        .to_str()
        .ok_or_else(|| format!("{DIGEST}: invalid digest"))?;
    let output = Command::new("mise")
        .args(["-C", "Meta/filemap-producer", "where", TOOL])
        .output()
        .map_err(|error| format!("resolve the installed FILEMAP Scribe: {error}"))?;
    facts::decode_output("resolve the installed FILEMAP Scribe", &output, |bytes| {
        let path = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        verify_source(Path::new(path.trim_end_matches(['\r', '\n'])), digest)
    })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn verifies_the_source_bytes_and_type_at_the_published_path() {
        let install = tempfile::tempdir().unwrap();
        let path = install.path().join(SOURCE);
        let bytes = b"namespace StrataLint.Engine; public static class SnapshotDecoder {}";
        let digest = crate::sha256_hex(bytes);
        assert!(verify_source(install.path(), &digest).is_err());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        verify_source(install.path(), &digest).unwrap();
        let different = b"public class OlderDecoder {}";
        fs::write(&path, different).unwrap();
        assert!(verify_source(install.path(), &digest).is_err());
        assert!(verify_source(install.path(), &crate::sha256_hex(different)).is_err());
        let saved = install.path().join("outside.cs");
        fs::rename(&path, &saved).unwrap();
        symlink(saved, path).unwrap();
        assert!(verify_source(install.path(), &digest).is_err());
    }
}
