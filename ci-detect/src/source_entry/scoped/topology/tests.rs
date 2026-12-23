use super::*;
use crate::source_entry::{render::Diagnostic, snapshot::Entry};
use materials::ENGINEERING;

fn put(s: &mut Snapshot, path: &str, bytes: Option<&[u8]>) {
    s.files.insert(
        path.into(),
        Entry {
            body: bytes.map(Into::into),
            mode: "100644",
            identity: None,
        },
    );
    s.inventory.insert(path.into(), Some("100644".into()));
}
fn declaration(path: &str, assembly: &str) -> Value {
    json!({"path":path,"assembly":assembly,"role":"production","owner":null,
        "owned_test_assembly":format!("{assembly}.Tests"),"references":[],"test_partition":null,
        "include":[],"exclude":[],"root_namespace":"Sample","namespace_exclude":[],"global_namespace_exceptions":[]})
}
fn document(rows: Vec<Value>) -> Value {
    json!({"version":1,"projects":rows,"historical_projects":[],"rule_build_inputs":[]})
}
fn setup(rows: Vec<Value>) -> Snapshot {
    let mut s = Snapshot::default();
    for row in &rows {
        put(&mut s, row["path"].as_str().unwrap(), Some(b"project"));
    }
    put(
        &mut s,
        ENGINEERING,
        Some(document(rows).to_string().as_bytes()),
    );
    s
}
fn test(before: Snapshot, after: Snapshot) -> Inputs {
    Inputs {
        baseline: Some(before),
        current: after,
        ..Inputs::default()
    }
}
fn run(input: &Inputs) -> Result<Option<String>> {
    evaluate(input, |_, _| Ok(Identities::new()))
}

#[test]
fn introduced_identities_are_sorted_and_touching_inherited_debt_blocks() {
    let a = declaration("A.csproj", "Z");
    let b = declaration("B.csproj", "A");
    let inputs = test(setup(vec![]), setup(vec![a.clone(), b]));
    let reason = run(&inputs).unwrap().unwrap();
    assert_eq!(
        reason,
        "candidate introduces topology debt: missing-owned-project A -> A.Tests, missing-owned-project Z -> Z.Tests"
    );
    let mut same = test(setup(vec![a.clone()]), setup(vec![a]));
    assert_eq!(run(&same), Ok(None));
    put(&mut same.current, "A.csproj", Some(b"edited"));
    assert_eq!(
        run(&same),
        Ok(Some(
            "candidate touches inherited topology debt without strictly reducing it".into()
        ))
    );
    put(&mut same.current, "A.csproj", Some(b"project"));
    assert_eq!(run(&same), Ok(None));
}

#[test]
fn baseline_consumes_only_declarations_and_filters_removed_paths_after_binding() {
    let mut old = declaration("B.csproj", "B");
    old["include"] = json!(false);
    old["future_field"] = json!(true);
    let mut before = setup(vec![old.clone()]);
    put(&mut before, "B.csproj", None);
    let mut inputs = test(before, setup(vec![]));
    assert_eq!(run(&inputs), Ok(None));
    let before = inputs.baseline.as_mut().unwrap();
    before.files.shift_remove(ENGINEERING);
    assert_eq!(
        run(&inputs).unwrap_err(),
        "unregistered engineering project: B.csproj"
    );
    let mut next = document(vec![]);
    next["historical_projects"] = json!([declaration("B.csproj", "B")]);
    put(
        &mut inputs.current,
        ENGINEERING,
        Some(next.to_string().as_bytes()),
    );
    assert_eq!(run(&inputs), Ok(None));
    old.as_object_mut().unwrap().remove("assembly");
    put(
        inputs.baseline.as_mut().unwrap(),
        ENGINEERING,
        Some(document(vec![old]).to_string().as_bytes()),
    );
    let message = run(&inputs).unwrap_err();
    assert!(
        message.contains("invalid base engineering declaration:") && message.contains("'assembly'"),
        "{message}"
    );
}

