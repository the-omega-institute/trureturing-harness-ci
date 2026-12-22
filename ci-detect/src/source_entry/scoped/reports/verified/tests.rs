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
