use super::*;
use crate::{report_sources::sha256_hex, source_entry::snapshot::Entry};
use serde_json::{Value, json};
use std::fs;

fn put(snapshot: &mut Snapshot, path: &str, bytes: &[u8]) {
    snapshot.files.insert(
        path.into(),
        Entry {
            body: Some(bytes.into()),
            mode: "100644",
            identity: None,
        },
    );
}

fn answer(code: i32, out: &[u8], error: &[u8]) -> process::Output<Vec<u8>> {
    process::Output {
        code,
        data: out.into(),
        error: error.into(),
    }
}

fn row(f: &Finding) -> (String, String) {
    assert_eq!(f.effect, None);
    (
        String::from_utf16(f.path.as_ref().unwrap()).unwrap(),
        String::from_utf16(f.message.as_ref().unwrap()).unwrap(),
    )
}

fn own() -> Value {
    json!({"packagesDir":"../.lake/packages","packages":[
        {"type":"path","name":"trureturing","dir":"..","configFile":"lakefile.toml","manifestFile":ROOT,"inherited":false},
        {"type":"path","name":"leanInspectorInterface","dir":"../tools/lean-inspector-interface","configFile":"lakefile.toml","manifestFile":ROOT,"inherited":false}
    ]})
}

const REG_HOST: &str = "tools/lean-inspector-reg/lake-manifest.json";
const PATH_AGREEMENT: &str =
    "REG-MANIFEST-PATH-AGREEMENT: path requires differ from package ownership";
const REG_MISSING: &str = "REG-MANIFEST-MISSING: Reg requires its lakefile and lake-manifest.json";

fn local_reg_snapshot() -> Snapshot {
    let git = json!({
        "type":"git", "name":"mathlib", "url":"https://example.test/mathlib",
        "rev":"a".repeat(40), "inputRev":"v4.33.0", "subDir":null,
        "configFile":"lakefile.lean", "manifestFile":ROOT, "inherited":true
    });
    let root = json!({"packages":[git]});
    let mut reg = own();
    reg["version"] = json!("1.1.0");
    reg["name"] = json!("reg");
    reg["packages"].as_array_mut().unwrap().push(git);
    let mut host = reg.clone();
    host["version"] = json!("1.2.0");
    host["name"] = json!("regInspector");
    host["packagesDir"] = json!("../../.lake/packages");
    let packages = host["packages"].as_array_mut().unwrap();
    for (i, dir) in ["../..", "../lean-inspector-interface"]
        .into_iter()
        .enumerate()
    {
        packages[i]["dir"] = json!(dir);
        packages[i]["inherited"] = json!(true);
    }
    packages.insert(
        0,
        json!({"type":"path","name":"reg","dir":"../../Reg",
            "configFile":"lakefile.toml","manifestFile":ROOT,"inherited":false}),
    );
    packages.push(
        json!({"type":"path","name":"leanInspector","dir":"../lean-inspector",
        "configFile":"lakefile.lean","manifestFile":ROOT,"inherited":false}),
    );
    let mut s = Snapshot::default();
    put(&mut s, ROOT, root.to_string().as_bytes());
    put(&mut s, REG, format!("{reg}\n").as_bytes());
    put(&mut s, LAKE, b"name = \"reg\"\n");
    put(&mut s, REG_HOST, format!("{host}\n").as_bytes());
    put(
        &mut s,
        "tools/lean-inspector-reg/lakefile.toml",
        b"name = \"regInspector\"\n",
    );
    s
}

