use super::*;
use crate::source_entry::{scoped::closure::tests::with_delta, snapshot::Entry};

const DOC: &str = "Library/queries.yaml";
const P: &str = "D5/A.lean";
const Z: &str = "D5/Z.lean";

fn header(anchors: &str) -> String {
    format!(
        "/- GID: g\n   generality: G\n   mirror-B: b\n   mirror-E: e\n   anchors: [{anchors}]\n   digest: x -/\n"
    )
}

fn run(
    paths: &[(&str, u8)],
    sources: &[(&str, &[u8])],
    reports: &[&str],
) -> Result<Vec<(String, String)>> {
    with_delta(paths, None, |ctx| {
        let mut current = super::super::Snapshot::default();
        for &(path, bytes) in sources {
            current.files.insert(
                path.into(),
                Entry {
                    body: Some(bytes.into()),
                    identity: None,
                    mode: "100644",
                },
            );
        }
        let ctx = DeltaRuleContext {
            current: &current,
            ..ctx
        };
        let files = reports
            .iter()
            .map(|&p| {
                (
                    p.to_owned(),
                    AuthenticatedModule::duplicate_fixture(p, vec![]),
                )
            })
            .collect();
        let rows = ctx.resolvable_anchors(&files)?;
        assert!(
            files
                .values()
                .all(AuthenticatedModule::duplicate_materials_unread)
        );
        Ok(rows
            .into_iter()
            .map(|r| {
                assert_eq!(r.effect, None);
                (
                    String::from_utf16(&r.path.unwrap()).unwrap(),
                    String::from_utf16(&r.message.unwrap()).unwrap(),
                )
            })
            .collect())
    })
}

#[test]
fn literature_references_use_raw_copies_and_pending_bypasses_only_target_and_identifier() {
    let query = b"queries:\n - id: D5-Q0001\n   source_path: notes.md\n   target_gid: D5/L/alpha\n   pending_case: D5-T0099";
    let files = [
        (DOC, query.as_slice()),
        (P, "-- TASK\u{85}D5-T00990".as_bytes()),
    ];
    for path in ["notes.md", "Library/notes/alpha.md"] {
        assert_eq!(
            run(&[(path, 3)], &files, &[]).unwrap(),
            [(
                DOC.into(),
                "query D5-Q0001 source path is missing: notes.md".into()
            )]
        );
    }
    assert!(run(&[(P, 1)], &files, &[]).unwrap().is_empty());
    assert!(
        run(&[("lean-report-inputs.json", 1)], &files, &[])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn literature_row_failures_preserve_order_and_reset_the_target() {
    let q=b"queries:\n - id: D5-Q0001\n   target_gid: D5/L/alpha\n   arxiv: arXiv:1234.12345V0\n - id: D5-Q0001\n   source_path: null\n   pending_case: \"\"\n - id: 12 \0\n - id: D5-Q0002\n   target_gid: D5/E/a\n   doi: 10.1234/abc";
    let rows = run(&[(DOC, 1)], &[(DOC, q)], &[]).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(),
        [
            "query D5-Q0001 target GID is missing: D5/L/alpha",
            "invalid or duplicate query id D5-Q0001",
            "query D5-Q0001 has noncanonical target: target_gid is missing",
            "query D5-Q0001 source path is not workspace-relative",
            "query D5-Q0001 has unresolved pending case ",
            "query entry needs an id",
            "query D5-Q0002 has noncanonical target: Evidence GID needs an explicit supported artifact kind tag"
        ]
    );
}

#[test]
fn literature_list_controls_task_read_before_any_anchor() {
    let check = |doc: &[u8]| run(&[(DOC, 1)], &[(DOC, doc), (P, b"\xff")], &[]);
    assert_eq!(
        check(b"queries: []").unwrap_err(),
        process::strict(b"\xff").unwrap_err()
    );
    assert_eq!(
        check(b"queries: null").unwrap()[0].1,
        "queries must be a list"
    );
    assert_eq!(
        check(b"broken").unwrap()[0].1,
        "expected key:value on line 1"
    );
    assert!(
        run(&[(DOC, 1)], &[(DOC, b"queries: []")], &[])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn queries_then_formal_headers_in_ordinal_order_keep_duplicate_findings() {
    let a = header(" ,bad, lit/k2001a, lit/k2001a, ");
    let z = header("mathlib/module/M.X, lake/module/Z, mathlib/decl/M.y");
    let rows = run(
        &[(DOC, 1), (P, 1), (Z, 1)],
        &[(Z, z.as_bytes()), (P, a.as_bytes())],
        &[Z, P],
    )
    .unwrap();
    assert_eq!(
        rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        [DOC, P, P, Z, Z]
    );
    assert_eq!(rows[1], rows[2]);
    assert_eq!(
        rows[3].1,
        "anchor 'mathlib/module/M.X' is not reachable through this file's repository import closure"
    );
    assert_eq!(
        rows[4].1,
        "anchor 'mathlib/decl/M.y' cannot be decided against the Lean import graph; only lake/module and mathlib/module anchors are verifiable there"
    );
}

#[test]
fn graph_and_materialization_fail_before_header_read_then_recover() {
    let check = |paths: &[&str]| run(&[(P, 1)], &[(P, b"\xff")], paths);
    assert_eq!(
        check(&[P, Z, "D5/A.B.lean", "D5/A/B.lean"]).unwrap_err(),
        "An item with the same key has already been added. Key: D5.A.B"
    );
    assert_eq!(
        check(&[P, Z]).unwrap_err(),
        "The given key 'D5/Z.lean' was not present in the dictionary."
    );
    assert_eq!(
        check(&[P]).unwrap_err(),
        process::strict(b"\xff").unwrap_err()
    );
    let mut bytes = header("lake/module/D5.A").into_bytes();
    bytes.push(0xff);
    assert_eq!(run(&[(P, 1)], &[(P, &bytes)], &[P]).unwrap().len(), 1);
}

#[test]
fn anchor_closure_follows_internal_edges_and_requires_an_actual_hit() {
    let a = header("lake/module/D5.A,mathlib/module/M.X,mathlib/module/X.Missing");
    let children = ["D5.Z".to_owned()];
    let imports = ["D5.A".to_owned(), "M.X".to_owned()];
    with_delta(&[(Z, 3)], None, |ctx| {
        let mut reader = References {
            context: &ctx,
            graph: Graph::from([
                ("D5.A".into(), (P, &children[..])),
                ("D5.Z".into(), (Z, &imports[..])),
            ]),
            sources: vec![(P, a.as_bytes())],
            anchors: vec![],
            dependencies: &[],
            findings: vec![],
        };
        reader.evaluate(&[&wide(P)], false).unwrap();
        assert_eq!(reader.findings.len(), 1);
        assert!(
            String::from_utf16(reader.findings[0].message.as_ref().unwrap())
                .unwrap()
                .contains("X.Missing")
        );
    })
}
