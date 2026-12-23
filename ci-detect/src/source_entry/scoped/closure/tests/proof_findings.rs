use super::*;
use crate::lean_closure::{AXIOM_DEBT, scoped_findings};

fn declaration(kind: &str, name: &str, axioms: &[&str]) -> Declaration {
    let mut item = row().declarations.remove(0);
    item.kind = kind.into();
    item.name = name.into();
    item.name_key = name.into();
    item.axioms = axioms.iter().map(|s| (*s).into()).collect();
    item
}

fn module(name: &str, rows: Vec<Declaration>) -> (String, AuthenticatedModule) {
    (
        name.into(),
        AuthenticatedModule::duplicate_fixture(name, rows),
    )
}

fn assert_row(row: &Finding, path: &str, message: &str) {
    assert_eq!(
        String::from_utf16(row.path.as_ref().unwrap()).unwrap(),
        path
    );
    assert_eq!(
        String::from_utf16(row.message.as_ref().unwrap()).unwrap(),
        message
    );
    assert_eq!(row.effect, None);
}

#[test]
fn sorry_keeps_equal_names_in_utf16_order_and_never_queries_the_owner() {
    let path = "Reg/X_Frontier/F.lean";
    let items = || {
        vec![
            declaration("theorem", "\u{e000}", &["sorryAx"]),
            declaration("theorem", "\u{10000}", &["sorryAx", "sorryAx"]),
            declaration("def", "\u{10000}", &["sorryAx"]),
            declaration("theorem", "case", &["SorryAx"]),
        ]
    };
    let files = IndexMap::from([
        module("D5/X_Frontier/F.lean", items()),
        module(path, items()),
        module("D5/F.lean", vec![declaration("def", "body", &["sorryAx"])]),
    ]);
    let rows = scoped_findings(2, &files, |_| panic!("SL-002 has no owner")).unwrap();
    assert_eq!(rows.len(), 2);
    assert_row(
        &rows[0],
        path,
        "sorryAx occurs in declaration closure: \u{10000}, \u{10000}, \u{e000}",
    );
    assert_row(
        &rows[1],
        "D5/F.lean",
        "sorryAx occurs in declaration closure: body",
    );
    assert!(
        files
            .values()
            .all(AuthenticatedModule::duplicate_materials_unread)
    );
}

#[test]
fn axiom_owner_is_read_before_consumers_and_only_direct_axioms_are_registered() {
    let path = "D5/F.lean";
    let files = IndexMap::from([
        module(
            path,
            vec![
                declaration("axiom", "local", &[]),
                declaration(
                    "theorem",
                    "main",
                    &[
                        "propext",
                        "Classical.choice",
                        "Quot.sound",
                        "sorryAx",
                        "local",
                        "debt",
                        "z",
                        "a",
                        "z",
                    ],
                ),
            ],
        ),
        module(
            AXIOM_DEBT,
            vec![
                declaration("axiom", "debt", &[]),
                declaration("def", "a", &["z"]),
            ],
        ),
    ]);
    let rows = scoped_findings(20, &files, |key| {
        assert_eq!(key, AXIOM_DEBT);
        true
    })
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert_row(
        &rows[0],
        path,
        "axiom declarations are confined to AxiomDebt.lean: local",
    );
    assert_row(
        &rows[1],
        path,
        "unregistered transitive axiom closure: a, z",
    );
    assert_row(
        &rows[2],
        AXIOM_DEBT,
        "unregistered transitive axiom closure: z",
    );
    assert!(
        files
            .values()
            .all(AuthenticatedModule::duplicate_materials_unread)
    );
}

#[test]
fn missing_registered_owner_stops_current_at_sl020_and_recovers() {
    let mut inputs = Inputs::default();
    for (p, body) in [
        ("Meta/FILEMAP.toml", FILEMAP),
        (
            "Meta/domains.yaml",
            b"domains: {A: {stratum: S2, definition: text}}",
        ),
        ("D5/X_Assumptions/Example.lean", b"prelude\n"),
        (AXIOM_DEBT, b"prelude\n"),
    ] {
        put(&mut inputs.current, p, Some(body));
    }
    let policy = manifest::load(&inputs.current).unwrap();
    let mut scope = CheckedScope {
        inputs,
        policy,
        profile: None,
        files: IndexMap::new(),
        plan: LeanPlan {
            targets: vec![],
            programs: vec![],
            definitions: IndexMap::new(),
            projection_affected: false,
        },
    };
    assert!(
        scoped_findings(20, scope.files(), |_| true)
            .unwrap()
            .is_empty()
    );
    scope.files.extend([module(
        "D5/X_Assumptions/Example.lean",
        vec![declaration("theorem", "a", &["sorryAx"])],
    )]);
    assert!(
        scoped_findings(20, scope.files(), |_| false)
            .unwrap()
            .is_empty()
    );
    for missing in [true, false] {
        if !missing {
            scope.files.extend([module(AXIOM_DEBT, vec![])]);
        }
        let mut visited = vec![];
        let mut canonicalized = false;
        let out = scope.current_rules(
            Path::new("install/managed"),
            || {
                Ok(|id| {
                    visited.push(id);
                    Ok(vec![])
                })
            },
            || {
                canonicalized = true;
                Ok(Canonical::Accepted)
            },
        );
        assert!(canonicalized);
        assert!(!visited.contains(&2) && !visited.contains(&20));
        assert!(!visited.contains(&1) && !visited.contains(&15));
        if missing {
            assert_eq!(out.exit, 2);
            assert!(out.stdout.is_empty());
            assert_eq!(
                out.stderr,
                format!(
                    "Rule catalog execution failed closed: scoped Lean evidence is missing the registered axiom owner {AXIOM_DEBT}\n"
                )
            );
        } else {
            assert_eq!(out.exit, 1);
            let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            assert!(
                v["executed"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|id| id == "SL-001")
            );
            let rows = v["diagnostics"].as_array().unwrap();
            assert_eq!(rows.len(), 9, "{v}");
            assert!(
                rows[4..]
                    .iter()
                    .all(|r| r["RuleId"]["Value"] == "SL-015" && r["AdmissionEffect"] == 1)
            );
            assert_eq!(
                rows[4]["Message"],
                "missing check material registration: Meta/ci-checks.json: SL-015"
            );
            assert_eq!(rows[5]["Path"], "Reg/lake-manifest.json");
            // Both fixture sources start with prelude. Their header findings
            // survive in ordinal order only after the axiom owner recovers.
            for (row, path) in rows[2..4]
                .iter()
                .zip([AXIOM_DEBT, "D5/X_Assumptions/Example.lean"])
            {
                assert_eq!(row["RuleId"]["Value"], "SL-012");
                assert_eq!(row["Path"], path);
                assert_eq!(row["AdmissionEffect"], 1);
            }
            assert_eq!(v["diagnostics"][1]["RuleId"]["Value"], "SL-003");
            assert_eq!(
                v["diagnostics"][1]["Message"],
                "missing check material registration: Meta/ci-checks.json: SL-003"
            );
            let first = &v["diagnostics"][0];
            assert_eq!(first["RuleId"]["Value"], "SL-002");
            assert_eq!(first["Message"], "sorryAx occurs in declaration closure: a");
            assert_eq!(first["AdmissionEffect"], 1);
        }
    }
}