fn check_local_reg(s: &Snapshot, case: &str, error: Option<&str>) {
    let mut hosts = [
        ("tools/lean-inspector-reg", Some(s.text(REG_HOST).unwrap())),
        ("tools/lean-inspector", None),
        ("tools/lean-inspector-interface", None),
    ]
    .into_iter();
    let rows = evaluate(
        s,
        Path::new("/host"),
        || panic!("local Reg must not invoke the installed verifier"),
        |cmd, args, wire| {
            assert_eq!(cmd, "/host");
            assert_eq!(args, ["inspector-manifest"]);
            let (workspace, manifest) = hosts.next().unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(wire).unwrap(),
                json!({"workspace":workspace,"root":s.text(ROOT).unwrap(),
                    "manifest":manifest,"lakefile":manifest.is_some()}),
                "{case}"
            );
            Ok(match crate::inspector::check(wire) {
                Ok(()) => answer(0, b"", b""),
                Err(e) => answer(1, b"", format!("{e}\n").as_bytes()),
            })
        },
    )
    .unwrap();
    assert!(hosts.next().is_none(), "{case}");
    let expected = error.map(|message| (REG.to_owned(), message.to_owned()));
    assert_eq!(
        rows.iter().map(row).collect::<Vec<_>>(),
        expected.as_slice(),
        "{case}"
    );
}

#[test]
fn local_reg_distinguishes_missing_pair_from_missing_lakefile() {
    let mut s = local_reg_snapshot();
    let reg = s.files.shift_remove(REG).unwrap();
    let lake = s.files.shift_remove(LAKE).unwrap();
    check_local_reg(&s, "both missing", Some(REG_MISSING));
    put(&mut s, REG, reg.bytes());
    check_local_reg(
        &s,
        "missing lakefile",
        Some("REG-MANIFEST-INVALID: Reg requires its lakefile"),
    );
    put(&mut s, LAKE, lake.bytes());
    check_local_reg(&s, "restored", None);
}

#[test]
fn invalid_manifest_utf8_stops_snapshot_decode_before_local_reg() {
    let mut s = local_reg_snapshot();
    for path in [ROOT, REG] {
        let mut bytes = s.files[path].bytes().to_vec();
        bytes.push(0xff);
        put(&mut s, path, &bytes);
        assert_eq!(
            s.decode().unwrap_err(),
            format!("Repository file must be strict UTF-8: {path}.")
        );
        bytes.pop();
        put(&mut s, path, &bytes);
        s.decode().unwrap();
        check_local_reg(&s, path, None);
    }
}

#[test]
fn local_reg_reports_each_manifest_disagreement_and_recovers() {
    const GIT: &str =
        "REG-MANIFEST-GIT-AGREEMENT: git package multisets differ from lake-manifest.json";
    const MALFORMED: &str = concat!(
        "REG-MANIFEST-INVALID: Expected depth to be zero at the end of the JSON payload. ",
        "There is an open JSON object or array that should be closed. LineNumber: 0 | BytePositionInLine: 1."
    );
    let mut s = local_reg_snapshot();
    let good = s.text(REG).unwrap().to_owned();
    for (case, error) in [
        ("rev", GIT),
        ("missing", GIT),
        ("extra", GIT),
        ("duplicate", GIT),
        ("url", GIT),
        ("inputRev", GIT),
        ("subDir", GIT),
        ("configFile", GIT),
        ("manifestFile", GIT),
        (
            "packagesDir",
            "REG-MANIFEST-PACKAGES-DIR: expected ../.lake/packages",
        ),
        ("fourth-path", PATH_AGREEMENT),
        ("path-dir", PATH_AGREEMENT),
        (
            "inherited",
            "REG-MANIFEST-INHERITED: every Reg git package must be inherited",
        ),
        ("absent", REG_MISSING),
        ("malformed", MALFORMED),
    ] {
        let mut reg: Value = serde_json::from_str(&good).unwrap();
        let packages = reg["packages"].as_array_mut().unwrap();
        match case {
            "missing" => {
                packages.remove(2);
            }
            "extra" | "duplicate" => {
                let mut git = packages[2].clone();
                if case == "extra" {
                    git["name"] = json!("extra");
                }
                packages.push(git);
            }
            "packagesDir" => reg["packagesDir"] = json!(".lake/packages"),
            "fourth-path" => {
                let mut path = packages[0].clone();
                path["name"] = json!("fourth");
                packages.push(path);
            }
            "path-dir" => packages[0]["dir"] = json!("../elsewhere"),
            "inherited" => packages[2]["inherited"] = json!(false),
            "absent" | "malformed" => (),
            "rev" => packages[2]["rev"] = json!("b".repeat(40)),
            field => packages[2][field] = json!("different"),
        }
        match case {
            "absent" => {
                s.files.shift_remove(REG).unwrap();
            }
            "malformed" => put(&mut s, REG, b"{"),
            _ => put(&mut s, REG, reg.to_string().as_bytes()),
        }
        check_local_reg(&s, case, Some(error));
        put(&mut s, REG, good.as_bytes());
        check_local_reg(&s, case, None);
    }
}

