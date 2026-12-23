use super::*;
use crate::source_entry::snapshot::Entry;

fn inputs(paths: &[&str], files: &[(&str, &str)]) -> Inputs {
    let mut data = Inputs {
        paths: paths.iter().map(|p| (*p).into()).collect(),
        ..Default::default()
    };
    for &(path, text) in files {
        data.current.files.insert(
            path.into(),
            Entry {
                mode: "100644",
                body: Some(text.as_bytes().into()),
                identity: None,
            },
        );
    }
    data
}

fn plan(data: &Inputs) -> Modules {
    data.affected_modules()
        .unwrap_or_else(|o| panic!("{}", o.stderr))
}

#[test]
fn propagate_a_deleted_seed_but_not_its_direct_mirror() {
    let files = [
        ("D5/B.lean", "import D5.A\nimport D5.A\nimport D5.D"),
        ("D5/C.lean", "import D5.A"),
        ("D5/D.lean", "import D5.C\nimport D5.B"),
        ("D5/E.lean", "import D5.E"),
        ("Reg/D5/A.lean", ""),
        ("D5/Other.lean", "import Reg.D5.A"),
    ];
    let result = plan(&inputs(&["D5/A.lean"], &files));
    assert_eq!(
        result.targets.into_iter().collect::<Vec<_>>(),
        ["Reg.D5.A", "D5.B", "D5.C", "D5.D"]
    );
    assert!(result.programs.is_empty());
}

#[test]
fn utility_and_imports_share_consumers_but_bad_headers_add_no_utility_edges() {
    let header = "/- GID: owner\n   generality: G\n   mirror-B: none\n   mirror-E: none\n   anchors: []\n   utility: kind=checker; basis=consumer=D5/S0/Carrier/Owner.x\n   digest: ok -/";
    let bad = header.replace("Owner.x", "Owner.x; claim=bad");
    let both = format!("{header}\nimport D5.S0.Carrier.Owner");
    let files = [
        ("D5/Direct.lean", header),
        ("D5/Both.lean", &both),
        ("D5/Bad.lean", &bad),
        ("Reg/Indirect.lean", "import D5.Direct"),
    ];
    let result = plan(&inputs(&["D5/S0/Carrier/Owner.lean"], &files));
    assert_eq!(
        result.targets.into_iter().collect::<Vec<_>>(),
        ["D5.Direct", "D5.Both", "Reg.Indirect"]
    );
}

#[test]
fn deleted_internal_modules_enable_all_program_sources_and_inspector_can_bridge() {
    let files = [
        ("src/Bridge.lean", "import D5.A"),
        ("D5/Internal.lean", "import Bridge"),
        (
            "tools/lean-inspector-interface/Adapter.lean",
            "import Probe",
        ),
        ("D5/Public.lean", "import Adapter"),
        ("src/lakefile.lean", "import"),
    ];
    let mut data = inputs(&["D5/A.lean"], &files);
    data.unchanged_inspector.insert(
        "tools/lean-inspector/Probe.lean".into(),
        b"import D5.A".as_slice().into(),
    );
    let result = plan(&data);
    assert_eq!(
        result.targets.into_iter().collect::<Vec<_>>(),
        ["D5.Public"]
    );
    assert_eq!(
        result.programs.into_iter().collect::<Vec<_>>(),
        ["Probe", "Adapter"]
    );
    assert!(
        !data
            .current
            .files
            .contains_key("tools/lean-inspector/Probe.lean")
    );
    data.paths.push("src/Gone.lean".into());
    let result = plan(&data);
    assert!(result.targets.contains("D5.Internal"));
    assert!(result.programs.contains("Bridge"));
    assert!(!result.programs.contains("Gone"));
}

#[test]
fn errors_follow_registration_then_header_then_queue_order() {
    let files = [
        ("D5/A.lean", ""),
        ("src/D5/A.lean", "import"),
        ("Golden/Frozen/state/D5/C.lean.json", ""),
        ("Golden/Frozen/state/D5/B.lean.json", ""),
    ];
    let message = |data: Inputs| data.affected_modules().unwrap_err().stderr;
    let changes = ["src/Gone.lean", "D5/B.lean", "D5/C.lean"];
    assert!(
        message(inputs(&changes, &files))
            .contains("An item with the same key has already been added. Key: D5.A")
    );
    assert!(
        message(inputs(&changes, &files[1..]))
            .contains("Lean import requires a module identifier.")
    );
    assert!(message(inputs(&changes, &files[2..])).contains("frozen module is missing: D5.B"));
    assert!(plan(&inputs(&["README.md"], &files)).targets.is_empty());
}

