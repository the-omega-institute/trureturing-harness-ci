use crate::policy;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

const REG: &str = "tools/lean-inspector-reg";
const HOST: &str = "tools/lean-inspector";
const INTERFACE: &str = "tools/lean-inspector-interface";
const OMEGA: &str = "omegamath";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    workspace: String,
    root: Option<String>,
    manifest: Option<String>,
    lakefile: bool,
}

fn invalid(e: impl std::fmt::Display) -> String {
    format!("REG-MANIFEST-INVALID: {e}")
}

pub fn check(input: impl std::io::Read) -> Result<(), String> {
    validate(serde_json::from_reader(input).map_err(invalid)?)
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(format!("{key} must be a nonempty string")))
}

fn nullable<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match v.get(key) {
        None => Err(invalid(format!("missing {key}"))),
        Some(Value::Null) => Ok(None),
        _ => text(v, key).map(Some),
    }
}

fn packages(v: &Value) -> Result<&[Value], String> {
    let items = v["packages"]
        .as_array()
        .ok_or_else(|| invalid("packages must be an array"))?;
    for entry in items {
        if !matches!(text(entry, "type")?, "git" | "path") {
            return Err(invalid("unknown package type"));
        }
    }
    Ok(items)
}

fn root_omega(root: &Value, items: &[Value]) -> Result<bool, String> {
    let mut entries = Vec::new();
    for v in items {
        if text(v, "name")? == OMEGA {
            entries.push(v)
        }
    }
    let Some(v) = entries.first() else {
        return Ok(false);
    };
    // Keep the original short-circuit order when several fields are malformed.
    let directory = entries.len() == 1 && text(root, "packagesDir")? == ".lake/packages";
    let git = directory && v["type"] == "git";
    let no_subdir = git && nullable(v, "subDir")?.is_none();
    let oid = if no_subdir { text(v, "rev")? } else { "" };
    let resolved = policy::inspector_revision(oid.as_bytes());
    if !policy::inspector_omega(
        entries.len(),
        directory,
        git,
        no_subdir,
        resolved,
        resolved && nullable(v, "inputRev")?.is_some_and(|s| !s.trim().is_empty()),
    ) {
        return Err(invalid(
            "root omegamath requires one release-tagged Git pin with a resolved OID in .lake/packages",
        ));
    }
    Ok(true)
}

type GitPins<'a> = BTreeMap<[Option<&'a str>; 7], usize>;
fn pins(items: &[Value], skip_omega: bool) -> Result<GitPins<'_>, String> {
    let mut counts = BTreeMap::new();
    for v in items {
        if v["type"] != "git" || (skip_omega && v["name"] == OMEGA) {
            continue;
        }
        let key = [
            Some(text(v, "name")?),
            Some(text(v, "url")?),
            Some(text(v, "rev")?),
            nullable(v, "inputRev")?,
            nullable(v, "subDir")?,
            Some(text(v, "configFile")?),
            nullable(v, "manifestFile")?,
        ];
        *counts.entry(key).or_default() += 1;
    }
    Ok(counts)
}