#[test]
fn current_validates_members_then_dfs_then_compile_inputs_before_base() {
    let mut a = declaration("A.csproj", "A");
    let mut b = declaration("B.csproj", "B");
    a["references"] = json!(["B.csproj"]);
    a["include"] = json!(["missing.cs"]);
    b["references"] = json!(["A.csproj"]);
    let mut inputs = test(Snapshot::default(), setup(vec![a.clone(), b.clone()]));
    put(&mut inputs.current, "extra.csproj", None);
    assert_eq!(
        run(&inputs).unwrap_err(),
        "unregistered engineering project: extra.csproj"
    );
    inputs.current.files.shift_remove("extra.csproj");
    assert_eq!(
        run(&inputs).unwrap_err(),
        "cyclic producer project registration: A.csproj"
    );
    b["references"] = json!(["C.csproj"]);
    inputs.current = setup(vec![a.clone(), b.clone()]);
    assert_eq!(
        run(&inputs).unwrap_err(),
        format!("unregistered producer project reference: C.csproj (registration {ENGINEERING})")
    );
    b["references"] = json!([]);
    inputs.current = setup(vec![a, b]);
    assert_eq!(
        run(&inputs).unwrap_err(),
        format!(
            "registered Compile input is absent: A.csproj: missing.cs (registration {ENGINEERING})"
        )
    );
}

#[test]
fn released_identity_is_bound_to_both_inventories_and_history_skips_second_call() {
    let mut current = Snapshot::default();
    let mut base = Snapshot::default();
    let missing = |_: &[u8]| panic!("no selector");
    assert!(released(&current, &base, true, missing).unwrap().is_empty());
    put(&mut current, BINDING, Some(b"binding"));
    current.inventory.insert(PIN.into(), None);
    assert!(
        released(&current, &base, true, missing)
            .unwrap_err()
            .contains("invalid tracked")
    );
    current.inventory.shift_remove(PIN);
    put(&mut current, "A.csproj", None);
    base.inventory
        .insert("B.csproj".into(), Some("100644".into()));
    base.inventory.insert("C.csproj".into(), None);
    for path in ["A.csproj", "B.csproj", "C.csproj"] {
        let result = released(&current, &base, true, |wire| {
            let payload: Value = serde_json::from_slice(wire).unwrap();
            assert_eq!(payload["observed"], json!(["A.csproj"]));
            assert_eq!(payload["other_tracked"], json!(["B.csproj"]));
            Ok(json!({(path):"sha"}).to_string().into_bytes())
        });
        assert_eq!(result.is_ok(), path == "C.csproj");
    }
    let row = declaration("A.csproj", "A");
    let mut inputs = test(setup(vec![row.clone()]), setup(vec![row]));
    put(inputs.baseline.as_mut().unwrap(), "A.csproj", None);
    assert_eq!(
        run(&inputs).unwrap_err(),
        "registered project contents are unavailable: A.csproj"
    );
    inputs.historical_projects =
        Some([("A.csproj".to_string(), topology_projects::hash(b"project"))].into());
    let mut calls = 0;
    assert_eq!(
        evaluate(&inputs, |_, _| {
            calls += 1;
            Ok(Identities::new())
        }),
        Ok(None)
    );
    assert_eq!(calls, 1);
}

