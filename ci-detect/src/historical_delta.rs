use crate::policy::{historical_project_rows, use_historical_delta};
use crate::rule_build_inputs::{Material, verify_material};
use crate::topology_projects::{ProjectInventoryRequest, hash};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

// Each archive authenticates its member paths. Their project contents come from
// the installed engineering inventory and their Reg sources from the material catalog.
const MEMBER_DIGESTS: [(&str, &str); 29] = [
    (
        "5765cf95dd29f8f38161397111d378c2c35e9c9c083feea0ae13d3df12e93fca",
        "457c0b039b13210d612bec89afca490e7220d40f505bd61a04a0ac51cef8b764",
    ),
    (
        "7f97473032b0c0d73b34f24ef0f1a9ab4a6460fe57af580beece52e51827d0bd",
        "db033a22184fde665e0e89135e0187d6ec2f95df02ae1554e6d8579aab58a73c",
    ),
    (
        "f042b99e88d4ed423cd18c9e55248ff31401d72b03043ceb9ae66b05b0a3acf9",
        "ca9f64ea66d0c17a7c9da4deeec6a471d215f5e7ffe49c1c92dfcc675d7e1f1b",
    ),
    (
        "c11368ef8ac46a73a0f98a72e84e35a8f3561ae8451c3841fe86dfddc13d9191",
        "ba8d0b62f3a368a71d6dc04b0202b150c98e2df1c9adf7714bb3681506949e65",
    ),
    (
        "502c5e4f54f018f640443295c9cb6d35e6afe0011ae0214f0ffd5a010c8c9212",
        "ca9f64ea66d0c17a7c9da4deeec6a471d215f5e7ffe49c1c92dfcc675d7e1f1b",
    ),
    (
        "42a9ac3efe865630feee89869a55fd5441621462fc9451ad08f0bfc0d1192bee",
        "ba8d0b62f3a368a71d6dc04b0202b150c98e2df1c9adf7714bb3681506949e65",
    ),
    (
        "b4c2f108c39689a4c62f679445a144e318add9e4bdc697daad2ba30d867818c0",
        "ca9f64ea66d0c17a7c9da4deeec6a471d215f5e7ffe49c1c92dfcc675d7e1f1b",
    ),
    (
        "c329d93098e252c95cc2014c9c08b43ad32c74737283a3c8dbd84c01c08a4065",
        "ba8d0b62f3a368a71d6dc04b0202b150c98e2df1c9adf7714bb3681506949e65",
    ),
    (
        "dcc168c34529be43682e40cd08e3387b1c7d7ca0e52c65044676e2f790d7b85b",
        "b8139d8db910c0f9854460b303ef78e3263ba7cc10a38926d9ec1943599f5af8",
    ),
    (
        "15e18152e9964d4c00ce84ad50ea8ecf30a31bff5f0f2524101161eb4d1ee510",
        "afa5e3095c1b7db5f669a8782393aab2ab476fd6560b0312b8b3618b60aeb711",
    ),
    (
        "6b6e33a039e1e3bfd35a9003b2932cb3295c27254fd8851309d33158c3b146b0",
        "ba8d0b62f3a368a71d6dc04b0202b150c98e2df1c9adf7714bb3681506949e65",
    ),
    (
        "da5362a2b40e32bc0ae498a0d399ee49e3849474f9c988e880f0b5b54036917c",
        "1d91e853a77834141fe522e8cf0c132279ba82d6c9749898ab43f318ebc8ef59",
    ),
    (
        "9f875e4dc5273a854675d540369971c5d0e575d84ce2e38a73e1766e3b021cf0",
        "f678868c61ef8f3bc2488f2e53bbdb3d455b8026a6a0a300f8a4909763db8d7c",
    ),
    (
        "52225403dac10bdc180239ddd139fea5f1e82e6efff4ef2bf6fef929096b8a40",
        "4362b8ca556f34ceb6fed58c0524a6604320c37bd874d486d4ce109d1189a352",
    ),
    (
        "0e9dee83bcc8a134be601e34d3eb8ad2df94bbf68c206de55a52f442e4205b52",
        "602a05e2c859cc4b5ff03c6f430624bcf1e198f5288b07deabe2cbc59ae5b822",
    ),
    (
        "56754f49fb8c2fcb202b91fa117fa3444d62dcdc3ebca00458f442b512c4930d",
        "602a05e2c859cc4b5ff03c6f430624bcf1e198f5288b07deabe2cbc59ae5b822",
    ),
    (
        "cee5ad9a3e5187f45687fc29a0d8305b6cf224834409c1202ca2b305270bde72",
        "1d91e853a77834141fe522e8cf0c132279ba82d6c9749898ab43f318ebc8ef59",
    ),
    (
        "95440bcf8ca4ee5fb9fb17035ccd89cd8b065a20f256b17f10474f884032c822",
        "1d91e853a77834141fe522e8cf0c132279ba82d6c9749898ab43f318ebc8ef59",
    ),
    (
        "1f5548524d5ee52f12e121bbbfaab5d1d4f8f148177d4de885956f9402ac32b8",
        "1d91e853a77834141fe522e8cf0c132279ba82d6c9749898ab43f318ebc8ef59",
    ),
    (
        "f5f854442867e8a20e32c9bbbfd3b8e85d5ca08fd6ce70185e95cd881db2b0df",
        "f678868c61ef8f3bc2488f2e53bbdb3d455b8026a6a0a300f8a4909763db8d7c",
    ),
    (
        "c28e025fb3a89371616cc0e381c2c062c5b6b7b316f6c4d5e47890c3b4826246",
        "4362b8ca556f34ceb6fed58c0524a6604320c37bd874d486d4ce109d1189a352",
    ),
    (
        "e518315fdd2c47b93a3946b738b84b17e6c3fc96c4a87cfbb7559119b68132c8",
        "602a05e2c859cc4b5ff03c6f430624bcf1e198f5288b07deabe2cbc59ae5b822",
    ),
    (
        "72572ffdde1c1f92555d601bc591533015893ae2c35a798b6abce8cea8759250",
        "1d91e853a77834141fe522e8cf0c132279ba82d6c9749898ab43f318ebc8ef59",
    ),
    (
        "709acceae9da6094ba5b879b6d798a0df019de2552404c8f42ec778d6ceb6c12",
        "9dcce32f2cb17eca5ce4cc9fc7e893ea0368a12a549047aa3fd70cad7a55848b",
    ),
    (
        "8ef0eebb6317632b66916b57e235d931a1f7a6b115e1bcc6c5aa286a5de648a8",
        "016ef65330a21df5070ce19892a5376fd1809eefad3f8defaba536079f3e3f50",
    ),
    (
        "92b74b0cf384b02911350bd71f6ac5f584f477cce978974ed921c136b0a378e7",
        "d62adbe91d103ab697612f4128911e6df8e8e76aaea7edffef4de1238e2c497f",
    ),
    (
        "a1cc779578658eac010a68577f6e34e0a0a2cc89f03fbbbde783e935313b83ac",
        "4efcc5a60b1f118380229cc76085d41093e96a952a13434a148fb904813419a0",
    ),
    (
        "d943e696746b3002d4e694dbdd9d0cfde3cefcb2317fd047cb8541323475a6c2",
        "656f06aa8cc27f260fe37fce55c1c6d4064103f9ed05cb8d6482dd2424973cdb",
    ),
    (
        "17d5c556b6ec4a855bf2fbe719dfafe044c1335a073d87f05dfb82f207640c83",
        "1d91e853a77834141fe522e8cf0c132279ba82d6c9749898ab43f318ebc8ef59",
    ),
];
const PROJECT_DIGEST: &str = "8cc7d866273cc6ec17d6be7d5f5368ac416355aa94b8d790048414a1b1a1cecf";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    digest: String,
    change_count: usize,
    #[serde(default)]
    registration_removed: bool,
    pin_deleted: bool,
    candidate_has_release_paths: bool,
}

