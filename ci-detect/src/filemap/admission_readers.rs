//! Resolve FILEMAP's two managed readers from the same admission package as the rules.
use super::{
    Registry, Result, actors, admission, compiled_judge,
    conform::Candidate,
    entry::{Kind, Plane},
    facts, lean_report, release,
};
use crate::policy::{self, RegistryRoles};
use std::{ffi::OsStr, os::fd::OwnedFd, path::Path};

const TOOL: &str = "http:trureturing-admission";
struct Reader {
    data: &'static str,
    name: &'static str,
    source: &'static str,
    binding: &'static str,
}

const YAML: Reader = Reader {
    data: "Library/queries.yaml",
    name: "YamlSubsetParser",
    source: "tools/Trureturing.Truth/YamlSubsetParser.cs",
    binding: "filemap_yaml_subset_parser_sha256",
};
const MATERIALS: Reader = Reader {
    data: "Meta/ci-checks.json",
    name: "RegisteredCheckMaterials",
    source: "tools/StrataLint.Engine/RepositoryIo/RegisteredCheckMaterials.cs",
    binding: "filemap_registered_check_materials_sha256",
};

#[derive(Default)]
pub(super) struct Readers {
    yaml: bool,
    materials: bool,
}

impl Readers {
    pub(super) fn roles(&self, path: &str, name: &str) -> Option<RegistryRoles> {
        let roles = policy::filemap_admission_reader_roles(self.yaml, self.materials, path, name);
        (roles.consumer || roles.data_verifier).then_some(roles)
    }
}

impl Reader {
    fn registered(&self, candidate: &Candidate) -> bool {
        candidate
            .registered_judge_data(self.data)
            .is_some_and(|entry| {
                entry.row.runtime_disposition == "committed-source" && entry.link.is_none()
            })
            && matches!(candidate.registry.matches(self.source).as_slice(), [entry]
            if entry.kind == Kind::Program && entry.plane == Plane::Judge
                && entry.row.runtime_disposition == "committed-source" && entry.link.is_none())
    }

    fn digest<'a>(&self, value: &'a toml::Value) -> Result<&'a str> {
        value
            .as_str()
            .filter(|s| policy::tools_release_digest(s.as_bytes()))
            .ok_or_else(|| format!("{}: invalid {}", admission::PROFILE, self.binding))
    }

    fn verify(&self, package: &OwnedFd, digest: &str) -> Result<()> {
        let member = format!("sources/{}", self.source);
        let source = release::verified_package_member(package, &member, Some(0o644), digest)?;
        if !actors::declares_type(&source, self.name)? {
            return Err(format!("{member} does not declare {}", self.name));
        }
        Ok(())
    }
}

fn pinned_version<'a>(name: &str, profile: &'a toml::Table) -> Result<&'a str> {
    let tool = profile
        .get("tools")
        .and_then(|tools| tools.get(TOOL))
        .ok_or_else(|| format!("{}: missing {TOOL}", name))?;
    let version = tool
        .get("version")
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let fixed = version.starts_with(|c: char| c.is_ascii_digit())
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b));
    let (platform, asset, _) = compiled_judge::runtime_platform()?;
    let url = format!(
        "https://github.com/the-omega-institute/trureturing-harness-ci/releases/download/current-admission-v{version}/trureturing-admission-{asset}.tar.gz"
    );
    let pin = tool
        .get("platforms")
        .and_then(|platforms| platforms.get(platform));
    let canonical = pin.and_then(|p| p.get("url")).and_then(toml::Value::as_str) == Some(&url);
    let checksum = pin
        .and_then(|p| p.get("checksum"))
        .and_then(toml::Value::as_str)
        .and_then(|s| s.strip_prefix("sha256:"))
        .unwrap_or("");
    let layout = tool
        .get("strip_components")
        .is_none_or(|v| v.as_integer() == Some(0))
        && tool.get("bin_path").is_none_or(|v| v.as_str() == Some("."));
    if !policy::filemap_scoped_lean_runtime_pin(fixed, layout, canonical, checksum.as_bytes()) {
        return Err(format!(
            "{}: expected a checksum-pinned admission release for {platform}",
            name
        ));
    }
    Ok(version)
}