#[test]
fn a_surviving_program_can_supply_the_missing_frozen_name() {
    let data = inputs(
        &["D5/A.lean"],
        &[
            ("Golden/Frozen/state/D5/A.lean.json", ""),
            ("tools/lean-inspector/D5/A.lean", ""),
            ("D5/B.lean", "import D5.A"),
        ],
    );
    let result = plan(&data);
    assert!(result.programs.contains("D5.A"));
    assert_eq!(result.targets.into_iter().collect::<Vec<_>>(), ["D5.B"]);
}

#[test]
fn the_verified_queue_includes_each_reachable_module_in_discovery_order() {
    let edges = [
        vec![1, 2, 2, 0],
        vec![3, 4],
        vec![3],
        vec![1],
        vec![],
        vec![0],
    ];
    assert!(lean_consumers::propagate(&edges, 0).is_empty());
    assert_eq!(lean_consumers::propagate(&edges, 1), [0, 1, 2, 3, 4]);
    assert_eq!(lean_consumers::propagate(&edges, 6), [0, 1, 2, 3, 4, 5]);
}

#[test]
fn final_roots_follow_both_readers_and_do_not_propagate_debt() {
    let data = inputs(
        &["src/Example.lean"],
        &[
            ("src/Example.lean", ""),
            ("D5/X_Assumptions/AxiomDebt.lean", ""),
            ("D5/Unused.lean", "import D5.X_Assumptions.AxiomDebt"),
        ],
    );
    let empty = data
        .plan_with(|_| Ok(IndexMap::new()), || Ok(None))
        .unwrap_or_else(|e| panic!("{}", e.stderr));
    assert_eq!(empty.programs, ["Example"]);
    assert!(empty.targets.is_empty() && !empty.projection_affected);
    let selected = data
        .plan_with(
            |paths| {
                assert!(paths.contains("src/Example.lean"));
                Ok(IndexMap::from([
                    ("z".into(), vec!["D5.A".into()]),
                    ("a".into(), vec!["D5.A".into()]),
                ]))
            },
            || Ok(Some(vec!["D5.\u{e000}".into(), "D5.𐀀".into()])),
        )
        .unwrap_or_else(|e| panic!("{}", e.stderr));
    assert_eq!(
        selected.targets,
        ["D5.A", "D5.X_Assumptions.AxiomDebt", "D5.𐀀", "D5.\u{e000}"]
    );
    assert_eq!(selected.paths().collect::<Vec<_>>(), ["a", "z"]);
    assert!(selected.projection_affected);
    for by_definition in [true, false] {
        let roots = vec!["D5.A".to_string()];
        let plan = data
            .plan_with(
                |_| {
                    Ok(if by_definition {
                        IndexMap::from([("a".into(), roots.clone())])
                    } else {
                        IndexMap::new()
                    })
                },
                || Ok((!by_definition).then(|| roots.clone())),
            )
            .unwrap_or_else(|e| panic!("{}", e.stderr));
        assert_eq!(plan.targets, ["D5.A", "D5.X_Assumptions.AxiomDebt"]);
    }
}

#[test]
fn scribe_then_projection_preserve_the_first_failure_and_recover() {
    let data = inputs(&["D5/A.lean"], &[("D5/A.lean", "")]);
    assert!(
        data.plan_with(|_| Err("selection".into()), || panic!())
            .unwrap_err()
            .stderr
            .contains("selection")
    );
    assert!(
        data.plan_with(|_| Ok(IndexMap::new()), || Err("projection".into()))
            .unwrap_err()
            .stderr
            .contains("projection")
    );
    let plan = data
        .plan_with(|_| Ok(IndexMap::new()), || Ok(Some(vec![])))
        .unwrap_or_else(|e| panic!("{}", e.stderr));
    assert_eq!(plan.targets, ["D5.A"]);
    assert!(plan.projection_affected);
}
