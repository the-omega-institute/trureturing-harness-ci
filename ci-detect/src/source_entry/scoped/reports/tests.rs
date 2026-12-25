use super::*;
use std::{cell::Cell, fs};

fn options<'a>(manifest: Option<&'a Path>, targets: &'a [String]) -> Reports<'a> {
    Reports {
        root: Path::new("/repository"),
        managed: Path::new("/installation/managed"),
        manifest,
        workspace: None,
        targets,
    }
}

#[test]
fn manifest_errors_precede_projection_and_keep_the_argument() {
    let dir = tempfile::tempdir().unwrap();
    let list = dir.path().join("absent/../names");
    let reports = options(Some(&list), &[]);
    let check = || {
        reports
            .dispatch(|| panic!(), |_| panic!(), |_| panic!())
            .unwrap_err()
    };
    let name = dir.path().join("names");
    assert_eq!(
        check(),
        format!("Could not find file '{}'.", name.display())
    );
    for (input, expected) in [
        (
            b"x\0\xff".as_slice(),
            "Unable to translate bytes [FF] at index 2 from specified code page to Unicode."
                .to_string(),
        ),
        (
            b"\0x",
            format!(
                "expected a NUL-terminated path manifest: {}",
                list.display()
            ),
        ),
        (
            b"x\0\0",
            format!("empty path in manifest: {}", list.display()),
        ),
    ] {
        fs::write(&name, input).unwrap();
        assert_eq!(check(), expected);
    }
    for other in ["./x", "x/.", "dir/../x", "/repository/x", "//repository/x"] {
        fs::write(&name, format!("x\0{other}\0")).unwrap();
        assert_eq!(check(), "duplicate artifact in scoped report manifest");
    }
}

#[test]
fn ordinal_paths_preserve_trailing_slashes_case_and_lexical_escapes() {
    let list = tempfile::NamedTempFile::new().unwrap();
    fs::write(
        list.path(),
        "x\0x/\0X\0.\0./\0../\0/link/../a\0 /b\0é\0e\u{301}\0",
    )
    .unwrap();
    let paths = artifacts(Path::new("/repository"), Some(list.path())).unwrap();
    assert_eq!(
        paths
            .iter()
            .map(|p| p.to_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "/repository/x",
            "/repository/x/",
            "/repository/X",
            "/repository",
            "/repository/",
            "/",
            "/a",
            "/repository/ /b",
            "/repository/é",
            "/repository/e\u{301}"
        ]
    );
}

#[test]
fn absent_or_empty_manifest_never_projects_and_only_checks_nonempty_targets() {
    let list = tempfile::NamedTempFile::new().unwrap();
    for path in [Some(list.path()), None] {
        options(path, &[])
            .dispatch(|| panic!(), |_| panic!(), |_| panic!())
            .unwrap();
        let targets = ["\u{e000}".into(), "𐀀".into(), "𐀀".into()];
        let mut calls = 0;
        let error = options(path, &targets)
            .dispatch(
                || panic!(),
                |_| panic!(),
                |request| {
                    calls += 1;
                    assert_eq!(request.requested.len(), 2);
                    request.check().map_err(|e| e.to_string())
                },
            )
            .unwrap_err();
        assert_eq!(calls, 1);
        assert_eq!(error, "scoped Lean report is missing roots: 𐀀, \u{e000}");
    }
}

#[test]
fn project_failure_precedes_workspace_and_recovery_restarts_at_first_artifact() {
    let list = tempfile::NamedTempFile::new().unwrap();
    fs::write(list.path(), "a\0b\0").unwrap();
    let mut plan = options(Some(list.path()), &[]);
    assert_eq!(
        plan.dispatch(|| Err("read failed".into()), |_| panic!(), |_| panic!())
            .unwrap_err(),
        "read failed"
    );
    for invalid in [None, Some(Path::new("relative"))] {
        plan.workspace = invalid;
        assert_eq!(
            plan.dispatch(|| Ok(Sources::new()), |_| panic!(), |_| panic!())
                .unwrap_err(),
            WORKSPACE
        );
    }
    let calls = Cell::new(0);
    plan.workspace = Some(Path::new("/workspace"));
    let failure = plan
        .dispatch(
            || Ok(Sources::new()),
            |bundle| {
                assert_eq!(bundle.path, Path::new("/repository/a"));
                calls.set(calls.get() + 1);
                Err("capture failed".into())
            },
            |_| panic!(),
        )
        .unwrap_err();
    assert_eq!(failure, "capture failed");
    assert_eq!(calls.get(), 1);
}

#[test]
fn capture_shares_one_projected_snapshot_then_checks_roots_and_repeated_digests() {
    let list = tempfile::NamedTempFile::new().unwrap();
    fs::write(list.path(), "b\0a\0").unwrap();
    let targets = ["M".into()];
    let mut plan = options(Some(list.path()), &targets);
    plan.workspace = Some(Path::new("/workspace"));
    let mut project = 0;
    let mut calls = Vec::new();
    let mut checked = 0;
    let failure = plan
        .dispatch(
            || {
                project += 1;
                Ok(Sources::from([(
                    "dep.lean".into(),
                    b"bytes".as_slice().into(),
                )]))
            },
            |bundle| {
                calls.push(bundle.path.to_owned());
                assert!(bundle.requested.contains("M"));
                assert_eq!(bundle.workspace, Path::new("/workspace"));
                assert_eq!(&*bundle.supplemental["dep.lean"], b"bytes");
                let mut result = Evidence {
                    roots: targets.to_vec(),
                    ..Evidence::default()
                };
                if calls.len() == 2 {
                    result
                        .repeated
                        .push(["M.lean".into(), "old".into(), "new".into()]);
                }
                Ok(result)
            },
            |request| {
                checked += 1;
                let bytes = serde_json::to_vec(request).unwrap();
                let request: Request = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(request.observed, request.requested);
                request.check().map_err(|e| e.to_string())
            },
        )
        .unwrap_err();
    assert_eq!(failure, "scoped reports disagree on M.lean");
    assert_eq!((project, checked), (1, 1));
    assert_eq!(
        calls,
        [Path::new("/repository/b"), Path::new("/repository/a")]
    );
}
