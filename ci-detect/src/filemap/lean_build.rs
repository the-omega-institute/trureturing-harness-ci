use super::{
    Registry, Result, facts, release, scope::Scope, workspace_package,
    workspace_package::supply_snapshot,
};
use std::collections::BTreeSet;
use std::path::Path;

const PROFILE: &str = "Meta/lean-build-workspace/mise.toml";
const GIT_READER: &str = "tools/scripts/worktree/lean-git/git";
const DIGEST: &str = "TRURETURING_FILEMAP_LEAN_BUILD_GIT_SHA256";
const READOUT_DIGEST: &str = "TRURETURING_FILEMAP_DEPENDENCY_READOUT_SHA256";
const READOUT_SOURCES: &[(&str, u32)] = &[
    ("tools/lean-inspector/DependencyReadoutMain.lean", 0o644),
    (
        "tools/lean-inspector/LeanInformationAudit/DependencyReadout.lean",
        0o644,
    ),
];
const PROVENANCE_DIGEST: &str = "TRURETURING_FILEMAP_INSPECTOR_PROVENANCE_SHA256";
const PROVENANCE_SOURCES: &[(&str, u32)] = &[
    (
        "tools/lean-inspector/LeanInformationAudit/ReadoutProvenance/Carriers.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/ReadoutProvenance/Family.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/ReadoutProvenance/State.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/ReadoutProvenance/Types.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/ReadoutProvenance/View.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Registry/ArenaProvenance.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Registry/Repository.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Registry/SourceBinder.lean",
        0o644,
    ),
];
const CONTRACT_DIGEST: &str = "TRURETURING_FILEMAP_INSPECTOR_CONTRACT_SHA256";
const CONTRACT_SOURCES: &[(&str, u32)] = &[
    (
        "tools/lean-inspector/LeanInformationAudit/Contract/CompiledExpressions.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Contract/Decoder.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Contract/Discovery.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Contract/InputDiscovery.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Contract/Literal.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Contract/RootStructure.lean",
        0o644,
    ),
    (
        "tools/lean-inspector/LeanInformationAudit/Contract/SourceAudit.lean",
        0o644,
    ),
];
const PACKAGE: workspace_package::Package = workspace_package::Package {
    profile: PROFILE,
    label: "public Lean build",
    releases: &[
        workspace_package::Release {
            version: "0.1.0-alpha.10.pr.229",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:0ae161fa8e0f8ad48ba0c234b1fb22eaa6407c27b964a75dfd9988b68f072c5b",
                    "67cfc9da341fcb72c764dd4f1da5231581bebf814447e9efb895add2dc43f91f",
                ),
                (
                    "linux-x64",
                    "sha256:02696032cde25a33de9dc27af9dcadb9c965ce7de574dfd4e404f24c54570f25",
                    "557426471749656106f29f4b7d3823085230bcfc03b1736876216991c6522710",
                ),
                (
                    "macos-arm64",
                    "sha256:7f5767eaf98ca3ae0c4f6e95265c3657716b60e560d8f15161d7559d35611c12",
                    "a04fb0ad87dadb8dc31d73112fcab6eb451bdd7566c1666cfb40d57b73d4990d",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-alpha.11.pr.300",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:5c1b6f229b45ffdfd17e1f85f94521b7ffa6a72d71bb2672e3d677ddc98e3a1f",
                    "ba0d100c5d89cc0ebb20c36a6c673812dfe14d2342e9806f16471176b443ebcc",
                ),
                (
                    "linux-x64",
                    "sha256:f519859baf7c6c5d2667cee2732eab5cbb8d8e062c981bac8cb24eee49f79731",
                    "6b4f1aea3ecda2827ee358e3dc52735d92473979d1a7ffab1315f1fd9b55c36f",
                ),
                (
                    "macos-arm64",
                    "sha256:2224fd9b926611cd483228abb2b4c7537b79d68086b702a2b94c7cf21a62c22d",
                    "cfefeb28ac67630ac385bcd0450236dc40f32ecc0c66aeeeefb9665d55ce0906",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-beta.3.pr.449",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:ca1eb685ddce81954f58eb1d464faa7b900f49e94b87bec245c61b924bcff8da",
                    "8f6a903ee4086992ff3a32d477217d7b904698d581b500422e46f82d470a7de5",
                ),
                (
                    "linux-x64",
                    "sha256:6e704dbd329cd563d423dc0f41f63d04ebd15cd46d32f7e45c418714497fe9f4",
                    "de56020b21eea79868fe221c929b38a73ceb8887e94fa596dbbbfc516d2f20d8",
                ),
                (
                    "macos-arm64",
                    "sha256:77e10152d65fb8033bc8ca6554fa3a3e9deb7af09fc3fde9d60e627d09dca7ee",
                    "4855ac02a011b72c71048e56c3005d813dff0be01061aee8a5f673bae54febfb",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-beta.4.pr.450",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:67b47f717630982a93bbe2e2802f4cdad96b5f2f4b8dbc67e3bfaa911f3f93cc",
                    "2780c9a9e7cf32c603e755422bbefdd917d992908cdf222d0b2fb1a54f858af9",
                ),
                (
                    "linux-x64",
                    "sha256:4536096a70569c073fb70104cc98e2e4c57f3276f1de63a5b339d4bae5ef097f",
                    "42103aa8b9bd824061b27af254264e7dcd1d0f04a0bddc53f729978432a0ed56",
                ),
                (
                    "macos-arm64",
                    "sha256:7eb089f41f35e529d1b9fced5ac92e641bc3ceb5e3afe320cbb7a608fbafc83d",
                    "5e235c14b802ec18e00ee654f6c9b93d0420121b29765b9ff25de56671e145e8",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-beta.5.pr.451",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:20dcb19b4724b22810ac1217396af287928034ab964e13d59f7c2c33a9280955",
                    "709ca984142d5c848ad528a02f37b498303df982aed088136bd269981f3f18e3",
                ),
                (
                    "linux-x64",
                    "sha256:a27f03fe0b00c11c24ef7ca24034435c0833b1996f9c5dd4fd0a90c671d9f837",
                    "351694216eeb84d7b0fd4cf42e826e0c5e8258feffe17f16d2332cf92521f087",
                ),
                (
                    "macos-arm64",
                    "sha256:a1dcb34ea9c577cda75d27c6bccbeacbe02b9959f1c81e6fcc2184ad12a92aff",
                    "d0a4bfe5abb740ff4a859823d7d24804a379db1122cd63dfcec9fc3c8bfb27be",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-alpha.66.pr.839.from.451",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:ec74eaf7ab09b2f83a39e58e329e1d60f8a781b58b6ef1152bfac318945b1dc6",
                    "709ca984142d5c848ad528a02f37b498303df982aed088136bd269981f3f18e3",
                ),
                (
                    "linux-x64",
                    "sha256:51a9680ca0c15ad80e325685eefd080eabaaf9cd899292cf5f13d782a153b0f0",
                    "351694216eeb84d7b0fd4cf42e826e0c5e8258feffe17f16d2332cf92521f087",
                ),
                (
                    "macos-arm64",
                    "sha256:364a9bf6682fa3cdfb8a479a2dade6ce10d462c2939197fdfd8be648e23dc939",
                    "d0a4bfe5abb740ff4a859823d7d24804a379db1122cd63dfcec9fc3c8bfb27be",
                ),
            ],
        },
        workspace_package::Release {
            version: "0.1.0-alpha.1.pr.1114",
            assets: &[
                (
                    "linux-arm64",
                    "sha256:a73e134fdb98cefc1eb186148229b9dac360987c8bbaf3797a8cc1b5e09b9261",
                    "6986dfbe6f6131b4d3e79c1f4e427e6840c6fcc895f9b0f19d81ff09e889a00c",
                ),
                (
                    "linux-x64",
                    "sha256:f2dfd283e42a79032162686ce586df2693b157ebb8610c37729efa3189569c8c",
                    "c2da933148f12977e5b46e9e10fbfdc1839c5c8b7f44e76897a0896a7d8180d9",
                ),
                (
                    "macos-arm64",
                    "sha256:59ce5767a7de563a019ca1615bef4755d907d7c1c730b20d40c7ead8d641ee94",
                    "adbc1c230df2e1fb62a29071a097fe20b2749ce88c0e090192f6bbb5fce0dccd",
                ),
            ],
        },
    ],
};

