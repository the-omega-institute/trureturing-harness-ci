use super::{HOSTS, Path, ROOT, Result, Runner, lakefile, process, reports};
use crate::report_sources::sha256_hex;
use std::collections::HashMap;

mod profile;
const TOOL: &str = "http:trureturing-compiled-judge-runtime";

pub(super) fn read(profile: &str, run: &mut Runner<'_>) -> Result<HashMap<String, String>> {
    let (version, expected) = profile::pin(profile)?;
    let location = run(
        "mise",
        &["--no-config", "where", &format!("{TOOL}@{version}")],
        &[],
    )?;
    if location.code != 0 {
        return Err(String::from_utf8_lossy(&location.error).trim().into());
    }
    let path = String::from_utf8_lossy(&location.data);
    let dir = Path::new(path.trim_end_matches(['\r', '\n']));
    if !dir.is_absolute() {
        return Err("mise returned an invalid installation directory".into());
    }
    if path.contains('\0') {
        return Err("Null character in path. (Parameter 'path')".into());
    }
    let mut paths: Vec<_> = HOSTS
        .iter()
        .flat_map(|w| [format!("{w}/{ROOT}"), lakefile(w)])
        .collect();
    paths.sort();
    let mut records = String::new();
    let mut manifests = HashMap::new();
    for path in paths {
        let content = reports::read_shared(&dir.join(&path))?;
        records.push_str(&format!("{path}\0{}\n", sha256_hex(&content)));
        if path.ends_with("/lake-manifest.json") {
            manifests.insert(path, process::strict(&content)?.to_owned());
        }
    }
    if format!("sha256:{}", sha256_hex(records.as_bytes())) != expected {
        return Err("installed inspector inputs differ from inspector_inputs_sha256".into());
    }
    Ok(manifests)
}

#[cfg(test)]
mod tests {
    use super::super::{LAKE, PROFILE, REG, ROOT, Snapshot, evaluate, git};
    use super::{Path, process, sha256_hex};
    use crate::source_entry::{
        Output,
        scoped::{CheckedScope, closure::tests::scope},
        snapshot::Entry,
    };
    use serde_json::{Value, json};
    use std::fs;

    const MAIN: &str = "tools/lean-inspector/lake-manifest.json";
    const MAIN_LAKE: &str = "tools/lean-inspector/lakefile.lean";
    const INTERFACE: &str = "tools/lean-inspector-interface/lake-manifest.json";
    const MISSING: &str =
        "REG-MANIFEST-MISSING: tools/lean-inspector requires its lakefile and lake-manifest.json";
    const INVALID: &str = "REG-MANIFEST-INVALID: cannot read the released inspector inputs: ";

    fn put(s: &mut Snapshot, path: &str, text: &str) {
        s.files.insert(
            path.into(),
            Entry {
                body: Some(text.as_bytes().into()),
                identity: None,
                mode: "100644",
            },
        );
    }

    // Reg inherits both Git pins. The three Inspector manifests omit consumer-owned Omega.
    fn fixture(omega: bool) -> CheckedScope {
        let mut scope = scope(&[]);
        let s = &mut scope.inputs.current;
        let math = json!({
            "type":"git", "name":"mathlib", "url":"https://example.test/mathlib",
            "rev":"a".repeat(40), "inputRev":"v4.33.0", "subDir":null,
            "configFile":"lakefile.lean", "manifestFile":ROOT, "inherited":true
        });
        let path = |name: &str, dir: &str, config: &str, inherited: bool| {
            json!({"type":"path", "name":name, "dir":dir, "configFile":config,
                   "manifestFile":ROOT, "inherited":inherited})
        };
        let mut root = json!({"packages":[math]});
        let mut reg = json!({
            "name":"reg", "version":"1.1.0", "packagesDir":"../.lake/packages",
            "packages":[
                path("trureturing", "..", "lakefile.toml", false),
                path("leanInspectorInterface", "../tools/lean-inspector-interface",
                     "lakefile.toml", false),
                math
            ]
        });
        let host = |packages: Value| {
            json!({"name":"regInspector", "version":"1.2.0",
                   "packagesDir":"../../.lake/packages", "packages":packages})
            .to_string()
        };
        let owner = |inherited| path("trureturing", "../..", "lakefile.toml", inherited);
        let interface = |inherited| {
            path(
                "leanInspectorInterface",
                "../lean-inspector-interface",
                "lakefile.toml",
                inherited,
            )
        };
        let downstream = host(json!([
            path("reg", "../../Reg", "lakefile.toml", false),
            owner(true),
            interface(true),
            math,
            path("leanInspector", "../lean-inspector", "lakefile.lean", false)
        ]));
        put(
            s,
            "tools/lean-inspector-reg/lake-manifest.json",
            &downstream,
        );
        put(
            s,
            "tools/lean-inspector-reg/lakefile.toml",
            "name = \"regInspector\"\n",
        );
        if omega {
            let mut pin = json!({
                "type":"git", "scope":"the-omega-institute", "name":"omegamath",
                "url":"https://example.test/omegamath", "rev":"b".repeat(40), "inputRev":"v1.1.0",
                "subDir":null, "configFile":"lakefile.toml", "manifestFile":ROOT, "inherited":false
            });
            root["packagesDir"] = json!(".lake/packages");
            root["packages"].as_array_mut().unwrap().push(pin.clone());
            pin["inherited"] = json!(true);
            reg["packages"].as_array_mut().unwrap().push(pin);
            put(
                s,
                MAIN,
                &host(json!([owner(false), interface(false), math])),
            );
            put(s, MAIN_LAKE, "");
            put(s, INTERFACE, &host(json!([owner(false), math])));
            put(s, "tools/lean-inspector-interface/lakefile.toml", "");
        }
        put(s, ROOT, &root.to_string());
        put(s, REG, &reg.to_string());
        put(s, LAKE, "name = \"reg\"\n");
        scope
    }