fn validate(request: Request) -> Result<(), String> {
    let workspace = request.workspace.as_str();
    let project = ("trureturing", "../..", "lakefile.toml", false);
    let interface = (
        "leanInspectorInterface",
        "../lean-inspector-interface",
        "lakefile.toml",
        false,
    );
    let required: &[_] = match workspace {
        REG => &[
            ("reg", "../../Reg", "lakefile.toml", false),
            ("leanInspector", "../lean-inspector", "lakefile.lean", false),
            (project.0, project.1, project.2, true),
            (interface.0, interface.1, interface.2, true),
        ],
        HOST => &[project, interface],
        INTERFACE => &[project],
        _ => return Err(invalid("unknown inspector workspace")),
    };
    let missing = || {
        format!("REG-MANIFEST-MISSING: {workspace} requires its lakefile and lake-manifest.json")
    };
    if workspace == REG && request.manifest.is_none() {
        return Err(missing());
    }
    let Some(root) = request.root else {
        return if workspace == REG {
            Err(invalid("missing root lake-manifest.json"))
        } else {
            Ok(())
        };
    };
    let root: Value = serde_json::from_str(&root).map_err(invalid)?;
    let current = packages(&root)?;
    let omega = root_omega(&root, current)?;
    if !policy::inspector_enabled(workspace == REG, omega) {
        return Ok(());
    }
    let host = request.manifest.ok_or_else(missing)?;
    if !request.lakefile {
        return Err(invalid(format!("{workspace} requires its lakefile")));
    }
    let host: Value = serde_json::from_str(&host).map_err(invalid)?;
    if text(&host, "packagesDir")? != "../../.lake/packages" {
        return Err("REG-MANIFEST-PACKAGES-DIR: expected ../../.lake/packages".into());
    }
    let items = packages(&host)?;
    let expected = pins(current, omega)?;
    let actual = pins(items, false)?;
    let same = expected
        .iter()
        .map(|(key, count)| actual.get(key) == Some(count))
        .collect::<Vec<_>>();
    if !policy::inspector_git_agrees(expected.len(), actual.len(), &same) {
        return Err(
            "REG-MANIFEST-GIT-AGREEMENT: git package multisets differ from lake-manifest.json"
                .into(),
        );
    }
    if !items
        .iter()
        .all(|v| policy::inspector_inheritance(v["type"] == "git", v["inherited"] == true))
    {
        return Err("REG-MANIFEST-INHERITED: every Reg git package must be inherited".into());
    }
    let paths = items
        .iter()
        .filter(|v| v["type"] == "path")
        .collect::<Vec<_>>();
    let mut counts = Vec::new();
    if paths.len() == required.len() {
        for &(name, dir, config, inherited) in required {
            let mut count = 0;
            for item in &paths {
                if text(item, "name")? == name
                    && text(item, "dir")? == dir
                    && text(item, "configFile")? == config
                    && text(item, "manifestFile")? == "lake-manifest.json"
                    && item["inherited"] == inherited
                {
                    count += 1
                }
            }
            counts.push(count);
            if count != 1 {
                break;
            }
        }
    }
    if counts.len() != required.len() || !policy::inspector_paths(paths.len(), &counts) {
        return Err(
            "REG-MANIFEST-PATH-AGREEMENT: path requires differ from package ownership".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(workspace: &str, root: Value, manifest: Value) -> Result<(), String> {
        let wire = json!({"workspace":workspace,"root":root.to_string(),
            "manifest":(!manifest.is_null()).then(||manifest.to_string()),"lakefile":true});
        check(wire.to_string().as_bytes())
    }

    fn root() -> Value {
        json!({"packagesDir":".lake/packages","packages":[{"name":"omegamath","type":"git",
            "rev":"0123456789abcdef0123456789abcdef01234567","inputRev":"tag","subDir":null}]})
    }

    fn package() -> Value {
        json!({"type":"git","name":"dep","url":"repo","rev":"abc","inputRev":null,"subDir":null,
            "manifestFile":null,"configFile":"lakefile.lean","inherited":true})
    }

    fn inspector() -> Value {
        json!({"packagesDir":"../../.lake/packages","packages":[
            {"type":"path","name":"trureturing","dir":"../..","configFile":"lakefile.toml",
             "manifestFile":"lake-manifest.json","inherited":false}]})
    }

    const GIT_ERROR: &str =
        "REG-MANIFEST-GIT-AGREEMENT: git package multisets differ from lake-manifest.json";
    const PATH_ERROR: &str =
        "REG-MANIFEST-PATH-AGREEMENT: path requires differ from package ownership";

    fn mathlib() -> Value {
        json!({
            "type": "git", "name": "mathlib", "url": "https://example.test/mathlib",
            "rev": "a".repeat(40), "inputRev": "v4.33.0", "subDir": null,
            "configFile": "lakefile.lean", "manifestFile": "lake-manifest.json", "inherited": true
        })
    }

    fn omega_root(revision: &str, tag: &str) -> Value {
        json!({"packagesDir": ".lake/packages", "packages": [mathlib(), {
            "type": "git", "scope": "the-omega-institute", "name": "omegamath",
            "url": "https://example.test/omegamath", "rev": revision.repeat(40),
            "inputRev": tag, "subDir": null, "configFile": "lakefile.toml",
            "manifestFile": "lake-manifest.json", "inherited": false
        }]})
    }

    fn shipped_manifests() -> [(&'static str, Value); 3] {
        let path = |name: &str, dir: &str, config: &str, inherited: bool| {
            json!({"type": "path", "name": name, "dir": dir, "configFile": config,
                "manifestFile": "lake-manifest.json", "inherited": inherited})
        };
        let reg = json!({
            "version": "1.2.0", "name": "regInspector", "packagesDir": "../../.lake/packages",
            "packages": [
                path("reg", "../../Reg", "lakefile.toml", false),
                path("trureturing", "../..", "lakefile.toml", true),
                path("leanInspectorInterface", "../lean-inspector-interface", "lakefile.toml", true),
                mathlib(),
                path("leanInspector", "../lean-inspector", "lakefile.lean", false)
            ]
        });
        let mut host = reg.clone();
        let packages = host["packages"].as_array_mut().unwrap();
        packages.remove(4);
        packages.remove(0);
        packages[0]["inherited"] = false.into();
        packages[1]["inherited"] = false.into();
        let mut interface = host.clone();
        interface["packages"].as_array_mut().unwrap().remove(1);
        [
            ("tools/lean-inspector-reg", reg),
            ("tools/lean-inspector", host),
            ("tools/lean-inspector-interface", interface),
        ]
    }

    #[test]
    fn downstream_reg_inspector_requires_its_manifest_pin_owner_and_path_without_omega() {
        let [(workspace, manifest), ..] = shipped_manifests();
        let root = json!({"packages": [mathlib()]});
        let submit = |input| run(workspace, root.clone(), input);
        assert_eq!(submit(manifest.clone()), Ok(()));
        for (mutation, error) in [
            (
                "missing",
                "REG-MANIFEST-MISSING: tools/lean-inspector-reg requires its lakefile and lake-manifest.json",
            ),
            ("pin", GIT_ERROR),
            ("owner", PATH_ERROR),
            ("path", PATH_ERROR),
        ] {
            let mut changed = manifest.clone();
            match mutation {
                "missing" => changed = Value::Null,
                "pin" => changed["packages"][3]["rev"] = "b".repeat(40).into(),
                "owner" => changed["packages"][0]["inherited"] = true.into(),
                "path" => changed["packages"][0]["dir"] = "../other".into(),
                _ => unreachable!(),
            }
            assert_eq!(submit(changed).unwrap_err(), error, "{mutation}");
            assert_eq!(submit(manifest.clone()), Ok(()), "{mutation}");
        }
    }

    #[test]
    fn advancing_the_consumer_omega_pin_leaves_all_shipped_manifests_unchanged() {
        let manifests = shipped_manifests();
        for root in [omega_root("b", "v1.1.0"), omega_root("c", "v1.2.0")] {
            for (workspace, manifest) in &manifests {
                let submit = |input| run(workspace, root.clone(), input);
                assert_eq!(submit(manifest.clone()), Ok(()), "{workspace}");
                for inherited in [false, true] {
                    let mut pin = root["packages"][1].clone();
                    pin["inherited"] = inherited.into();
                    let mut locked = manifest.clone();
                    locked["packages"].as_array_mut().unwrap().push(pin);
                    assert_eq!(submit(locked).unwrap_err(), GIT_ERROR, "{workspace}");
                    assert_eq!(submit(manifest.clone()), Ok(()), "{workspace}");
                }
            }
        }
    }

    #[test]
    fn inspector_inputs_and_package_failures_keep_the_first_error_and_recover() {
        let root = omega_root("b", "v1.1.0").to_string();
        let invalid_pin = omega_root("B", "v1.1.0").to_string();
        for (workspace, manifest) in shipped_manifests() {
            let submit = |root: Option<&str>, manifest: Option<&str>, lakefile: bool| {
                let input = json!({"workspace": workspace, "root": root,
                    "manifest": manifest, "lakefile": lakefile});
                check(input.to_string().as_bytes())
            };
            let missing = format!(
                "REG-MANIFEST-MISSING: {workspace} requires its lakefile and lake-manifest.json"
            );
            let first = if workspace == REG {
                missing.as_str()
            } else {
                "REG-MANIFEST-INVALID: packages must be an array"
            };
            assert_eq!(
                submit(Some("{}"), None, false).unwrap_err(),
                first,
                "{workspace}"
            );
            let no_root = submit(None, Some("{"), false);
            if workspace == REG {
                assert_eq!(
                    no_root.unwrap_err(),
                    "REG-MANIFEST-INVALID: missing root lake-manifest.json"
                );
            } else {
                assert_eq!(no_root, Ok(()), "{workspace}");
            }
            assert_eq!(
                submit(Some(&invalid_pin), Some("{"), false).unwrap_err(),
                "REG-MANIFEST-INVALID: root omegamath requires one release-tagged Git pin with a resolved OID in .lake/packages"
            );
            assert_eq!(submit(Some(&root), None, false).unwrap_err(), missing);
            assert_eq!(
                submit(Some(&root), Some("{"), false).unwrap_err(),
                format!("REG-MANIFEST-INVALID: {workspace} requires its lakefile")
            );

            let check_host = |value: &Value| submit(Some(&root), Some(&value.to_string()), true);
            let mut changed = manifest.clone();
            changed["packages"][0]["inherited"] = true.into();
            assert_eq!(check_host(&changed).unwrap_err(), PATH_ERROR, "{workspace}");
            let git = changed["packages"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|p| p["type"] == "git")
                .unwrap();
            git["inherited"] = false.into();
            assert_eq!(
                check_host(&changed).unwrap_err(),
                "REG-MANIFEST-INHERITED: every Reg git package must be inherited",
                "{workspace}"
            );
            changed["packages"].as_array_mut().unwrap().push(mathlib());
            assert_eq!(check_host(&changed).unwrap_err(), GIT_ERROR, "{workspace}");
            changed["packagesDir"] = "../.lake/packages".into();
            assert_eq!(
                check_host(&changed).unwrap_err(),
                "REG-MANIFEST-PACKAGES-DIR: expected ../../.lake/packages",
                "{workspace}"
            );
            assert_eq!(check_host(&manifest), Ok(()), "{workspace}");
        }
    }

    #[test]
    fn reg_owns_a_manifest_even_without_omega() {
        let empty = json!({"packages":[]});
        for workspace in [HOST, INTERFACE] {
            assert!(run(workspace, empty.clone(), Value::Null).is_ok());
            assert!(
                run(workspace, root(), Value::Null)
                    .unwrap_err()
                    .starts_with("REG-MANIFEST-MISSING")
            );
        }
        assert!(
            run(REG, empty, Value::Null)
                .unwrap_err()
                .starts_with("REG-MANIFEST-MISSING")
        );
        assert!(run("unknown", root(), inspector()).is_err());
    }

    #[test]
    fn git_count_precedes_inheritance_and_distinguishes_nullable_keys() {
        let mut root = root();
        let mut inspector = inspector();
        for _ in 0..2 {
            root["packages"].as_array_mut().unwrap().push(package());
            inspector["packages"]
                .as_array_mut()
                .unwrap()
                .push(package());
        }
        assert!(run(INTERFACE, root.clone(), inspector.clone()).is_ok());
        inspector["packages"][1]["inherited"] = false.into();
        assert!(
            run(INTERFACE, root.clone(), inspector.clone())
                .unwrap_err()
                .starts_with("REG-MANIFEST-INHERITED")
        );
        inspector["packages"][2]["manifestFile"] = "other.json".into();
        assert!(
            run(INTERFACE, root.clone(), inspector.clone())
                .unwrap_err()
                .starts_with("REG-MANIFEST-GIT-AGREEMENT")
        );
        inspector["packages"].as_array_mut().unwrap().pop();
        assert!(
            run(INTERFACE, root, inspector)
                .unwrap_err()
                .starts_with("REG-MANIFEST-GIT-AGREEMENT")
        );
    }

    #[test]
    fn each_expected_path_has_exactly_one_owner() {
        let mut host = inspector();
        assert!(run(INTERFACE, root(), host.clone()).is_ok());
        let duplicate = host["packages"][0].clone();
        host["packages"].as_array_mut().unwrap().push(duplicate);
        for workspace in [HOST, INTERFACE] {
            assert!(
                run(workspace, root(), host.clone())
                    .unwrap_err()
                    .starts_with("REG-MANIFEST-PATH-AGREEMENT")
            );
        }
    }

    #[test]
    fn resolved_revision_and_release_hex_keep_distinct_alphabets() {
        for byte in 0..=u8::MAX {
            for length in [39, 40, 41, 63, 64, 65] {
                let mut id = vec![b'0'; length];
                id[length - 1] = byte;
                let hex = byte.is_ascii_hexdigit();
                let lower = hex && !byte.is_ascii_uppercase();
                assert_eq!(policy::inspector_revision(&id), length == 40 && lower);
                assert_eq!(policy::release_hex(&id, false), length == 40 && hex);
                assert_eq!(policy::release_hex(&id, true), length == 64 && lower);
            }
        }
    }

    #[test]
    fn invalid_revision_precedes_missing_input_revision() {
        let mut manifest = root();
        manifest["packages"][0]
            .as_object_mut()
            .unwrap()
            .remove("inputRev");
        manifest["packages"][0]["rev"] = "A".repeat(40).into();
        assert!(
            run(INTERFACE, manifest.clone(), inspector())
                .unwrap_err()
                .starts_with("REG-MANIFEST-INVALID: root omegamath requires one")
        );
        manifest["packages"][0]["rev"] = "a".repeat(40).into();
        assert_eq!(
            run(INTERFACE, manifest, inspector()).unwrap_err(),
            "REG-MANIFEST-INVALID: missing inputRev"
        );
    }

    #[test]
    fn only_git_requires_boolean_true_before_path_agreement() {
        let mut root = root();
        let mut host = inspector();
        root["packages"].as_array_mut().unwrap().push(package());
        host["packages"].as_array_mut().unwrap().push(package());
        assert!(run(INTERFACE, root.clone(), host.clone()).is_ok());
        host["packages"][0]["dir"] = "wrong".into();
        host["packages"][1]
            .as_object_mut()
            .unwrap()
            .remove("inherited");
        for value in [
            None,
            Some(json!(null)),
            Some(json!("true")),
            Some(json!(false)),
        ] {
            if let Some(value) = value {
                host["packages"][1]["inherited"] = value;
            }
            assert_eq!(
                run(INTERFACE, root.clone(), host.clone()).unwrap_err(),
                "REG-MANIFEST-INHERITED: every Reg git package must be inherited"
            );
        }
    }

    #[test]
    fn duplicate_omega_precedes_access_to_missing_fields() {
        let entry = json!({"name":"omegamath","type":"git"});
        let error = run(HOST, json!({"packages":[entry,entry]}), Value::Null).unwrap_err();
        assert!(error.starts_with("REG-MANIFEST-INVALID: root omegamath requires one"));
    }
}