fn reader(package: &std::os::fd::OwnedFd, expected: &str) -> Result<Vec<u8>> {
    workspace_package::require_registered_sources(
        package,
        &[(GIT_READER, 0o755)],
        "Git reader workspace",
    )?;
    release::verified_package_member(package, GIT_READER, Some(0o755), expected)
}

// Native Lake never stages Git or Python. The selected compiled judge still
// uses these workspace members. Its inventory lives at the registered path,
// while the legacy build kept a separate workspace copy of that file.
fn reader_package(
    host: &Path,
    registry: &Registry,
    rows: &[facts::WorktreeRow],
) -> Result<(std::os::fd::OwnedFd, bool)> {
    let (package, lake) = PACKAGE.open_selected(host)?;
    if lake {
        Ok((
            super::compiled_judge::verified_workspace(host, registry, rows)?,
            true,
        ))
    } else {
        Ok((package, false))
    }
}

// Verify staged copies independently from the private cache and Inspector packages.
pub(super) fn workspace_reader(
    host: &Path,
    registry: &Registry,
    rows: &[facts::WorktreeRow],
    path: &str,
) -> Result<Vec<u8>> {
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE)) {
        return Err(format!(
            "{PROFILE}: missing registered Lean build workspace"
        ));
    }
    let root = std::path::absolute(host).map_err(|e| e.to_string())?;
    let (package, shared) = reader_package(&root, registry, rows)?;
    let (member, digest) = match path {
        "tools/scripts/worktree/lean_artifact_inventory.py" => (
            if shared {
                path
            } else {
                "workspace/tools/scripts/worktree/lean_artifact_inventory.py"
            },
            "261939b371688411002bf69bc43062750be9d22330c56431abeeee1d73ec8685",
        ),
        "tools/lean-inspector/build_work.py" => (
            path,
            "af2b12e15bf5b262e24f47c6cb7478964b9550f3c44f05c611e07245047e6886",
        ),
        _ => return Err(format!("{path}: unexpected workspace reader")),
    };
    release::verified_package_member(&package, member, Some(0o644), digest)
}

