//! Stage verified inputs, build the platform archive and check membership output.
//! The managed publish directory is independent and retains its own checks.
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    fmt::Write as _,
    fs,
    io::{Read, Write},
    path::Path,
};
use trureturing_ci_detect::{Result, policy};

#[path = "admission_materials/package.rs"]
mod package;

const CATALOGS: [&str; 2] = [
    include_str!("../../rule-build-materials.json"),
    include_str!("../../historical-delta-sources.json"),
];

// Current Admission #670, source 535149eb4cebfbe8c0e74d8b1f7fc3bd356bcc2f.
// Both FILEMAP digests and the platform pins come from Meta/current-admission/mise.toml.
const READERS: [(&str, &str); 2] = [
    (
        "tools/StrataLint.Engine/RepositoryIo/RegisteredCheckMaterials.cs",
        "6da29d62170128b722a8f6b2f65ea2231f32a58447b1bcb1da70e2d6078cdd63",
    ),
    (
        "tools/Trureturing.Truth/YamlSubsetParser.cs",
        "cd2dd2b4890fd59115ffae5d6d3fe26f4f29033138f084b8ed7997798b6f9b39",
    ),
];

// Meta/ci-checks.json published_materials. The Engine lock also has a separate
// RuleBuildInputs member, even when the two pinned digests agree.
const CHECK_MATERIALS: [(&str, &str); 6] = [
    (
        "tools/StrataLint.Cli/packages.lock.json",
        "2c80a7932d0c8d02637f0208cf390d8161037521cef39e57bc43de13125ca640",
    ),
    (
        "tools/StrataLint.Engine/packages.lock.json",
        "ef6f02bff6f0e3504bd7f64b60b3a4027b121231a8ce264bb8adea22b7d10da1",
    ),
    (
        "tools/StrataLint.Lean/packages.lock.json",
        "60433f5d73844d74e014ce0871742ea5735b18b50d3170469f8a811b1c2a6470",
    ),
    (
        "tools/StrataLint.Scribe/packages.lock.json",
        "c9554a0f0325a8ca72b00849b0a9244317d0844b2ac9891434af710634653a04",
    ),
    (
        "tools/Trureturing.Truth/packages.lock.json",
        "88a924ca40b4b0444dc1da500f960c91733807b1f6111067c21db5944cf83170",
    ),
    (
        "tools/TOWER.yaml",
        "f57ac9f9a12cea2bc273c6c32e1ea2938bb80c45173bd6972d155128bd42cf1d",
    ),
];

#[derive(serde::Deserialize)]
struct Material {
    member: String,
    sha256: String,
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(data) {
        write!(hex, "{byte:02x}").expect("writing to a String cannot fail");
    }
    hex
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, platform, archive, output] if cmd == "scribe-member" => package::scribe_member(
            platform.to_str().ok_or("invalid Scribe platform")?,
            archive.as_ref(),
            output.as_ref(),
        ),
        [cmd, rows, expected, path] if cmd == "history" || cmd == "history-lines" => {
            package::history(
                rows.to_str().ok_or("invalid row count")?.parse()?,
                expected.as_encoded_bytes(),
                path.as_ref(),
                cmd == "history-lines",
            )
        }
        [cmd, command, managed, source, readers, runtime, output] if cmd == "package" => {
            package::build(
                command.as_ref(),
                managed.as_ref(),
                source.as_ref(),
                readers.as_ref(),
                runtime.to_str().ok_or("invalid publish runtime")?,
                output.as_ref(),
            )
        }
        [platform, archive, output] => stage_materials(
            platform.to_str().ok_or("invalid admission platform")?,
            archive.as_ref(),
            output.as_ref(),
        ),
        _ => Err("usage: admission-materials PLATFORM ARCHIVE OUTPUT".into()),
    }
}