#[derive(Debug, Serialize)]
pub struct Inputs {
    paths: Vec<String>,
    projects: BTreeMap<String, String>,
    sources: BTreeMap<String, String>,
}

impl Request {
    pub fn resolve(
        &self,
        installation: &Path,
        projects: impl IntoIterator<Item = PathBuf>,
    ) -> crate::Result<Option<Inputs>> {
        self.resolve_with(
            installation,
            projects,
            include_str!("../historical-delta-sources.json"),
            |digest| {
                let output = Command::new(installation.join("managed/tools-release-members"))
                    .args([digest, "empty"])
                    .output()?;
                if !output.status.success() || !output.stderr.is_empty() {
                    return Err(format!(
                        "historical tools membership failed: {} {}",
                        output.status,
                        String::from_utf8_lossy(&output.stderr).trim_end()
                    )
                    .into());
                }
                Ok(output.stdout)
            },
        )
    }

    fn resolve_with(
        &self,
        installation: &Path,
        projects: impl IntoIterator<Item = PathBuf>,
        catalog: &str,
        read_members: impl FnOnce(&str) -> crate::Result<Vec<u8>>,
    ) -> crate::Result<Option<Inputs>> {
        let registered = MEMBER_DIGESTS
            .iter()
            .find(|(digest, _)| *digest == self.digest);
        if !use_historical_delta(
            self.change_count,
            self.registration_removed,
            self.pin_deleted,
            self.candidate_has_release_paths,
            registered.is_some(),
        ) {
            return Ok(None);
        }
        let mut projects = projects.into_iter().peekable();
        if projects.peek().is_none() {
            return Ok(None);
        }
        let (_, inventory_digest) = registered.expect("checked historical archive identity");
        let members = read_members(&self.digest)?;
        if hash(&members) != *inventory_digest {
            return Err("historical tools membership SHA-256 mismatch".into());
        }
        let text = std::str::from_utf8(&members)?;
        let paths: Vec<_> = text.lines().map(str::to_owned).collect();
        let inventory = ProjectInventoryRequest::resolve_historical(PROJECT_DIGEST, projects)?;
        let lookups: Vec<_> = paths
            .iter()
            .filter(|path| path.ends_with(".csproj"))
            .map(|path| inventory.get_key_value(path))
            .collect();
        let selected = historical_project_rows(&lookups)
            .ok_or("historical engineering project inventory does not match tool membership")?;
        let project_files = selected
            .into_iter()
            .map(|(path, digest)| (path.clone(), digest.clone()))
            .collect();
        let materials: BTreeMap<String, Material> = serde_json::from_str(catalog)?;
        let mut sources = BTreeMap::new();
        for (path, material) in materials {
            if !paths.contains(&path) {
                return Err(
                    format!("historical source missing from tool membership: {path}").into(),
                );
            }
            let body = verify_material(&material, installation)
                .map_err(|error| format!("invalid historical source {path}: {error}"))?;
            sources.insert(path, String::from_utf8(body)?);
        }
        Ok(Some(Inputs {
            paths,
            projects: project_files,
            sources,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_project_lookups_require_every_archived_row() {
        assert_eq!(historical_project_rows::<u8>(&[]), Some(vec![]));
        assert_eq!(
            historical_project_rows(&[Some(3), Some(1)]),
            Some(vec![3, 1])
        );
        assert_eq!(historical_project_rows(&[Some(3), None, Some(1)]), None);
    }

    fn retirement() -> Request {
        Request {
            digest: MEMBER_DIGESTS[0].0.to_owned(),
            change_count: 1,
            registration_removed: false,
            pin_deleted: true,
            candidate_has_release_paths: false,
        }
    }

    #[test]
    fn historical_membership_is_only_requested_for_registered_pure_retirement() {
        for request in [
            Request {
                digest: "f".repeat(64),
                ..retirement()
            },
            Request {
                change_count: 2,
                ..retirement()
            },
            Request {
                change_count: 3,
                registration_removed: true,
                ..retirement()
            },
            Request {
                pin_deleted: false,
                ..retirement()
            },
            Request {
                candidate_has_release_paths: true,
                ..retirement()
            },
        ] {
            assert!(
                request
                    .resolve_with(
                        Path::new("."),
                        [PathBuf::from("unused")],
                        "unused",
                        |_| panic!("historical inputs must not be read")
                    )
                    .unwrap()
                    .is_none()
            );
        }
        assert!(
            retirement()
                .resolve_with(Path::new("."), [], "unused", |_| panic!(
                    "no historical topology inventory configured"
                ))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_retired_lock_and_its_authenticated_registration_use_the_same_historical_inventory() {
        let expected = retirement()
            .resolve_with(Path::new("."), [PathBuf::from("unused")], "unused", |_| {
                Ok(vec![])
            })
            .unwrap_err()
            .to_string();
        let observed = Request {
            change_count: 2,
            registration_removed: true,
            ..retirement()
        }
        .resolve_with(Path::new("."), [PathBuf::from("unused")], "unused", |_| {
            Ok(vec![])
        })
        .unwrap_err()
        .to_string();
        assert_eq!(observed, expected);
        assert!(observed.contains("membership"));
    }

    #[test]
    fn altered_membership_is_rejected_before_project_inventory_io() {
        let error = retirement()
            .resolve_with(Path::new("."), [PathBuf::from("missing")], "{}", |digest| {
                assert_eq!(digest, MEMBER_DIGESTS[0].0);
                Ok(b"tools/forged.csproj\n".to_vec())
            })
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "historical tools membership SHA-256 mismatch"
        );
    }
}