fn source_files(
    package: &std::os::fd::OwnedFd,
    sources: &[(&str, u32)],
    expected: &str,
    label: &str,
) -> Result<Vec<(String, facts::Mode, Vec<u8>)>> {
    workspace_package::require_registered_sources(package, sources, label)?;
    release::registered_source_files(package, sources, expected, label)
}

fn registration(path: &str) -> &str {
    if path.starts_with("tools/lean-inspector/LeanInformationAudit/Contract/") {
        "tools/lean-inspector/LeanInformationAudit/Contract/**/*.lean"
    } else if path.starts_with("tools/lean-inspector/LeanInformationAudit/ReadoutProvenance/") {
        "tools/lean-inspector/LeanInformationAudit/ReadoutProvenance/**/*.lean"
    } else if path.starts_with("tools/lean-inspector/LeanInformationAudit/Registry/") {
        "tools/lean-inspector/LeanInformationAudit/Registry/**/*.lean"
    } else {
        path
    }
}

/// Resolve the modules used by the dependency reader and the report inspector
/// from the public Lean build workspace selected by this checkout.
pub(super) fn supply_sources(
    host: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let groups = [
        (CONTRACT_DIGEST, CONTRACT_SOURCES, "Inspector contract"),
        (
            READOUT_DIGEST,
            READOUT_SOURCES,
            "compiled dependency readout",
        ),
        (
            PROVENANCE_DIGEST,
            PROVENANCE_SOURCES,
            "Inspector provenance and registry",
        ),
    ];
    if !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE))
        || groups
            .iter()
            .all(|(key, _, _)| std::env::var_os(key).is_none())
    {
        return Ok(());
    }
    let claimed = facts::indexed_tools_paths(host, rows)?;
    let mut selected = Vec::new();
    for (key, sources, label) in groups {
        let Some(value) = std::env::var_os(key) else {
            continue;
        };
        let mut needed = BTreeSet::new();
        for &(path, _) in sources {
            if scope.includes(path)
                && registry.registered_judge_program_pattern(path, registration(path))
                && !facts::claimed_path(path, &claimed)
            {
                needed.insert(path);
            }
        }
        if !needed.is_empty() {
            selected.push((key, value, sources, needed, label));
        }
    }
    if selected.is_empty() {
        return Ok(());
    }
    let host = std::path::absolute(host).map_err(|error| error.to_string())?;
    let package = PACKAGE.open(&host)?;
    let mut files = Vec::new();
    for (key, value, sources, needed, label) in selected {
        let expected = value
            .to_str()
            .filter(|value| crate::policy::tools_release_digest(value.as_bytes()))
            .ok_or_else(|| format!("{key}: expected a SHA-256 digest"))?;
        files.extend(
            source_files(&package, sources, expected, label)?
                .into_iter()
                .filter(|(path, _, _)| needed.contains(path.as_str())),
        );
    }
    supply_snapshot(&host, rows, files)
}