fn stage_materials(platform: &str, archive: &Path, output: &Path) -> Result<()> {
    let expected = match platform {
        "linux-aarch64" => "c97462601ec4a6ea9ce2c8815619a0975202727fd8275583b4ce0e22b67b6de0",
        "linux-x86_64" => "697a7abed62b388b62b5b3ded74fb711e289535aaa109af82473b48d6c706b28",
        "macos-aarch64" => "f0006719769d4c13262b98beec50fdc433a90b0f129ccae1ac1f2f6f99173cc0",
        _ => return Err(format!("unsupported admission platform: {platform}").into()),
    };
    extract(&fs::read(archive)?, expected, catalog()?, output)
}

// Archive member -> (relative staging path, pinned digest).
type Catalog = BTreeMap<String, (String, String)>;

fn catalog() -> Result<Catalog> {
    let mut members = Catalog::new();
    for (path, digest) in READERS {
        members.insert(format!("sources/{path}"), (path.into(), digest.into()));
    }
    for data in CATALOGS {
        for (path, material) in serde_json::from_str::<BTreeMap<String, Material>>(data)? {
            if members
                .insert(material.member, (path, material.sha256))
                .is_some()
            {
                return Err("duplicate admission material member".into());
            }
        }
    }
    for (path, digest) in CHECK_MATERIALS {
        let staged = format!("CheckMaterials/{path}");
        if members
            .insert(format!("managed/{staged}"), (staged, digest.into()))
            .is_some()
        {
            return Err("duplicate admission material member".into());
        }
    }
    let mut paths = HashSet::new();
    for (member, (path, _)) in &members {
        let prefix = if member.starts_with("managed/CheckMaterials/") {
            "CheckMaterials/tools/"
        } else {
            "tools/"
        };
        if !path.starts_with(prefix)
            || !policy::repository_path(&path.encode_utf16().collect::<Vec<_>>())
            || !paths.insert(path)
        {
            return Err(format!("invalid or repeated admission material path: {path}").into());
        }
    }
    Ok(members)
}