    // Mock process dispatch, passing the actual request bytes to the Rust Inspector.
    fn check(current: &Snapshot, install: Option<&Path>, expected: &[(&str, &str)]) {
        let admission = "/mock/trureturing-admission";
        let mut lookup = install;
        let mut workspaces = [
            "tools/lean-inspector-reg",
            "tools/lean-inspector",
            "tools/lean-inspector-interface",
        ]
        .into_iter();
        let rows = evaluate(
            current,
            Path::new(admission),
            || panic!("no Reg component pin"),
            |program, args, wire| {
                if program == "mise" {
                    let dir = lookup.take().expect("unexpected installation lookup");
                    assert_eq!(
                        args,
                        [
                            "--no-config",
                            "where",
                            "http:trureturing-compiled-judge-runtime@1.2.3"
                        ]
                    );
                    assert!(wire.is_empty());
                    return Ok(process::Output {
                        code: 0,
                        data: format!("{}\r\n", dir.display()).into_bytes(),
                        error: vec![],
                    });
                }
                assert!(lookup.is_none());
                assert_eq!(program, admission);
                assert_eq!(args, ["inspector-manifest"]);
                let workspace = workspaces.next().unwrap();
                let request: Value = serde_json::from_slice(wire).unwrap();
                assert_eq!(request["workspace"], workspace);
                assert_eq!(request["root"], current.text(ROOT).unwrap());
                let path = format!("{workspace}/{ROOT}");
                if let Some(dir) = install
                    && path == MAIN
                    && !expected.iter().any(|&(p, _)| p == PROFILE)
                {
                    let released = fs::read_to_string(dir.join(MAIN)).unwrap();
                    assert_eq!(request["manifest"], released);
                    assert_eq!(request["lakefile"], true);
                } else {
                    let lake = current.files.contains_key(&super::lakefile(workspace));
                    assert_eq!(request["manifest"], json!(current.text(&path).ok()));
                    assert_eq!(request["lakefile"], lake);
                }
                let error = crate::inspector::check(wire).err();
                Ok(process::Output {
                    code: i32::from(error.is_some()),
                    data: vec![],
                    error: error
                        .map(|e| format!("{e}\n").into_bytes())
                        .unwrap_or_default(),
                })
            },
        )
        .unwrap();
        assert!(lookup.is_none() && workspaces.next().is_none());
        assert_eq!(rows.len(), expected.len(), "{rows:?}");
        for (row, &(path, message)) in rows.iter().zip(expected) {
            assert_eq!(row.path, Some(path.encode_utf16().collect()));
            assert_eq!(
                row.message,
                Some(message.encode_utf16().collect()),
                "{path}"
            );
            assert_eq!(row.effect, None);
        }
    }

    #[test]
    fn current_inspector_uses_a_release_only_for_an_untracked_pair_without_a_tools_pin() {
        let mut s = fixture(true).inputs.current;
        put(&mut s, PROFILE, "[vars]");
        check(&s, None, &[]);
        let manifest = s.files.shift_remove(MAIN).unwrap();
        check(&s, None, &[(MAIN, MISSING)]);
        s.files.shift_remove(MAIN_LAKE).unwrap();
        let invalid =
            format!("{INVALID}expected the released tool version and inspector_inputs_sha256");
        check(&s, None, &[(PROFILE, &invalid), (MAIN, MISSING)]);
        put(&mut s, git::PIN, "{}");
        check(&s, None, &[(MAIN, MISSING)]);
        s.files.shift_remove(git::PIN).unwrap();
        s.files.insert(MAIN.into(), manifest);
        let no_lake = "REG-MANIFEST-INVALID: tools/lean-inspector requires its lakefile";
        check(&s, None, &[(MAIN, no_lake)]);
        put(&mut s, MAIN_LAKE, "");
        check(&s, None, &[]);
    }