#[test]
fn local_reg_accepts_both_package_orders_and_matching_nullable_git_fields() {
    for field in [None, Some("inputRev"), Some("manifestFile"), Some("subDir")] {
        let mut s = local_reg_snapshot();
        if let Some(key) = field {
            for path in [ROOT, REG, REG_HOST] {
                let mut file: Value = serde_json::from_str(s.text(path).unwrap()).unwrap();
                let packages = file["packages"].as_array_mut().unwrap();
                let git = packages.iter_mut().find(|p| p["type"] == "git").unwrap();
                git[key] = Value::Null;
                put(&mut s, path, file.to_string().as_bytes());
            }
        }
        check_local_reg(&s, field.unwrap_or("forward"), None);
        let mut reg: Value = serde_json::from_str(s.text(REG).unwrap()).unwrap();
        reg["packages"].as_array_mut().unwrap().reverse();
        put(&mut s, REG, reg.to_string().as_bytes());
        check_local_reg(&s, field.unwrap_or("reverse"), None);
    }
}

#[test]
fn local_reg_inherits_root_paths_relative_to_reg_without_replacing_its_own() {
    for (case, accepted) in [
        ("inherited", true),
        ("absent", true),
        ("direct", false),
        ("wrong-dir", false),
        ("own-name", true),
        ("duplicate", false),
    ] {
        let mut s = local_reg_snapshot();
        let name = if case == "own-name" {
            "leanInspectorInterface"
        } else {
            "rootTool"
        };
        let mut path = json!({"type":"path","scope":"","name":name,"dir":"tools/root-tool",
            "configFile":"lakefile.toml","manifestFile":ROOT,"inherited":false});
        let mut root: Value = serde_json::from_str(s.text(ROOT).unwrap()).unwrap();
        root["packages"].as_array_mut().unwrap().push(path.clone());
        put(&mut s, ROOT, root.to_string().as_bytes());
        let original = s.text(REG).unwrap().to_owned();
        if !matches!(case, "absent" | "own-name") {
            let mut reg: Value = serde_json::from_str(&original).unwrap();
            let packages = reg["packages"].as_array_mut().unwrap();
            if case != "wrong-dir" {
                path["dir"] = json!("../tools/root-tool");
            }
            path["inherited"] = json!(case != "direct");
            if case == "duplicate" {
                packages.push(path.clone());
            }
            packages.push(path);
            put(&mut s, REG, reg.to_string().as_bytes());
        }
        check_local_reg(&s, case, (!accepted).then_some(PATH_AGREEMENT));
        if !accepted {
            put(&mut s, REG, original.as_bytes());
            check_local_reg(&s, case, None);
        }
    }
}