#[test]
fn projected_project_hash_preserves_archive_debt_and_detects_a_content_change() {
    const PROJECT: &str = "tools/Fixture.csproj";
    const DIGEST: &str = "17284cb74605517cbec8a8153505da71a685b28694b67b5ef80608cd79b1c0ea";

    // The scoped result exposes the rejection message but omits the debt rows.
    fn report(inputs: &Inputs) -> Value {
        let base = inputs.baseline.as_ref().unwrap();
        let current = &inputs.current;
        let empty = Identities::new();
        let prior = inputs.historical_projects.as_ref().unwrap_or(&empty);
        let (before, after) = registry::read(base, current, prior, &empty).unwrap();
        let mut slots = Slots::default();
        let request = json!({
            "baseline": slots.projects(base, &before, prior).unwrap(),
            "candidate": slots.projects(current, &after, &empty).unwrap()
        });
        let reply = topology_debt::evaluate(request.to_string().as_bytes()).unwrap();
        serde_json::from_slice(&reply).unwrap()
    }

    let snapshot = || {
        let mut row = declaration(PROJECT, "Fixture");
        row["include"] = json!(["tools/**/*.cs"]);
        let mut snapshot = setup(vec![row]);
        put(&mut snapshot, PROJECT, Some(b"<Project />\n"));
        snapshot
    };
    let mut inputs = test(snapshot(), snapshot());
    let base = inputs.baseline.as_mut().unwrap();
    base.inventory[PROJECT] = None;
    base.decode().unwrap();
    inputs.current.decode().unwrap();
    let archive = report(&inputs);
    assert_eq!(archive["Base"].as_array().unwrap().len(), 1);
    assert_eq!(archive["Base"], archive["Candidate"]);
    assert_eq!(archive["Accepted"], true);
    assert_eq!(archive["Strict"], false);
    assert_eq!(run(&inputs), Ok(None));

    let base = inputs.baseline.as_mut().unwrap();
    base.files[PROJECT].body = None;
    base.inventory.shift_remove(PROJECT);
    base.decode().unwrap();
    let projects = |hash: &str| Some(Identities::from([(PROJECT.into(), hash.into())]));
    inputs.historical_projects = projects(DIGEST);
    assert_eq!(report(&inputs), archive);
    assert_eq!(run(&inputs), Ok(None));

    inputs.historical_projects = projects(&"0".repeat(64));
    let altered = report(&inputs);
    assert_eq!(altered["Base"], archive["Base"]);
    assert_eq!(altered["Candidate"], archive["Candidate"]);
    assert_eq!(altered["Strict"], true);
    assert_eq!(altered["Accepted"], false);
    assert_eq!(
        run(&inputs),
        Ok(Some(
            "candidate touches inherited topology debt without strictly reducing it".into()
        ))
    );
    inputs.historical_projects = projects(DIGEST);
    assert_eq!(run(&inputs), Ok(None));
}

#[test]
fn topology_debt_and_infrastructure_keep_the_plane_on_distinct_streams() {
    let mut inputs = Inputs::default();
    inputs.observations.push(Diagnostic {
        rule: 29,
        title: "Admission plane partition".into(),
        severity: 1,
        effect: 0,
        path: "Meta/FILEMAP.toml".into(),
        message: "mixed".into(),
    });
    let blocked = finish(&inputs, Ok(Some("new debt".into()))).unwrap_err();
    let error = finish(&inputs, Err("bad registry".into())).unwrap_err();
    assert_eq!(blocked.exit, 1);
    assert_eq!(blocked.stderr, "");
    assert_eq!(error.exit, 2);
    assert_eq!(error.stderr, "INFRASTRUCTURE_FAILURE bad registry\n");
    assert!(String::from_utf8_lossy(&error.stdout).contains("SL-029"));
    assert_eq!(
        blocked.stdout,
        [error.stdout.as_slice(), b"TEST_PROJECT_TOPOLOGY new debt\n"].concat()
    );
    assert!(finish(&inputs, Ok(None)).is_ok());
}

#[test]
fn wire_values_and_duplicates_precede_the_missing_fields_of_outer_objects() {
    let mut input = test(Snapshot::default(), Snapshot::default());
    let check = |input: &mut Inputs, raw: &[u8]| {
        put(&mut input.current, ENGINEERING, Some(raw));
        run(input).unwrap_err()
    };
    assert_eq!(
        check(
            &mut input,
            br#"{"version":1,"projects":[{"path":"a","path":"b"}]}"#
        ),
        "invalid engineering project registration: Duplicate property 'path' encountered during deserialization of type 'StrataLint.Engineering.EngineeringProjectDeclaration'."
    );
    let message = check(&mut input, br#"{"projects":[{"references":[3]}]}"#);
    assert!(
        message
            .contains("could not be converted to System.String. Path: $.projects[0].references[0]"),
        "{message}"
    );
    let message = check(&mut input, br#"{"projects":[{"assembly":42}]}"#);
    assert!(message.contains("could not be converted to StrataLint.Engineering.EngineeringProjectRegistration. Path: $.projects[0].assembly"),"{message}");
    let message = check(&mut input, br#"{"version":1.0,"projects":[]}"#);
    assert!(message.contains("could not be converted to StrataLint.Engineering.EngineeringProjectManifest. Path: $.version"),"{message}");
}
