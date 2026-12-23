use super::*;
use capture::{SUFFIXES, append_suffix};
use std::fs;

#[test]
fn verification_uses_the_original_timespan_ticks() {
    for (bytes, ticks) in [
        (0, 3_000_000_000),
        (117_964_800, 3_000_000_000),
        (117_964_801, 3_000_000_025),
        (117_964_803, 3_000_000_076),
        (235_929_599, 5_999_999_974),
        (235_929_600, 6_000_000_000),
        (u64::MAX, 6_000_000_000),
    ] {
        assert_eq!(policy::scoped_verification_ticks(bytes), ticks);
    }
}

#[test]
fn scope_then_missing_files_are_rejected_before_launch() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("captured");
    let bundle = Bundle {
        path: Path::new("/source/report"),
        workspace: Path::new("/never-launched"),
        requested: &Default::default(),
        supplemental: &Default::default(),
    };
    let check = |targets: &[String]| bundle.verify(tmp.path(), &file, targets).unwrap_err();
    assert_eq!(
        check(&[]),
        "captured report has no explicit Lean target scope"
    );
    for suffix in SUFFIXES {
        assert_eq!(
            check(&["A".into()]),
            format!("raw Lean report bundle is incomplete at /source/report{suffix}")
        );
        fs::write(append_suffix(&file, suffix), []).unwrap();
    }
}

#[test]
fn shared_modules_keep_the_first_row_and_defer_disagreement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report");
    let bundle = Bundle {
        path: &path,
        workspace: Path::new("/usr/bin/true"),
        requested: &["A".to_owned()].into(),
        supplemental: &Default::default(),
    };
    for suffix in SUFFIXES {
        fs::write(append_suffix(&path, suffix), []).unwrap();
    }
    let mut files = IndexMap::new();
    let mut request = report_agreement::Request {
        requested: bundle.requested.clone(),
        ..Default::default()
    };
    for (value, hash) in [(1, "first"), (2, "first"), (3, "different")] {
        let payload = serde_json::json!({"inputs":{"scope":{"roots":["A","A"]}},
            "module_origins":{"D5.X":{"report_sha256":hash}}});
        let bytes = [b"\xef\xbb\xbf".as_slice(), payload.to_string().as_bytes()].concat();
        fs::write(append_suffix(&path, ".provenance.json"), bytes).unwrap();
        let copy = bundle.capture().unwrap();
        let tmp = copy.path().to_owned();
        let result = bundle.consume(
            dir.path(),
            &copy,
            &mut |_, location, roots| {
                assert_eq!(location, tmp);
                assert_eq!(roots, ["A", "A"]);
                Ok(Loaded {
                    targets: vec!["A".into()],
                    files: [("D5/X.lean".into(), value)].into(),
                })
            },
            &mut files,
        );
        let observed = copy.finish(result).unwrap();
        assert!(!tmp.exists());
        assert_eq!(files["D5/X.lean"], ("first".into(), 1));
        request.observed.extend(observed.roots);
        request.repeated.extend(observed.repeated);
        if value < 3 {
            request.check().unwrap();
        }
    }
    assert_eq!(request.repeated.len(), 2);
    assert_eq!(
        request.check().unwrap_err().to_string(),
        "scoped reports disagree on D5/X.lean"
    );
}

#[test]
fn only_authenticated_rows_can_supply_origin_digests() {
    let origins = br#"{"A.B":{"report_sha256":"ok"},"X":{"report_sha256":null}}"#;
    for source in [
        "tools/lean-inspector/A/B.lean",
        "tools/lean-inspector-interface/A/B.lean",
        "A/B.lean",
    ] {
        assert_eq!(digest(origins, source).unwrap(), "ok");
    }
    assert_eq!(
        digest(origins, "X.lean").unwrap_err(),
        "missing scoped report module digest"
    );
    assert_eq!(
        digest(origins, "x.lean").unwrap_err(),
        "The given key was not present in the dictionary."
    );
}