#[test]
fn missing_and_invalid_fields_follow_reg_access_order() {
    let check = |root, reg, lake| package::validate(root, reg, lake).unwrap_err();
    assert!(check(None, None, false).starts_with("REG-MANIFEST-MISSING:"));
    assert_eq!(
        check(None, Some("{"), false),
        "REG-MANIFEST-INVALID: missing root lake-manifest.json"
    );
    assert_eq!(
        check(Some("{}"), Some("{"), false),
        "REG-MANIFEST-INVALID: packages must be an array"
    );
    let root = Some(r#"{"packages":[{"type":"git"}]}"#);
    assert_eq!(
        check(root, Some("{"), false),
        "REG-MANIFEST-INVALID: Reg requires its lakefile"
    );
    assert_eq!(
        check(root, Some(r#"{"packagesDir":"wrong"}"#), true),
        "REG-MANIFEST-PACKAGES-DIR: expected ../.lake/packages"
    );
    assert_eq!(
        check(
            root,
            Some(r#"{"packagesDir":"../.lake/packages","packages":[{}]}"#),
            true
        ),
        "REG-MANIFEST-INVALID: type must be a nonempty string"
    );
    let raw = r#"{"packages":[null],"pack\u0061ges":[],"ignored":1e500,"\ud800":true}"#;
    assert!(package::validate(Some(raw), Some(&own().to_string()), true).is_ok());
}

#[test]
fn reg_compares_all_seven_git_fields_before_inheritance_including_omega() {
    let git = json!({"type":"git","name":"omegamath","url":"url","rev":"v","inputRev":null,"subDir":null,
        "manifestFile":null,"configFile":"lakefile.lean","inherited":false});
    let root = json!({"packages":[git,git]}).to_string();
    let mut reg = own();
    let check = |reg: &Value| package::validate(Some(&root), Some(&reg.to_string()), true);
    reg["packages"].as_array_mut().unwrap().push(git.clone());
    assert!(
        check(&reg)
            .unwrap_err()
            .starts_with("REG-MANIFEST-GIT-AGREEMENT:")
    );
    reg["packages"].as_array_mut().unwrap().push(git);
    assert!(
        check(&reg)
            .unwrap_err()
            .starts_with("REG-MANIFEST-INHERITED:")
    );
    for i in [2, 3] {
        reg["packages"][i]["inherited"] = json!(true);
    }
    assert!(check(&reg).is_ok());
    reg["packages"][3]
        .as_object_mut()
        .unwrap()
        .remove("manifestFile");
    assert_eq!(
        check(&reg).unwrap_err(),
        "REG-MANIFEST-INVALID: missing manifestFile"
    );
}

#[test]
fn inherited_root_paths_are_optional_exact_and_unique() {
    let root = r#"{"packages":[{"type":"path","name":"trureturing"},{"type":"path","name":"X","dir":"./D","configFile":"x"}]}"#;
    let mut reg = own();
    let check = |r: &Value| package::validate(Some(root), Some(&r.to_string()), true);
    assert!(check(&reg).is_ok());
    let x = json!({"type":"path","name":"X","dir":".././D","configFile":"x","manifestFile":ROOT,"inherited":true});
    reg["packages"].as_array_mut().unwrap().push(x.clone());
    assert!(check(&reg).is_ok());
    reg["packages"][2]["dir"] = json!("../D");
    assert!(
        check(&reg)
            .unwrap_err()
            .starts_with("REG-MANIFEST-PATH-AGREEMENT:")
    );
    reg["packages"][2] = x.clone();
    reg["packages"].as_array_mut().unwrap().push(x);
    assert!(
        check(&reg)
            .unwrap_err()
            .starts_with("REG-MANIFEST-PATH-AGREEMENT:")
    );
}

#[test]
fn reg_and_inspector_have_different_process_contracts() {
    let tag = b" \tREG-MANIFEST-CHECK: details \r\n";
    assert_eq!(reply(true, Ok(answer(0, b"out", tag))), Ok(()));
    assert_eq!(
        reply(true, Ok(answer(2, b"", tag))).unwrap_err(),
        "REG-MANIFEST-CHECK: details"
    );
    assert_eq!(
        reply(true, Ok(answer(1, b"", b" oops "))).unwrap_err(),
        "REG-MANIFEST-INVALID: oops"
    );
    assert_eq!(
        reply(false, Ok(answer(1, b"out", tag))).unwrap_err(),
        "REG-MANIFEST-CHECK: details"
    );
    for response in [
        answer(0, b" ", b""),
        answer(0, b"", b"\n"),
        answer(2, b"", tag),
        answer(1, b"", b"oops"),
    ] {
        assert_eq!(
            reply(false, Ok(response)).unwrap_err(),
            "REG-MANIFEST-INVALID: invalid Inspector agreement result"
        );
    }
}

#[test]
fn reg_error_then_release_error_then_every_host_in_declared_order() {
    let mut s = Snapshot::default();
    for (k, v) in [
        (ROOT, "{}"),
        (LAKE, "+"),
        (REG, "text"),
        (COMPONENT, ""),
        (PROFILE, "[vars]"),
    ] {
        put(&mut s, k, v.as_bytes());
    }
    let mut calls = Vec::new();
    let rows = evaluate(
        &s,
        Path::new("/host"),
        || "reg".into(),
        |cmd, args, wire| {
            if cmd == "reg" {
                assert!(args.is_empty());
                assert_eq!(
                    wire,
                    br#"{"root_manifest":"{}","reg_manifest":"text","reg_lakefile":"\u002B"}"#
                );
                calls.push(cmd.to_owned());
                return Err("launch failed".into());
            }
            assert_eq!(cmd, "/host");
            assert_eq!(args, ["inspector-manifest"]);
            let r: Value = serde_json::from_slice(wire).unwrap();
            assert!(r["manifest"].is_null());
            calls.push(r["workspace"].as_str().unwrap().to_owned());
            Ok(answer(1, b"", b"REG-MANIFEST-HOST"))
        },
    )
    .unwrap();
    assert_eq!(calls, ["reg", HOSTS[0], HOSTS[1], HOSTS[2]]);
    assert_eq!(rows.len(), 5);
    assert_eq!(
        row(&rows[0]),
        (
            REG.into(),
            "REG-MANIFEST-INVALID: cannot run the installed Reg manifest verifier: launch failed"
                .into()
        )
    );
    assert_eq!(row(&rows[1]).0, PROFILE);
    for (w, f) in HOSTS.iter().zip(&rows[2..]) {
        assert_eq!(row(f), (format!("{w}/{ROOT}"), "REG-MANIFEST-HOST".into()));
    }
}

#[test]
fn tracked_member_or_historical_pin_suppresses_profile_text_access() {
    let mut s = Snapshot::default();
    put(&mut s, PROFILE, b"\xff");
    let check = |s: &Snapshot| {
        evaluate(
            s,
            Path::new("/host"),
            || unreachable!(),
            |cmd, _, _| {
                assert_eq!(cmd, "/host");
                Ok(answer(0, b"", b""))
            },
        )
    };
    put(&mut s, git::PIN, b"");
    assert_eq!(check(&s).unwrap().len(), 1);
    s.files.shift_remove(git::PIN);
    assert!(check(&s).unwrap_err().contains("[FF] at index 0"));
    for w in HOSTS {
        put(&mut s, &lakefile(w), b"\xff");
    }
    assert_eq!(check(&s).unwrap().len(), 1);
}

#[test]
fn release_checks_all_six_files_before_substituting_only_untracked_pairs() {
    let dir = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for w in HOSTS {
        fs::create_dir_all(dir.path().join(w)).unwrap();
        paths.push((format!("{w}/{ROOT}"), w.as_bytes()));
        paths.push((lakefile(w), b"\xff"));
    }
    paths.sort();
    let mut records = String::new();
    for (path, body) in &paths {
        fs::write(dir.path().join(path), body).unwrap();
        records.push_str(&format!("{path}\0{}\n", sha256_hex(body)));
    }
    let mut s = Snapshot::default();
    let profile = format!(
        "[tools]\n'http:trureturing-compiled-judge-runtime'={{version='1.2.3-test.4'}}\n[vars]\ninspector_inputs_sha256='old'\n[vars]\ninspector_inputs_sha256='sha256:{}'\n",
        sha256_hex(records.as_bytes())
    );
    put(&mut s, PROFILE, profile.as_bytes());
    put(&mut s, &lakefile(HOSTS[0]), b"");
    put(&mut s, &format!("{}/{ROOT}", HOSTS[1]), b"tracked");
    let check = |ok: bool| {
        let mut requests = Vec::new();
        let rows = evaluate(
            &s,
            Path::new("/host"),
            || unreachable!(),
            |cmd, args, wire| {
                if cmd == "mise" {
                    assert_eq!(
                        args,
                        [
                            "--no-config",
                            "where",
                            "http:trureturing-compiled-judge-runtime@1.2.3-test.4"
                        ]
                    );
                    assert!(wire.is_empty());
                    return Ok(answer(
                        0,
                        format!("{}\r\n", dir.path().display()).as_bytes(),
                        b"",
                    ));
                }
                let v: Value = serde_json::from_slice(wire).unwrap();
                requests.push((v["manifest"].clone(), v["lakefile"].clone()));
                Ok(answer(0, b"", b""))
            },
        )
        .unwrap();
        assert_eq!(requests[0], (Value::Null, json!(true)));
        assert_eq!(requests[1], (json!("tracked"), json!(false)));
        assert_eq!(
            requests[2],
            if ok {
                (json!(HOSTS[2]), json!(true))
            } else {
                (Value::Null, json!(false))
            }
        );
        if !ok {
            assert_eq!(row(&rows[1]).0, PROFILE);
        }
        rows
    };
    assert_eq!(check(true).len(), 1);
    let path = dir.path().join(lakefile(HOSTS[0]));
    fs::write(&path, b"changed").unwrap();
    assert!(
        row(&check(false)[1])
            .1
            .ends_with("differ from inspector_inputs_sha256")
    );
    fs::remove_file(&path).unwrap();
    assert!(row(&check(false)[1]).1.contains("Could not find file"));
    fs::write(path, b"\xff").unwrap();
    assert_eq!(check(true).len(), 1);
}

#[test]
fn profile_scalar_assignment_reopening_and_conflicting_inline_tables() {
    let pin = format!("sha256:{}", "a".repeat(64));
    let tool = "http:trureturing-compiled-judge-runtime";
    let text = format!(
        "[tools]\n'{tool}'={{version=2,version='1.2.3'}}\n[vars]\ninspector_inputs_sha256='bad'\n[vars]\ninspector_inputs_sha256='{pin}'"
    );
    let error = |profile: &str| {
        release::read(profile, &mut |cmd, args, _| {
            assert_eq!(cmd, "mise");
            assert_eq!(args, ["--no-config", "where", &format!("{tool}@1.2.3")]);
            Err("unavailable".into())
        })
        .unwrap_err()
    };
    assert_eq!(error(&text), "unavailable");
    assert_eq!(
        error(&text.replace("1.2.3", "1.2.3+4")),
        "expected the released tool version and inspector_inputs_sha256"
    );
    assert_eq!(
        error("x={a=1}\nx={a=2}"),
        "(2,3) : error : Cannot extend inline table 'x' with a non-inline table definition."
    );
    assert_eq!(
        error("[vars\n"),
        "(1,6) : error : Expected `]` but was `␤`."
    );
}

#[test]
fn first_text_error_aborts_after_prior_calls_and_the_next_snapshot_recovers() {
    let mut s = Snapshot::default();
    for k in [COMPONENT, ROOT, REG, LAKE] {
        put(&mut s, k, b"");
    }
    let path = format!("{}/{ROOT}", HOSTS[1]);
    for broken in [false, true, false] {
        put(&mut s, &path, if broken { b"x\xff" } else { b"ok" });
        let mut calls = Vec::new();
        let result = evaluate(
            &s,
            Path::new("/host"),
            || "reg".into(),
            |cmd, _, _| {
                calls.push(cmd.to_string());
                Ok(answer(0, b"", b""))
            },
        );
        if broken {
            assert_eq!(
                result.unwrap_err(),
                "Unable to translate bytes [FF] at index 1 from specified code page to Unicode."
            );
            assert_eq!(calls, ["reg", "/host"]);
        } else {
            assert!(result.unwrap().is_empty());
            assert_eq!(calls, ["reg", "/host", "/host", "/host"]);
        }
    }
}

#[test]
fn numeric_extras_keep_their_type_and_tomlyn_range() {
    let config = format!(
        "[tools]\n'http:trureturing-compiled-judge-runtime'={{version='1.2.3'}}\n[vars]\ninspector_inputs_sha256='sha256:{}'\n",
        "a".repeat(64)
    );
    let check = |p: &str| release::read(p, &mut |_, _, _| Err("where".into())).unwrap_err();
    assert_eq!(
        check(&format!(
            "{config}extras=[1e500,0xffffffffffffffff,18446744073709551615]"
        )),
        "where"
    );
    assert!(check(&format!("{config}x=18446744073709551616")).contains("Unable to parse integer"));
    assert!(
        check(&format!("{config}x=0x00000000000000000"))
            .contains("Invalid size of hexadecimal integer")
    );
    assert!(
        check(&config.replace("'1.2.3'", "1e500"))
            .starts_with("expected the released tool version")
    );
}

// Root and Reg from trureturing 6ea126d0. Inspector manifests are from the
// six-member input set of compiled-judge-runtime #164. The external Reg
// verifier is a mock. The command under test is our packaged executable.
#[test]
#[ignore = "current-admission assembles the platform archive first"]
fn installed_inspector_contract() {
    use std::{collections::BTreeMap, env, path::PathBuf};
    let fixture: BTreeMap<String, String> = serde_json::from_str(include_str!(concat!(
        std::env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/inspector-manifests.json"
    )))
    .unwrap();
    let installed = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap()).join("installed");
    let inspector = installed.join("trureturing-admission");
    let managed = installed.join("managed");
    let mut current = Snapshot::default();
    for (path, body) in &fixture {
        put(&mut current, path, body.as_bytes());
    }
    put(&mut current, COMPONENT, b"");
    for w in HOSTS {
        put(&mut current, &lakefile(w), b"");
    }

    let check = |snapshot: &Snapshot, bad: Option<&str>| {
        let mut calls = Vec::new();
        let error =
            "REG-MANIFEST-GIT-AGREEMENT: git package multisets differ from lake-manifest.json";
        let findings = evaluate(
            snapshot,
            &inspector,
            || "mock-reg".into(),
            |cmd, args, wire| {
                let payload: Value = serde_json::from_slice(wire).unwrap();
                if cmd == "mock-reg" {
                    assert!(args.is_empty());
                    assert_eq!(
                        payload,
                        json!({
                            "root_manifest":fixture[ROOT],
                            "reg_manifest":fixture[REG],
                            "reg_lakefile":fixture[LAKE],
                        })
                    );
                    calls.push(cmd.to_owned());
                    return Ok(answer(0, b"", b""));
                }
                assert_eq!(Path::new(cmd), inspector);
                assert_eq!(args, ["inspector-manifest"]);
                let workspace = payload["workspace"].as_str().unwrap();
                calls.push(workspace.to_owned());
                let result = process::helper(&managed, cmd, args, wire, LIMIT)?;
                assert!(result.data.is_empty());
                if bad == Some(workspace) {
                    assert_eq!(result.code, 1);
                    assert_eq!(result.error, format!("{error}\n").as_bytes());
                } else {
                    assert_eq!(
                        result.code,
                        0,
                        "{workspace}: {:?}",
                        String::from_utf8_lossy(&result.error)
                    );
                    assert!(result.error.is_empty());
                }
                Ok(result)
            },
        )
        .unwrap();
        assert_eq!(calls, ["mock-reg", HOSTS[0], HOSTS[1], HOSTS[2]]);
        let expected: Vec<_> = bad
            .into_iter()
            .map(|w| (format!("{w}/{ROOT}"), error.to_string()))
            .collect();
        assert_eq!(findings.iter().map(row).collect::<Vec<_>>(), expected);
    };

    check(&current, None);
    let root: Value = serde_json::from_str(&fixture[ROOT]).unwrap();
    let omega = root["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "omegamath")
        .unwrap();
    for w in HOSTS {
        let path = format!("{w}/{ROOT}");
        let mut changed: Value = serde_json::from_str(&fixture[&path]).unwrap();
        changed["packages"]
            .as_array_mut()
            .unwrap()
            .push(omega.clone());
        put(&mut current, &path, changed.to_string().as_bytes());
        check(&current, Some(w));
        put(&mut current, &path, fixture[&path].as_bytes());
        check(&current, None);
    }
}