/// Authenticate the Git adapter still used by the staged Report workspace.
pub(super) fn supply(
    host: &Path,
    registry: &Registry,
    rows: &mut Vec<facts::WorktreeRow>,
    scope: &Scope,
) -> Result<()> {
    let Some(digest) = std::env::var_os(DIGEST) else {
        return Ok(());
    };
    if !scope.includes(GIT_READER)
        || !registry.registered_judge_program(GIT_READER)
        || !registry.tracked_judge_program(PROFILE, rows.iter().find(|row| row.path == PROFILE))
        || facts::claimed_path(GIT_READER, &facts::indexed_tools_paths(host, rows)?)
    {
        return Ok(());
    }
    let host = std::path::absolute(host).map_err(|error| error.to_string())?;
    let (package, _) = reader_package(&host, registry, rows)?;
    let expected = digest
        .to_str()
        .filter(|value| crate::policy::tools_release_digest(value.as_bytes()))
        .ok_or_else(|| format!("{DIGEST}: expected a SHA-256 digest"))?;
    let contents = reader(&package, expected)?;
    supply_snapshot(
        &host,
        rows,
        [(GIT_READER.to_owned(), facts::Mode::Executable, contents)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };
    #[test]
    fn native_lake_is_specific_to_the_public_build_and_bound_to_its_archive() {
        let lake = PACKAGE
            .releases
            .iter()
            .find(|r| r.version == "0.1.0-alpha.1.pr.1114")
            .unwrap();
        for &(platform, checksum, native) in lake.assets {
            let asset = match platform {
                "linux-arm64" => "linux-aarch64",
                "linux-x64" => "linux-x86_64",
                "macos-arm64" => "macos-aarch64",
                _ => unreachable!(),
            };
            let raw = format!(
                r#"
                version = "{}"
                strip_components = 0
                bin_path = "."
                [platforms.{platform}]
                checksum = "{checksum}"
                url = "https://github.com/the-omega-institute/trureturing-harness-lean/releases/download/lake-build-runtime-v{}/lake-{asset}.tar.gz"
            "#,
                lake.version, lake.version
            );
            let check =
                |s: &str| PACKAGE.identity(&s.parse::<toml::Table>().unwrap(), platform, asset);
            assert_eq!(check(&raw).unwrap(), (native, true));
            let other = workspace_package::Package {
                profile: "Meta/report-prepare-workspace/mise.toml",
                ..PACKAGE
            };
            assert!(
                other
                    .identity(&raw.parse().unwrap(), platform, asset)
                    .is_err()
            );
            assert!(
                super::super::compiled_judge::verify_runtime_pin(
                    &raw.parse().unwrap(),
                    platform,
                    asset
                )
                .is_err()
            );
            for bad in [
                raw.replace("lake-build-runtime-v", "compiled-judge-runtime-v"),
                raw.replace(
                    &format!("lake-{asset}"),
                    "trureturing-compiled-judge-runtime-linux-x86_64",
                ),
                raw.replace("releases/download/", "releases/latest/download/"),
                raw.replace(lake.version, "0.1.0-alpha.1.pr.11140"),
                raw.replace(checksum, &format!("sha256:{}", "f".repeat(64))),
                raw.replace("strip_components = 0", "strip_components = 1"),
                raw.replace("bin_path = \".\"", "bin_path = \"bin\""),
            ] {
                assert!(check(&bad).is_err(), "{bad}");
            }
        }
    }

    #[test]
    fn public_build_checks_version_platform_and_checksum_together() {
        assert_eq!(PACKAGE.releases.len(), 7);
        for release in PACKAGE.releases {
            assert_eq!(release.assets.len(), 3);
            for &(platform, checksum, native) in release.assets {
                assert_eq!(
                    PACKAGE
                        .native_digest(release.version, platform, checksum)
                        .unwrap(),
                    native
                );
                for other in PACKAGE.releases {
                    if release.version != other.version {
                        assert!(
                            PACKAGE
                                .native_digest(other.version, platform, checksum)
                                .is_err()
                        );
                    }
                }
                assert!(
                    PACKAGE
                        .native_digest("unissued", platform, checksum)
                        .is_err()
                );
                assert!(
                    PACKAGE
                        .native_digest(release.version, "unknown", checksum)
                        .is_err()
                );
                for &(different_platform, _, _) in release.assets {
                    if different_platform != platform {
                        assert!(
                            PACKAGE
                                .native_digest(release.version, different_platform, checksum)
                                .is_err()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn reissued_public_build_keeps_the_native_command() {
        let original = PACKAGE
            .releases
            .iter()
            .find(|r| r.version == "0.1.0-beta.5.pr.451")
            .unwrap();
        let reissued = PACKAGE
            .releases
            .iter()
            .find(|r| r.version == "0.1.0-alpha.66.pr.839.from.451")
            .unwrap();
        for &(platform, checksum, _) in reissued.assets {
            let &(_, _, native) = original.assets.iter().find(|a| a.0 == platform).unwrap();
            assert_eq!(
                PACKAGE
                    .native_digest(reissued.version, platform, checksum)
                    .unwrap(),
                native
            );
        }
    }

    #[test]
    fn readout_requires_both_registered_modules_with_their_bound_bytes() {
        exercise_sources(READOUT_SOURCES, "compiled dependency readout");
    }

    #[test]
    fn inspector_provenance_requires_all_eight_registered_compiler_inputs() {
        assert_eq!(PROVENANCE_SOURCES.len(), 8);
        exercise_sources(PROVENANCE_SOURCES, "Inspector provenance and registry");
    }

    #[test]
    fn inspector_contract_requires_all_seven_registered_compiler_inputs() {
        for &(path, _) in CONTRACT_SOURCES {
            assert_eq!(
                registration(path),
                "tools/lean-inspector/LeanInformationAudit/Contract/**/*.lean"
            );
        }
        assert_eq!(CONTRACT_SOURCES.len(), 7);
        exercise_sources(CONTRACT_SOURCES, "Inspector contract");
    }

    fn exercise_sources(sources: &[(&str, u32)], label: &str) {
        let fixture = tempfile::tempdir().unwrap();
        let package = release::open_root(fixture.path()).unwrap();
        let mut record = Vec::new();
        let mut registration = String::new();
        for &(path, mode) in sources {
            let file = fixture.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, path).unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
            registration.push_str(path);
            registration.push('\n');
            for field in [path, "100644", &crate::sha256_hex(path.as_bytes())] {
                record.extend_from_slice(field.as_bytes());
                record.push(0);
            }
        }
        let manifest = fixture.path().join("runtime-files.txt");
        fs::write(&manifest, &registration).unwrap();
        let expected = crate::sha256_hex(&record);
        let files = source_files(&package, sources, &expected, label).unwrap();
        assert_eq!(files.len(), sources.len());
        for (name, mode, contents) in files {
            assert_eq!(mode.name(), "100644");
            assert_eq!(contents, name.as_bytes());
        }
        fs::write(&manifest, sources[0].0).unwrap();
        assert!(source_files(&package, sources, &expected, label).is_err());
        fs::write(manifest, registration).unwrap();
        fs::write(fixture.path().join(sources[1].0), "changed").unwrap();
        assert!(source_files(&package, sources, &expected, label).is_err());
    }

    #[test]
    fn staged_workspace_readers_cannot_use_the_private_revision() {
        let fixture = tempfile::tempdir().unwrap();
        let host = fixture.path();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(host)
                .status()
                .unwrap()
                .success()
        );
        for path in [
            "tools/scripts/worktree/lean_artifact_inventory.py",
            "tools/lean-inspector/build_work.py",
        ] {
            let file = host.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let inspect = |bytes: &[u8]| {
                let mut rows = Vec::new();
                workspace_package::supply_plain_snapshot(
                    host,
                    &mut rows,
                    vec![(path.to_owned(), bytes.to_vec())],
                )?;
                Ok::<_, String>(rows.len())
            };
            assert_eq!(inspect(b"private").unwrap(), 1);
            fs::write(&file, b"workspace").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(inspect(b"workspace").unwrap(), 1);
            assert!(
                inspect(b"private")
                    .unwrap_err()
                    .contains("differs from its release")
            );
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(inspect(b"workspace").is_err());
        }
    }

    #[test]
    fn ignored_build_copies_must_match_the_release_and_respect_staged_deletions() {
        let fixture = tempfile::tempdir().unwrap();
        let host = fixture.path();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .current_dir(host)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "--quiet"]);
        let copy = host.join(GIT_READER);
        let bytes = b"verified reader";
        let inspect = || {
            let mut rows = Vec::new();
            supply_snapshot(
                host,
                &mut rows,
                [(
                    GIT_READER.to_owned(),
                    facts::Mode::Executable,
                    bytes.to_vec(),
                )],
            )?;
            Ok::<_, String>(rows)
        };
        assert_eq!(inspect().unwrap().len(), 1);
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::write(host.join(".gitignore"), "/tools/\n").unwrap();
        fs::write(&copy, bytes).unwrap();
        fs::set_permissions(&copy, fs::Permissions::from_mode(0o755)).unwrap();
        let rows = inspect().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].published_contents.as_deref(),
            Some(bytes.as_slice())
        );
        fs::set_permissions(&copy, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(inspect().is_err());
        fs::set_permissions(&copy, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(&copy, b"modified").unwrap();
        assert!(inspect().is_err());
        fs::write(&copy, bytes).unwrap();
        let target = host.join("reader");
        fs::rename(&copy, &target).unwrap();
        symlink(&target, &copy).unwrap();
        assert!(inspect().is_err());
        fs::remove_file(&copy).unwrap();
        fs::rename(&target, &copy).unwrap();
        git(&["add", "-f", GIT_READER]);
        git(&[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "--no-gpg-sign",
            "-qm",
            "stage reader",
        ]);
        git(&["rm", "--cached", "-q", GIT_READER]);
        assert!(inspect().unwrap().is_empty());
    }

    #[test]
    fn public_lean_build_requires_the_registered_executable_git_reader() {
        let root = tempfile::tempdir().unwrap();
        let package = release::open_root(root.path()).unwrap();
        let path = root.path().join(GIT_READER);
        let registration = root.path().join("runtime-files.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&registration, GIT_READER).unwrap();
        let contents = b"issued git reader";
        let digest = crate::sha256_hex(contents);
        assert!(reader(&package, &digest).is_err());
        fs::write(&path, contents).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(reader(&package, &digest).unwrap(), contents);
        assert!(reader(&package, &crate::sha256_hex(b"other")).is_err());
        fs::write(&registration, "").unwrap();
        assert!(reader(&package, &digest).is_err());
        fs::write(&registration, GIT_READER).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(reader(&package, &digest).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let same = root.path().join("same-reader");
        fs::rename(&path, &same).unwrap();
        symlink(same, path).unwrap();
        assert!(reader(&package, &digest).is_err());
    }
}
