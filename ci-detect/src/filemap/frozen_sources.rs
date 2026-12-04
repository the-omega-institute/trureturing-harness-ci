//! Supply frozen ledger source files shipped in the selected FILEMAP Scribe.
use super::{Registry, Result, facts, release};
use std::{os::fd::OwnedFd, path::Path};

const DIGEST: &str = "TRURETURING_FILEMAP_FROZEN_SOURCES_SHA256";
const SOURCES: &[&str] = &[
    "tools/StrataLint.Engine/Authorization/HeartsAuthorizationLedger.cs",
    "tools/StrataLint.Engine/FrozenState/FrozenStatePath.cs",
    "tools/StrataLint.Engine/FrozenState/FrozenStateRecord.cs",
    "tools/StrataLint.Engine/FrozenState/FrozenStateWriter.cs",
    "tools/StrataLint.Engine/Ledger/Admission/FrozenLedgerDeltaPredicate.cs",
    "tools/StrataLint.Engine/Ledger/Admission/LeanPropositionSourceExtractor.cs",
    "tools/StrataLint.Engine/Ledger/Admission/LeanSourceTokenizer.cs",
    "tools/StrataLint.Engine/Ledger/FrozenContentAddress.cs",
    "tools/StrataLint.Engine/Ledger/FrozenContentModels.cs",
    "tools/StrataLint.Engine/Ledger/FrozenStatementIndex.cs",
];

fn members(package: &OwnedFd, expected: &str) -> Result<Vec<(String, Vec<u8>)>> {
    if !crate::policy::tools_release_digest(expected.as_bytes()) {
        return Err(format!("{DIGEST}: expected a SHA-256 digest"));
    }
    let mut files = Vec::with_capacity(SOURCES.len());
    let mut records = Vec::new();
    for &path in SOURCES {
        let bytes = release::read_plain_source(package, path)?;
        records.extend_from_slice(path.as_bytes());
        records.extend_from_slice(b"\x00100644\x00");
        records.extend_from_slice(crate::sha256_hex(&bytes).as_bytes());
        records.push(0);
        files.push((path.to_owned(), bytes));
    }
    if crate::sha256_hex(&records) != expected {
        return Err("frozen ledger sources differ from the registered Scribe package".into());
    }
    Ok(files)
}

pub(super) fn supply(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    let Some(digest) = std::env::var_os(DIGEST) else {
        return Ok(());
    };
    let profile = super::snapshot_decoder::PROFILE;
    if !registry.tracked_judge_program(profile, rows.iter().find(|row| row.path == profile)) {
        return Ok(());
    }
    let expected = digest
        .to_str()
        .ok_or_else(|| format!("{DIGEST}: invalid digest"))?;
    let files =
        facts::with_filemap_scribe(|package| members(&release::open_root(package)?, expected))?;
    facts::supply_published(root, rows, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn frozen_inputs_bind_paths_git_modes_and_content() {
        let install = tempfile::tempdir().unwrap();
        let directory = install.path();
        let mut records = Vec::new();
        let bytes = b"namespace StrataLint.Engine; public class Fixture {}";
        for &name in SOURCES {
            let path = directory.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, bytes).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o664)).unwrap();
            records.extend(format!("{name}\x00100644\x00{}\x00", crate::sha256_hex(bytes)).bytes());
        }
        let root = release::open_root(directory).unwrap();
        let expected = crate::sha256_hex(&records);
        assert_eq!(members(&root, &expected).unwrap().len(), SOURCES.len());
        let path = directory.join(SOURCES[0]);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(members(&root, &expected).is_ok());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(members(&root, &expected).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(&path, b"changed").unwrap();
        assert!(members(&root, &expected).is_err());
        fs::remove_file(&path).unwrap();
        assert!(members(&root, &expected).is_err());
        symlink(directory.join(SOURCES[1]), &path).unwrap();
        assert!(members(&root, &expected).is_err());
    }
}