    #[test]
    fn release_authenticates_all_six_inputs_before_filling_an_absent_workspace() {
        let mut s = fixture(true).inputs.current;
        let dir = tempfile::tempdir().unwrap();
        let mut records = String::new();
        for path in [
            INTERFACE,
            "tools/lean-inspector-interface/lakefile.toml",
            "tools/lean-inspector-reg/lake-manifest.json",
            "tools/lean-inspector-reg/lakefile.toml",
            MAIN,
            MAIN_LAKE,
        ] {
            let dest = dir.path().join(path);
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            let mut bytes = s.files[path].bytes().to_vec();
            // Distinguish released JSON from local bytes for the same workspace.
            if path.ends_with(".json") {
                bytes.push(b'\n');
            }
            fs::write(dest, &bytes).unwrap();
            records.push_str(&format!("{path}\0{}\n", sha256_hex(&bytes)));
        }
        let profile = format!(
            "[tools.\"http:trureturing-compiled-judge-runtime\"]\nversion = \"1.2.3\"\n\
             [vars]\ninspector_inputs_sha256 = \"sha256:{}\"\n",
            sha256_hex(records.as_bytes())
        );
        put(&mut s, PROFILE, &profile);
        s.files.shift_remove(MAIN).unwrap();
        check(&s, None, &[(MAIN, MISSING)]);
        s.files.shift_remove(MAIN_LAKE).unwrap();
        let install = Some(dir.path());
        check(&s, install, &[]);

        // A successful lookup for MAIN cannot fill a partially tracked interface.
        let local = s.files.shift_remove(INTERFACE).unwrap();
        let missing_interface = concat!(
            "REG-MANIFEST-MISSING: tools/lean-inspector-interface ",
            "requires its lakefile and lake-manifest.json"
        );
        check(&s, install, &[(INTERFACE, missing_interface)]);
        s.files.insert(INTERFACE.into(), local);

        // The locally supplied interface still contributes to the release digest.
        let other = dir
            .path()
            .join("tools/lean-inspector-interface/lakefile.toml");
        fs::write(&other, b"x").unwrap();
        let mismatch =
            format!("{INVALID}installed inspector inputs differ from inspector_inputs_sha256");
        check(&s, install, &[(PROFILE, &mismatch), (MAIN, MISSING)]);
        fs::write(&other, b"").unwrap();
        check(&s, install, &[]);
    }

    #[test]
    fn missing_both_reg_files_blocks_current_and_restoring_them_clears_the_finding() {
        let mut s = fixture(false).inputs.current;
        let lake = s.files.shift_remove(LAKE).unwrap();
        let reg = s.files.shift_remove(REG).unwrap();
        let missing = "REG-MANIFEST-MISSING: Reg requires its lakefile and lake-manifest.json";
        check(&s, None, &[(REG, missing)]);
        s.files.insert(REG.into(), reg);
        s.files.insert(LAKE.into(), lake);
        check(&s, None, &[]);
    }

    #[test]
    fn current_reg_pin_disagreement_and_repair_are_independent_of_the_change_scope() {
        let mismatch =
            "REG-MANIFEST-GIT-AGREEMENT: git package multisets differ from lake-manifest.json";
        for changed in [
            "notes/unrelated.txt",
            REG,
            "tools/StrataLint.Engine/Rules/RepositoryRules.RegManifest.cs",
        ] {
            let mut scope = fixture(false);
            let valid = scope.inputs.current.text(REG).unwrap().to_owned();
            let mut bad: Value = serde_json::from_str(&valid).unwrap();
            bad["packages"][2]["rev"] = json!("b".repeat(40));
            let invalid = bad.to_string();
            scope.inputs.paths.push(changed.into());
            let mut base = fixture(false).inputs.current;
            if changed != REG {
                put(&mut base, REG, &invalid);
            }
            scope.inputs.baseline = Some(base);
            put(&mut scope.inputs.current, REG, &invalid);
            let verify = |scope: &CheckedScope, expected: &[(&str, &str)]| {
                let mut visited = false;
                let out = scope.run_verified(
                    Path::new("/mock/managed"),
                    |request| {
                        assert_eq!(request.changes(), [changed]);
                        Ok(())
                    },
                    |()| {
                        check(&scope.inputs.current, None, expected);
                        visited = true;
                        Output::default()
                    },
                    |_| panic!("unexpected delta pass"),
                );
                assert!(visited && out.exit == 0, "{changed}: {}", out.stderr);
            };
            verify(&scope, &[(REG, mismatch)]);
            put(scope.inputs.baseline.as_mut().unwrap(), REG, &invalid);
            put(&mut scope.inputs.current, REG, &valid);
            verify(&scope, &[]);
        }
    }
}