mod batches {
    use super::{Inputs, Reports, append_suffix};
    use crate::{
        gate_authority::Canonical, report_sources::sha256_hex, source_entry::snapshot::Entry,
    };
    use serde::Serialize;
    use serde_json::{Value, json};
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    fn origins(root: &Path, name: &str, shared: Value) {
        let module = format!("D5.{name}");
        let provenance = json!({
            "inputs": {"scope": {"roots": [module]}},
            "module_origins": {
                (module.clone()): {"report_sha256": module},
                "D5.Shared": {"report_sha256": shared}
            }
        });
        fs::write(
            root.join(format!("{name}.json.provenance.json")),
            provenance.to_string(),
        )
        .unwrap();
    }

    /// Each bundle marks D5/Shared.lean with its own root in information_registration_errors.
    /// The equal origins let read_loaded retain the first bundle's marker.
    fn prepare(root: &Path, with_pin: bool) -> Inputs {
        let mut inputs = Inputs {
            root: root.to_owned(),
            ..Default::default()
        };
        let mut source = |path: &str, bytes: &[u8]| {
            inputs.current.files.insert(
                path.into(),
                Entry {
                    mode: "100644",
                    body: Some(bytes.into()),
                    identity: None,
                },
            );
            format!("sha256:{}", sha256_hex(bytes))
        };
        let shared = source("D5/Shared.lean", b"prelude\n");
        let mut materials = [0u8; 22];
        materials[..4].copy_from_slice(b"PK\x05\x06"); // Empty ZIP for zero declarations.

        for name in ["A", "B", "C"] {
            let module = format!("D5.{name}");
            let path = format!("D5/{name}.lean");
            let owner = source(&path, b"prelude\nimport D5.Shared\n");
            let report = json!({
                "modules": [{
                    "declarations": [],
                    "imports": ["D5.Shared"],
                    "module": module,
                    "source_path": path,
                    "source_sha256": owner
                }, {
                    "declarations": [],
                    "imports": [],
                    "information_registration_errors": [module],
                    "module": "D5.Shared",
                    "source_path": "D5/Shared.lean",
                    "source_sha256": shared
                }],
                "schema": "stratalint-scoped-lean-report-v2"
            });
            let mut bytes = Vec::new();
            report
                .serialize(&mut serde_json::Serializer::with_formatter(
                    &mut bytes, Canonical,
                ))
                .unwrap();
            bytes.push(b'\n');
            let file = root.join(format!("{name}.json"));
            fs::write(&file, &bytes).unwrap();
            fs::write(append_suffix(&file, ".sha256"), sha256_hex(&bytes)).unwrap();
            fs::write(append_suffix(&file, ".input.attestation"), b"verified").unwrap();
            origins(root, name, json!("shared-evidence"));
            fs::write(append_suffix(&file, ".materials.zip"), materials).unwrap();
        }
        if with_pin {
            source(crate::source_entry::git::PIN, b"{}");
        }
        inputs.current.decode().unwrap();
        inputs
    }

    fn check_captures(log: &Path, expected: &str) {
        let calls = fs::read_to_string(log).unwrap();
        assert_eq!(calls.lines().count(), expected.len(), "{calls:?}");
        for (line, name) in calls.lines().zip(expected.chars()) {
            let (path, module) = line.split_once('\t').unwrap();
            let path = Path::new(path);
            assert_eq!(path.file_name().unwrap(), format!("{name}.json").as_str());
            assert_eq!(module, format!("D5.{name}"));
            assert!(!path.parent().unwrap().try_exists().unwrap(), "{line}");
        }
    }