fn extract(bytes: &[u8], expected: &str, catalog: Catalog, output: &Path) -> Result<()> {
    if sha256_hex(bytes) != expected {
        return Err("admission source archive SHA-256 mismatch".into());
    }
    let mut files = BTreeMap::new();
    let mut archive = tar::Archive::new(GzDecoder::new(bytes));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let name = entry.path_bytes();
        let Some((path, hash)) = catalog.get(std::str::from_utf8(&name)?) else {
            continue;
        };
        let regular = entry.header().entry_type().is_file();
        let mode = entry.header().mode()? == 0o644;
        let mut body = Vec::new();
        entry.read_to_end(&mut body)?;
        if !policy::release_matches(
            regular,
            mode,
            Some(!body.is_empty()),
            Some(sha256_hex(&body) == *hash),
        ) {
            return Err(format!("invalid admission material: {path}").into());
        }
        if files.insert(path, body).is_some() {
            return Err(format!("duplicate admission material: {path}").into());
        }
    }
    // Never derive an output path from a tar header or overlay an existing directory.
    for (path, _) in catalog.values() {
        if !files.contains_key(path) {
            return Err(format!("missing admission material: {path}").into());
        }
    }
    fs::create_dir(output)?;
    for (path, bytes) in files {
        let destination = output.join(path);
        fs::create_dir_all(destination.parent().ok_or("missing material directory")?)?;
        fs::File::create_new(&destination)?.write_all(&bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};

    pub(super) fn fixture(members: &[(&str, u32, &[u8])]) -> Vec<u8> {
        fixture_with_type(members, tar::EntryType::Regular)
    }

    pub(super) fn fixture_with_type(
        members: &[(&str, u32, &[u8])],
        kind: tar::EntryType,
    ) -> Vec<u8> {
        let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for &(path, mode, bytes) in members {
            let mut header = tar::Header::new_ustar();
            header.set_entry_type(kind);
            header.set_size(bytes.len() as u64);
            header.set_mode(mode);
            header.set_cksum();
            archive.append_data(&mut header, path, bytes).unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn catalogs_bind_twelve_packaging_sources_and_six_registered_materials() {
        let entries = catalog().unwrap();
        assert_eq!(entries.len(), 18);
        assert_eq!(
            entries
                .values()
                .filter(|(p, _)| p.starts_with("tools/"))
                .count(),
            12
        );
        for (path, digest) in CHECK_MATERIALS {
            let staged = format!("CheckMaterials/{path}");
            assert_eq!(
                entries[&format!("managed/{staged}")],
                (staged, digest.to_owned())
            );
        }
        assert_eq!(
            entries.keys().filter(|p| p.starts_with("sources/")).count(),
            2
        );
        assert_eq!(
            entries
                .keys()
                .filter(|p| p.starts_with("managed/HistoricalDelta/"))
                .count(),
            5
        );
        assert_eq!(
            entries
                .keys()
                .filter(|p| p.starts_with("managed/RuleBuildInputs/"))
                .count(),
            2
        );
        assert_eq!(
            entries
                .keys()
                .filter(|p| p.starts_with("managed/Scripting/"))
                .count(),
            3
        );
    }

    #[test]
    fn engine_lock_requires_both_members_and_stages_independent_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("out");
        let bytes = b"same bytes".as_slice();
        let rule = ("managed/RuleBuildInputs/packages.lock.json", 0o644, bytes);
        let check = (
            "managed/CheckMaterials/tools/StrataLint.Engine/packages.lock.json",
            0o644,
            bytes,
        );
        let source = "tools/StrataLint.Engine/packages.lock.json";
        let registered = "CheckMaterials/tools/StrataLint.Engine/packages.lock.json";
        let mut entries = catalog().unwrap();
        entries.retain(|name, _| name == rule.0 || name == check.0);
        for (_, digest) in entries.values_mut() {
            *digest = sha256_hex(bytes);
        }
        let stage = |members: &[(&str, u32, &[u8])]| {
            let archive = fixture(members);
            extract(&archive, &sha256_hex(&archive), entries.clone(), &dir)
        };
        for (members, error) in [
            (vec![check], format!("missing admission material: {source}")),
            (
                vec![rule],
                format!("missing admission material: {registered}"),
            ),
            (
                vec![rule, check, check],
                format!("duplicate admission material: {registered}"),
            ),
            (
                vec![rule, (check.0, check.1, b"other")],
                format!("invalid admission material: {registered}"),
            ),
        ] {
            assert_eq!(stage(&members).unwrap_err().to_string(), error);
            assert!(!dir.exists());
        }
        stage(&[check, rule]).unwrap();
        assert_eq!(fs::read(dir.join(source)).unwrap(), bytes);
        fs::write(dir.join(source), b"sentinel").unwrap();
        assert_eq!(fs::read(dir.join(registered)).unwrap(), bytes);
        assert!(!dir.join("managed").exists());
        assert!(stage(&[rule, check]).is_err());
        assert_eq!(fs::read(dir.join(source)).unwrap(), b"sentinel");
    }

    #[test]
    fn stage_only_verified_source_bytes_and_never_reuse_a_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("out");
        let file = ("managed/row", 0o644, b"original".as_slice());
        let other = ("managed/StrataLint.dll", 0o644, b"unrelated".as_slice());
        let good = fixture(&[other, file]);
        let stage = |bytes: &[u8], digest: &str| {
            let mut entries = BTreeMap::new();
            entries.insert(
                file.0.to_owned(),
                ("tools/data".to_owned(), sha256_hex(file.2)),
            );
            extract(bytes, digest, entries, &dir)
        };
        assert!(stage(&good, &sha256_hex(b"wrong archive")).is_err());
        for bytes in [
            fixture(&[other]),
            fixture(&[file, file]),
            fixture_with_type(&[file], tar::EntryType::Symlink),
            fixture(&[(file.0, 0o755, file.2)]),
            fixture(&[(file.0, file.1, b"changed")]),
            fixture(&[(file.0, file.1, b"")]),
        ] {
            assert!(stage(&bytes, &sha256_hex(&bytes)).is_err());
            assert!(!dir.exists());
        }
        stage(&good, &sha256_hex(&good)).unwrap();
        assert_eq!(fs::read(dir.join("tools/data")).unwrap(), file.2);
        assert!(!dir.join("managed").exists());
        assert!(stage(&good, &sha256_hex(&good)).is_err());
        assert_eq!(fs::read(dir.join("tools/data")).unwrap(), file.2);
    }
}