pub(super) fn selected_package(root: &Path, name: &str, profile: &toml::Table) -> Result<OwnedFd> {
    let version = pinned_version(name, profile)?;
    let executable = lean_report::scoped_executable(
        root,
        name,
        &format!("{TOOL}@{version}"),
        admission::VERIFIER,
    )?;
    let package = executable.parent().unwrap();
    if package.file_name() != Some(OsStr::new(version)) {
        return Err(format!(
            "{}: expected the selected admission version {version}",
            name
        ));
    }
    release::open_root(package)
}

const ADMISSION_SOURCES: [(&str, &str); 3] = [
    (
        "tools/StrataLint.Cli/StrataLint.Cli.csproj",
        "filemap_admission_project_sha256",
    ),
    (
        "tools/StrataLint.Engine/Rules/RepositoryRules.RegManifest.cs",
        "filemap_reg_manifest_rule_sha256",
    ),
    (
        "tools/StrataLint.Engine/Rules/RuleCatalog.Source.cs",
        "filemap_source_prerequisite_sha256",
    ),
];

pub(super) fn supply_sources(
    root: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
) -> Result<()> {
    let mut sources = ADMISSION_SOURCES
        .into_iter()
        .filter(|(path, _)| registry.registered_judge_program(path))
        .peekable();
    if sources.peek().is_none()
        || !registry.tracked_judge_program(
            admission::PROFILE,
            rows.iter().find(|row| row.path == admission::PROFILE),
        )
    {
        return Ok(());
    }
    let directory = release::open_root(root)?;
    let contents = release::read_plain_source(&directory, admission::PROFILE)?;
    let profile: toml::Table = std::str::from_utf8(&contents)
        .map_err(|error| error.to_string())?
        .parse()
        .map_err(|error| format!("{}: {error}", admission::PROFILE))?;
    let mut bound = sources
        .filter_map(|(path, key)| {
            let binding = profile.get("vars")?.get(key)?;
            Some((path, key, binding))
        })
        .peekable();
    if bound.peek().is_none() {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(root, rows)?;
    let mut published = Vec::new();
    for (path, key, binding) in bound {
        if !facts::host_owns(root, path, &claimed)? {
            let digest = binding
                .as_str()
                .filter(|value| policy::tools_release_digest(value.as_bytes()))
                .ok_or_else(|| format!("{}: invalid {key}", admission::PROFILE))?;
            published.push((path, digest));
        }
    }
    if published.is_empty() {
        return Ok(());
    }
    let package = selected_package(root, admission::PROFILE, &profile)?;
    let mut documents = Vec::new();
    for (path, digest) in published {
        let member = format!("sources/{path}");
        let bytes = release::verified_package_member(&package, &member, Some(0o644), digest)?;
        documents.push((path.to_owned(), bytes));
    }
    facts::supply_published(root, rows, documents)
}

pub(super) fn selected(candidate: &Candidate, rows: &[facts::WorktreeRow]) -> Result<Readers> {
    let mut readers = Readers::default();
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    if !candidate.tracked_judge_program(admission::PROFILE)
        || facts::entry_exists(&root.join(release::PIN))?
    {
        return Ok(readers);
    }
    let directory = release::open_root(&root)?;
    let contents = release::read_package_file(&directory, admission::PROFILE, None)?
        .ok_or_else(|| format!("missing {}", admission::PROFILE))?;
    let profile: toml::Table = std::str::from_utf8(&contents)
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|e| format!("{}: {e}", admission::PROFILE))?;
    let mut sources = Vec::new();
    let mut claimed = None;
    for (reader, observed) in [
        (&YAML, &mut readers.yaml),
        (&MATERIALS, &mut readers.materials),
    ] {
        let Some(value) = profile
            .get("vars")
            .and_then(|vars| vars.get(reader.binding))
        else {
            continue;
        };
        if !reader.registered(candidate) {
            continue;
        }
        let owned = match &claimed {
            Some(paths) => paths,
            None => claimed.insert(facts::indexed_tools_paths(&root, rows)?),
        };
        if !facts::host_owns(&root, reader.source, owned)? {
            sources.push((reader, reader.digest(value)?, observed));
        }
    }
    if sources.is_empty() {
        return Ok(readers);
    }
    let directory = selected_package(&root, admission::PROFILE, &profile)?;
    for (reader, digest, observed) in sources {
        reader.verify(&directory, digest)?;
        *observed = true;
    }
    Ok(readers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn admission_readers_require_the_canonical_transport_and_default_layout() {
        let (platform, asset, _) = compiled_judge::runtime_platform().unwrap();
        let version = "0.1.0-alpha.15.pr.120";
        let digest = "a".repeat(64);
        let pin = format!(
            r#"[tools."{TOOL}"]
version = "{version}"
[tools."{TOOL}".platforms.{platform}]
url = "https://github.com/the-omega-institute/trureturing-harness-ci/releases/download/current-admission-v{version}/trureturing-admission-{asset}.tar.gz"
checksum = "sha256:{digest}"
"#
        );
        assert_eq!(
            pinned_version(admission::PROFILE, &pin.parse().unwrap()).unwrap(),
            version
        );
        for bad in [
            pin.replace(version, "latest"),
            pin.replace("releases/download/", "releases/other/"),
            pin.replace("sha256:", "sha512:"),
            pin.replace(&digest, "not-a-sha256"),
            pin.replace("version =", "strip_components = 1\nversion ="),
            pin.replace("version =", "bin_path = 'scripts'\nversion ="),
            pin.replace(&format!("platforms.{platform}"), "platforms.unsupported"),
        ] {
            assert!(pinned_version(admission::PROFILE, &bad.parse().unwrap()).is_err());
        }
    }

    #[test]
    fn each_admission_reader_verifies_its_own_mode_digest_and_declaration() {
        use crate::sha256_hex;
        let install = tempfile::tempdir().unwrap();
        let root = release::open_root(install.path()).unwrap();
        for reader in [&YAML, &MATERIALS] {
            let source = format!("internal static class {} {{}}", reader.name);
            let digest = sha256_hex(source.as_bytes());
            let file = install.path().join("sources").join(reader.source);
            assert!(
                reader
                    .verify(&root, &digest)
                    .unwrap_err()
                    .contains("missing package member")
            );
            assert_eq!(
                reader.digest(&toml::Value::String(digest.clone())).unwrap(),
                digest
            );
            assert!(reader.digest(&toml::Value::Integer(1)).is_err());
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, &source).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
            reader.verify(&root, &digest).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(
                reader
                    .verify(&root, &digest)
                    .unwrap_err()
                    .contains("published mode")
            );
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
            fs::write(&file, b"class Other {}").unwrap();
            assert!(
                reader
                    .verify(&root, &digest)
                    .unwrap_err()
                    .contains("SHA-256 differs")
            );
            let other = sha256_hex(b"class Other {}");
            assert!(
                reader
                    .verify(&root, &other)
                    .unwrap_err()
                    .contains("does not declare")
            );
            fs::remove_file(&file).unwrap();
            let elsewhere = install.path().join(reader.name);
            fs::write(&elsewhere, &source).unwrap();
            symlink(elsewhere, file).unwrap();
            assert!(reader.verify(&root, &digest).is_err());
        }
    }

    #[test]
    fn reader_roles_are_independent_and_leave_the_engineering_registry_unresolved() {
        for yaml in [false, true] {
            for materials in [false, true] {
                let readers = Readers { yaml, materials };
                let roles = readers.roles(YAML.data, YAML.name);
                assert_eq!(roles.is_some(), yaml);
                if let Some(role) = roles {
                    assert!(role.data_verifier && !role.consumer);
                }
                let roles = readers.roles(MATERIALS.data, MATERIALS.name);
                assert_eq!(roles.is_some(), materials);
                if let Some(role) = roles {
                    assert!(role.data_verifier && role.consumer);
                }
                assert!(readers.roles(MATERIALS.data, YAML.name).is_none());
                assert!(readers.roles(YAML.data, MATERIALS.name).is_none());
                assert!(
                    readers
                        .roles("Meta/engineering-projects.json", MATERIALS.name)
                        .is_none()
                );
            }
        }
    }
}