    #[test]
    #[ignore = "requires installed admission and mock workspace"]
    fn installed_scoped_batches() {
        let runner = PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap());
        let managed = runner.join("installed/managed");
        let workspace = runner.join("mock-scoped-workspace");
        for with_pin in [false, true] {
            let dir = tempfile::tempdir_in(&runner).unwrap();
            let root = dir.path();
            let inputs = prepare(root, with_pin);
            let manifest = root.join("reports");
            let log = root.join("workspace.log");
            let proof = |name: &str, state: &str| {
                fs::write(root.join(format!("{name}.json.input.attestation")), state).unwrap()
            };

            // Keep manifest order, requested roots and actual verifier calls independent.
            let read = |order: &str, requested: &str, calls: &str| {
                let paths: String = order.chars().map(|name| format!("{name}.json\0")).collect();
                fs::write(&manifest, paths).unwrap();
                fs::write(&log, []).unwrap();
                let targets: Vec<_> = requested.chars().map(|name| format!("D5.{name}")).collect();
                let result = Reports {
                    root,
                    managed: &managed,
                    manifest: Some(&manifest),
                    workspace: Some(&workspace),
                    targets: &targets,
                }
                .read_loaded(&inputs);
                check_captures(&log, calls);
                result
            };
            let merged = |order: &str, requested: &str, first: &str| {
                let files =
                    read(order, requested, order).unwrap_or_else(|e| panic!("{}", e.stderr));
                assert_eq!(files.len(), order.len() + 1);
                for name in order.chars() {
                    assert!(files.contains_key(&format!("D5/{name}.lean")));
                }
                let shared = files["D5/Shared.lean"].row();
                assert_eq!(
                    shared.information_registration_errors.as_deref().unwrap(),
                    [first]
                );
            };
            let reject = |order: &str, requested: &str, calls: &str, error: &str| {
                let Err(failure) = read(order, requested, calls) else {
                    panic!("expected {error}");
                };
                assert_eq!(failure.exit, 2);
                assert!(failure.stdout.is_empty());
                assert_eq!(failure.stderr, format!("INFRASTRUCTURE_FAILURE {error}\n"));
            };

            merged("AB", "ABA", "D5.A");
            reject(
                "AB",
                "CAB",
                "AB",
                "scoped Lean report is missing roots: D5.C",
            );
            let unexpected = |name: &str| {
                let path = root.join(format!("{name}.json"));
                format!("unexpected roots in scoped Lean report {}", path.display())
            };
            reject("AB", "A", "A", &unexpected("B"));
            let invalid = unexpected("A");
            for (roots, calls, message) in [
                (json!([]), "", invalid.as_str()),
                (json!(["D5.a"]), "", invalid.as_str()),
                (json!(["D5.A", ""]), "", invalid.as_str()),
                (json!(["D5.X", null]), "", "null root in scoped Lean report"),
                (
                    json!(["D5.A"]),
                    "A",
                    "The given key was not present in the dictionary.",
                ),
            ] {
                let provenance = json!({"inputs": {"scope": {"roots": roots}}});
                fs::write(root.join("A.json.provenance.json"), provenance.to_string()).unwrap();
                reject("AB", "AB", calls, message);
            }
            origins(root, "A", Value::Null);
            reject("AB", "AB", "A", "missing scoped report module digest");
            origins(root, "A", json!("shared-evidence"));

            let sha = root.join("A.json.sha256");
            let original = fs::read(&sha).unwrap();
            fs::remove_file(&sha).unwrap();
            reject(
                "AB",
                "AB",
                "",
                &format!("raw Lean report bundle is incomplete at {}", sha.display()),
            );
            fs::write(&sha, original).unwrap();
            merged("AB", "AB", "D5.A");

            let second = root.join("B.json");
            let original = fs::read(&second).unwrap();
            fs::write(&second, b"[").unwrap();
            reject("ABC", "ABC", "A", "Raw Lean report is not valid JSON.");
            fs::write(&second, original).unwrap();
            proof("B", "stale");
            reject("ABC", "ABC", "AB", "scoped workspace stale");
            proof("B", "verified");
            merged("ABC", "ABC", "D5.A");

            // Agreement waits for every workspace, even after the first conflicting digest.
            let conflict = "scoped reports disagree on D5/Shared.lean";
            origins(root, "B", json!("different-evidence"));
            reject("AB", "AB", "AB", conflict);
            reject("ABC", "ABC", "ABC", conflict);
            proof("C", "stale");
            reject("ABC", "ABC", "ABC", "scoped workspace stale");
            origins(root, "B", json!("shared-evidence"));
            reject("ABC", "ABC", "ABC", "scoped workspace stale");
            proof("C", "verified");
            merged("ABC", "ABC", "D5.A");
            merged("CAB", "ABC", "D5.C");

            origins(root, "C", json!("different-evidence"));
            reject("ABC", "ABC", "ABC", conflict);
            origins(root, "C", json!("shared-evidence"));
            merged("ABC", "ABC", "D5.A");
        }
    }
}
