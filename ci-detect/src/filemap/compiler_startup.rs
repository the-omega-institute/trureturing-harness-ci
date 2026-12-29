//! Recognize the ignored inputs staged by the registered Release compiler.
use super::{Result, facts::Mode, release};
use std::path::Path;

const PROFILE: &str = "Meta/compiler-release-startup/mise.toml";
// Bind both complete host profiles, including the compiler-cache and all platform pins.
const PROFILE_DIGESTS: [&str; 2] = [
    "b2f2fbf55b20c1d85f7e3b9a8a3cd9643dd4d7f12a612abbbbf267270cb3a8cd",
    "fb55d3e571e44a53e10ca52810e537982fc6d9b92154d7946e7d8faf129d114b",
];

// Most inputs are identical to the authenticated reader source. These paths
// have a distinct compiler revision or are inspected before loading the reader.
fn compiler_member(name: &str) -> Option<(Mode, &'static str)> {
    Some(match name {
        "tools/StrataLint.Engine/Snapshot/RawLeanReportArtifact.cs" => (
            Mode::Plain,
            "862e7124add1ab8e6951d6ba71c5e6fd4a290c8a82bab48dd33b4015151bd317",
        ),
        "tools/StrataLint.Engine/RepositoryIo/ReportProducerScope.cs" => (
            Mode::Plain,
            "0663d34a7134e6efa47303ad7917cd28dac83e778cb157c344d1771c73957f86",
        ),
        "tools/Trureturing.Truth/Trureturing.Truth.csproj" => (
            Mode::Plain,
            "3e7527aac2e6de8d1e6e3af4c4a433dcb6c729b892b8ec865d93dcfc0c24bbad",
        ),
        "tools/Trureturing.Truth/Release/TruthReleasePublicationVerification.cs" => (
            Mode::Plain,
            "e61b7f65b145d168e753ef77a02b9cbd1f2a42d274c429b907eaff46b44333ce",
        ),
        "tools/Trureturing.Truth/Release/TruthReleaseVerification.cs" => (
            Mode::Plain,
            "611c98a3c528e5499fe1076b4c21915ab2b34c42760c637ca0fc50276a1d08c8",
        ),
        "tools/Trureturing.Truth/YamlSubsetParser.cs" => (
            Mode::Plain,
            "cd2dd2b4890fd59115ffae5d6d3fe26f4f29033138f084b8ed7997798b6f9b39",
        ),
        "tools/StrataLint.Engine/RepositoryIo/RegisteredCheckMaterials.cs" => (
            Mode::Plain,
            "c8ca26bc5aa9cc7121e12b00d7a8fba77a69927f73de073a54357e3f59ab96b4",
        ),
        "tools/StrataLint.Engine/Snapshot/RepositorySnapshot.cs" => (
            Mode::Plain,
            "dce10f154e6fb124403774f0a3a0c4790674467e1ebdae68dc0665c9b80ab11f",
        ),
        "tools/scripts/report/lean-report-scoped.sh" => (
            Mode::Executable,
            "4ed2ff147ad010371101b6477a130b4e972333e59ae5aceff9fcaef1f4c493ca",
        ),
        _ => return None,
    })
}

pub(super) fn matches(host: &Path, name: &str, published: Option<(Mode, &[u8])>) -> Result<bool> {
    let member = compiler_member(name);
    if member.is_none()
        && (published.is_none()
            || !(name.starts_with("tools/StrataLint.Engine/")
                || name.starts_with("tools/Trureturing.Truth/")))
    {
        return Ok(false);
    }
    if !host.join(PROFILE).is_file() {
        return Ok(false);
    }
    staged_copy(host, name, published, member, PROFILE_DIGESTS)
}

fn staged_copy(
    host: &Path,
    name: &str,
    published: Option<(Mode, &[u8])>,
    member: Option<(Mode, &str)>,
    [original, reissued]: [&str; 2],
) -> Result<bool> {
    if super::facts::entry_exists(&host.join(release::PIN))? {
        return Ok(false);
    }
    let root = release::open_root(host)?;
    let digest = crate::sha256_hex(&release::read_plain_source(&root, PROFILE)?);
    if !crate::policy::filemap_profile_identity(&digest, original, reissued) {
        return Ok(false);
    }
    let mode = member.map(|(m, _)| m).or_else(|| published.map(|(m, _)| m));
    let permissions = match mode {
        Some(Mode::Executable) => 0o755,
        Some(Mode::Plain) => 0o644,
        _ => return Ok(false),
    };
    let Some(bytes) = release::read_package_file(&root, name, Some(permissions))? else {
        return Ok(false);
    };
    Ok(match member {
        Some((_, digest)) => crate::policy::filemap_workspace_input(
            false,
            Some(crate::sha256_hex(&bytes).as_bytes()),
            digest.as_bytes(),
        ),
        None => published.is_some_and(|(_, issued)| {
            crate::policy::filemap_workspace_input(false, Some(&bytes), issued)
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    const INPUT: &str = "tools/StrataLint.Engine/Snapshot/RawLeanReportArtifact.cs";

    #[test]
    fn compiler_copy_must_match_its_own_bytes_mode_and_selected_profile() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let file = root.join(INPUT);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::create_dir_all(root.join(PROFILE).parent().unwrap()).unwrap();
        fs::write(root.join(PROFILE), b"profile").unwrap();
        let profile = crate::sha256_hex(b"profile");
        let reissued = crate::sha256_hex(b"reissued");
        let profiles = [profile.as_str(), reissued.as_str()];
        let digest = crate::sha256_hex(b"compiler");
        let check = || {
            staged_copy(
                root,
                INPUT,
                Some((Mode::Plain, b"reader")),
                Some((Mode::Plain, &digest)),
                profiles,
            )
        };
        assert!(!check().unwrap());
        fs::write(&file, b"compiler").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(check().unwrap());
        assert!(!matches(root, INPUT, None).unwrap());
        fs::write(root.join(PROFILE), b"reissued\n").unwrap();
        assert!(!check().unwrap());
        fs::write(root.join(PROFILE), b"reissued").unwrap();
        assert!(check().unwrap());
        fs::write(root.join(PROFILE), b"profile").unwrap();
        assert!(check().unwrap());
        fs::write(root.join(PROFILE), b"reissued").unwrap();
        fs::write(&file, b"reader").unwrap();
        assert!(!check().unwrap());
        assert!(staged_copy(root, INPUT, Some((Mode::Plain, b"reader")), None, profiles).unwrap());
        fs::write(&file, b"compiler").unwrap();
        fs::write(root.join(release::PIN), b"locked").unwrap();
        assert!(!check().unwrap());
        fs::remove_file(root.join(release::PIN)).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(check().is_err());
        fs::rename(&file, root.join("other")).unwrap();
        symlink(root.join("other"), &file).unwrap();
        assert!(check().is_err());
    }

    #[test]
    fn compiler_registration_is_path_specific_and_preserves_index_claims() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let path = "tools/scripts/report/lean-report-scoped.sh";
        assert!(matches!(compiler_member(path), Some((Mode::Executable, _))));
        assert!(compiler_member("tools/other/lean-report-scoped.sh").is_none());
        assert!(
            super::super::facts::host_owns(
                root,
                path,
                &std::collections::BTreeSet::from([path.to_owned()])
            )
            .unwrap()
        );
        assert!(!matches(root, "tools/other/input.cs", Some((Mode::Plain, b"value"))).unwrap());
    }
}
