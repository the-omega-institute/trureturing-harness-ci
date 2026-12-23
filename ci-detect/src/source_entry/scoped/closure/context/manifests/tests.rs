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
