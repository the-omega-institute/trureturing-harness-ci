use crate::policy::{
    first_missing_input, rule_admission_profile, rule_build_input_available, rule_material_lookup,
    rule_retirement_binding,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

const MANIFEST: &str = "Meta/engineering-projects.json";
const BINDING: &str = "Meta/ReportProducers/source-rule-build-inputs.json";
const LEGACY_PIN: &str = "Meta/tools-release.json";
const ADMISSION_PROFILE: &str = "Meta/current-admission/mise.toml";

/// The caller validates the engineering manifest and enumerates the same snapshot.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleBuildInputs {
    inputs: Vec<String>,
    paths: HashSet<String>,
    retirement: Option<Retirement>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Retirement {
    binding: String,
    inventoried: HashSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    schema: String,
}

#[derive(Deserialize)]
pub(crate) struct Material {
    member: String,
    sha256: String,
}

impl RuleBuildInputs {
    pub fn select(self, installation: &Path) -> Result<Vec<String>, String> {
        self.select_with_catalog(installation, include_str!("../rule-build-materials.json"))
    }

    fn select_with_catalog(
        self,
        installation: &Path,
        catalog: &str,
    ) -> Result<Vec<String>, String> {
        if !self.paths.contains(MANIFEST) {
            return Err(format!(
                "missing engineering project registration: {MANIFEST}"
            ));
        }
        let mut verified_replacements = HashSet::new();
        if let Some(retirement) = &self.retirement {
            if !rule_retirement_binding(
                self.paths.contains(LEGACY_PIN),
                retirement.inventoried.contains(LEGACY_PIN),
                self.paths.contains(BINDING),
            ) {
                return Err(format!(
                    "invalid protected rule build input binding: {BINDING}"
                ));
            }
            retirement.validate_binding()?;
            if !rule_admission_profile(
                self.paths.contains(ADMISSION_PROFILE),
                retirement.inventoried.contains(ADMISSION_PROFILE),
            ) {
                return Err(format!(
                    "registered admission profile is absent or not a tracked regular file: {ADMISSION_PROFILE}"
                ));
            }
            let materials: BTreeMap<String, Material> =
                serde_json::from_str(catalog).map_err(|error| {
                    format!("invalid packaged rule build material catalog: {error}")
                })?;
            verified_replacements.insert(LEGACY_PIN.to_owned());
            for path in &self.inputs {
                if !rule_material_lookup(
                    self.paths.contains(path),
                    retirement.inventoried.contains(path),
                ) {
                    continue;
                }
                if let Some(material) = materials.get(path) {
                    verify_material(material, installation).map_err(|error| {
                        format!("invalid published rule build input: {path}: {error}")
                    })?;
                    verified_replacements.insert(path.clone());
                }
            }
        }
        let present: Vec<bool> = self
            .inputs
            .iter()
            .map(|path| {
                rule_build_input_available(
                    self.paths.contains(path),
                    self.retirement
                        .as_ref()
                        .is_some_and(|binding| binding.inventoried.contains(path)),
                    verified_replacements.contains(path),
                )
            })
            .collect();
        if let Some(index) = first_missing_input(&present) {
            return Err(format!(
                "registered rule build input is absent: {} (registration {MANIFEST})",
                self.inputs[index]
            ));
        }
        let mut selected = self.inputs;
        let extras = if self.retirement.is_some() {
            &[MANIFEST, BINDING, ADMISSION_PROFILE][..]
        } else {
            &[MANIFEST][..]
        };
        for &path in extras {
            if !selected.iter().any(|input| input == path) {
                selected.push(path.to_owned());
            }
        }
        Ok(selected)
    }
}

impl Retirement {
    fn validate_binding(&self) -> Result<(), String> {
        let binding: Binding = serde_json::from_str(&self.binding).map_err(|error| {
            format!("invalid protected rule build input binding: {BINDING}: {error}")
        })?;
        if binding.schema != "source-rule-build-inputs-v1" {
            return Err(format!(
                "invalid protected rule build input binding schema: {BINDING}"
            ));
        }
        Ok(())
    }
}

pub(crate) fn verify_material(material: &Material, installation: &Path) -> crate::Result<Vec<u8>> {
    let path = installation.join(&material.member);
    let mut directory = installation.to_path_buf();
    let parent = Path::new(&material.member)
        .parent()
        .ok_or("missing member directory")?;
    for component in parent.components() {
        directory.push(component);
        if !fs::symlink_metadata(&directory)?.is_dir() {
            return Err("invalid member directory".into());
        }
    }
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 1024 * 1024 {
        return Err("invalid member type or length".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(metadata.len() + 1)
        .read_to_end(&mut bytes)?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if digest != material.sha256 {
        return Err("SHA-256 mismatch".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = "tools/StrataLint.Engine/packages.lock.json";
    const MEMBER: &str = "managed/RuleBuildInputs/packages.lock.json";
    const HOST_INPUT: &str = ".editorconfig";
    const OPT_IN: &str = r#"{"schema":"source-rule-build-inputs-v1"}"#;
    const MATERIAL: &[u8] = b"fixture lock file";

    fn retirement_request() -> RuleBuildInputs {
        let paths: HashSet<_> = [MANIFEST, BINDING, ADMISSION_PROFILE, HOST_INPUT]
            .map(str::to_owned)
            .into_iter()
            .collect();
        RuleBuildInputs {
            inputs: [LEGACY_PIN, HOST_INPUT, LOCK].map(str::to_owned).to_vec(),
            retirement: Some(Retirement {
                binding: OPT_IN.to_owned(),
                inventoried: paths.clone(),
            }),
            paths,
        }
    }

    fn select_retirement(
        request: RuleBuildInputs,
        installation: &Path,
    ) -> Result<Vec<String>, String> {
        let catalog = serde_json::json!({
            LOCK: {
                "member": MEMBER,
                "sha256": "f0c1a9ab163afab3a2d096838ffe4b059b9bbca6f7df4a3312f6a1ca31abcbb3"
            }
        });
        request.select_with_catalog(installation, &catalog.to_string())
    }

    fn expected_retirement_inputs() -> Vec<String> {
        [
            LEGACY_PIN,
            HOST_INPUT,
            LOCK,
            MANIFEST,
            BINDING,
            ADMISSION_PROFILE,
        ]
        .map(str::to_owned)
        .to_vec()
    }

    #[test]
    fn retirement_uses_packaged_material_and_keeps_each_logical_path() {
        let installation = tempfile::tempdir().unwrap();
        let member = installation.path().join(MEMBER);
        fs::create_dir_all(member.parent().unwrap()).unwrap();
        fs::write(&member, MATERIAL).unwrap();
        assert_eq!(
            select_retirement(retirement_request(), installation.path()),
            Ok(expected_retirement_inputs())
        );
        fs::write(&member, b"incorrect").unwrap();
        assert!(
            select_retirement(retirement_request(), installation.path())
                .unwrap_err()
                .contains("SHA-256 mismatch")
        );
        fs::remove_file(member).unwrap();
        assert!(
            select_retirement(retirement_request(), installation.path())
                .unwrap_err()
                .starts_with(&format!("invalid published rule build input: {LOCK}: "))
        );
    }

    #[test]
    fn retirement_guard_order_matches_the_installed_selector() {
        let installation = tempfile::tempdir().unwrap();
        for mask in 0u8..128 {
            let mut request = retirement_request();
            let retirement = request.retirement.as_mut().unwrap();
            if mask & 1 != 0 {
                request.paths.remove(MANIFEST);
            }
            if mask & 2 != 0 {
                request.paths.insert(LEGACY_PIN.into());
            }
            if mask & 4 != 0 {
                retirement.inventoried.insert(LEGACY_PIN.into());
            }
            if mask & 8 != 0 {
                request.paths.remove(BINDING);
            }
            if mask & 16 != 0 {
                retirement.binding = r#"{"schema":"other"}"#.into();
            }
            if mask & 32 != 0 {
                request.paths.remove(ADMISSION_PROFILE);
            }
            if mask & 64 != 0 {
                retirement.inventoried.remove(ADMISSION_PROFILE);
            }
            let error = request
                .select_with_catalog(installation.path(), "{")
                .unwrap_err();
            let expected = match mask.trailing_zeros() {
                0 => "missing engineering project registration:",
                1..=3 => "invalid protected rule build input binding:",
                4 => "invalid protected rule build input binding schema:",
                5..=6 => "registered admission profile is absent or not a tracked regular file:",
                _ => "invalid packaged rule build material catalog:",
            };
            assert!(error.starts_with(expected), "mask {mask}: {error}");
        }
    }

    #[test]
    fn retirement_distinguishes_an_original_from_an_incomplete_inventory() {
        let installation = tempfile::tempdir().unwrap();
        let mut request = retirement_request();
        request
            .retirement
            .as_mut()
            .unwrap()
            .inventoried
            .insert(LOCK.into());
        request.paths.insert(LOCK.into());
        assert_eq!(
            select_retirement(request, installation.path()),
            Ok(expected_retirement_inputs())
        );

        let member = installation.path().join(MEMBER);
        fs::create_dir_all(member.parent().unwrap()).unwrap();
        fs::write(&member, MATERIAL).unwrap();
        let mut request = retirement_request();
        request
            .retirement
            .as_mut()
            .unwrap()
            .inventoried
            .insert(LOCK.into());
        assert!(
            select_retirement(request, installation.path())
                .unwrap_err()
                .starts_with(&format!("registered rule build input is absent: {LOCK}"))
        );
    }

    #[test]
    fn retirement_requires_host_material_and_a_tracked_admission_profile() {
        let installation = tempfile::tempdir().unwrap();
        let mut request = retirement_request();
        request.paths.insert(LOCK.into());
        request.paths.remove(HOST_INPUT);
        assert!(
            select_retirement(request, installation.path())
                .unwrap_err()
                .starts_with(&format!(
                    "registered rule build input is absent: {HOST_INPUT}"
                ))
        );

        let mut request = retirement_request();
        request
            .retirement
            .as_mut()
            .unwrap()
            .inventoried
            .remove(ADMISSION_PROFILE);
        assert!(
            select_retirement(request, installation.path())
                .unwrap_err()
                .starts_with(
                    "registered admission profile is absent or not a tracked regular file"
                )
        );
    }

    #[test]
    fn retirement_rejects_invalid_declarations_and_a_conflicting_legacy_pin() {
        for binding in [
            r#"{"schema":"unknown"}"#,
            r#"{"schema":"source-rule-build-inputs-v1","schema":"source-rule-build-inputs-v1"}"#,
            r#"{"schema":"source-rule-build-inputs-v1","release_profiles":{}}"#,
        ] {
            let mut request = retirement_request();
            request.retirement.as_mut().unwrap().binding = binding.into();
            assert!(
                select_retirement(request, Path::new("."))
                    .unwrap_err()
                    .starts_with("invalid protected rule build input binding")
            );
        }
        let mut request = retirement_request();
        request
            .retirement
            .as_mut()
            .unwrap()
            .inventoried
            .insert(LEGACY_PIN.into());
        assert!(
            select_retirement(request, Path::new("."))
                .unwrap_err()
                .starts_with("invalid protected rule build input binding")
        );
    }

    fn select(inputs: &[&str], paths: &[&str]) -> Result<Vec<String>, String> {
        RuleBuildInputs {
            inputs: inputs.iter().map(|path| (*path).to_owned()).collect(),
            paths: paths.iter().map(|path| (*path).to_owned()).collect(),
            retirement: None,
        }
        .select(Path::new("."))
    }

    #[test]
    fn uses_the_declared_order_and_the_exact_snapshot() {
        assert_eq!(
            select(&["A", "b"], &[MANIFEST, "A", "b", "c"]),
            Ok(vec!["A".into(), "b".into(), MANIFEST.into()])
        );
        assert_eq!(select(&[MANIFEST], &[MANIFEST]), Ok(vec![MANIFEST.into()]));
        assert_eq!(select(&[], &[MANIFEST]), Ok(vec![MANIFEST.into()]));
        assert_eq!(
            select(&["A", "b", "c"], &[MANIFEST, "a"]),
            Err(format!(
                "registered rule build input is absent: A (registration {MANIFEST})"
            ))
        );
        assert_eq!(
            select(&["A", "b", "c"], &[MANIFEST, "A", "c"]),
            Err(format!(
                "registered rule build input is absent: b (registration {MANIFEST})"
            ))
        );
        assert_eq!(
            select(&["A"], &[]),
            Err(format!(
                "missing engineering project registration: {MANIFEST}"
            ))
        );
    }
}
