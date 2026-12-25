use super::*;
fn scope<'a>(files: &[(&'a str, &'a str)], roots: &[&str]) -> Result<ReportScope<'a>> {
    let input = files
        .iter()
        .map(|&(p, t)| (p, Some(t.as_bytes())))
        .collect();
    ReportScope::create(
        input,
        &roots.iter().map(|&s| s.to_owned()).collect::<Vec<_>>(),
    )
}

#[test]
fn targets_use_source_order_and_only_report_rows_are_required() {
    let sources = [
        ("D5/A.lean", "import Dep.Lib\nimport External\n"),
        ("D5/A/B.lean", "import D5.A"),
        ("D5/C.lean", "import D5.A.B"),
        ("D5/Unused.lean", "import D5.Missing"),
        ("tools/lean-inspector/Dep/Lib.lean", "import D5.C"),
        (
            "lean-report-inputs.json",
            r#"{"dependency_sources":{"include":[{"pattern":"tools/lean-inspector/**/*.lean","optional":false}],"exclude":[]}}"#,
        ),
    ];
    let report = scope(&sources, &["D5.A.B", "D5.A", "D5.A.B"]).unwrap();
    assert_eq!(report.targets, ["D5/A.lean", "D5/A/B.lean"]);
    assert_eq!(
        report.paths.iter().map(String::as_str).collect::<Vec<_>>(),
        ["D5/A/B.lean", "D5/A.lean", "D5/C.lean"]
    );
    assert_eq!(
        report.source("tools/lean-inspector/Dep/Lib.lean"),
        Some("import D5.C".as_bytes())
    );
}

#[test]
fn reject_all_missing_roots_before_traversing_in_reverse_order() {
    let files = [
        ("Reg/X.lean", "import D5.First"),
        ("Reg/Y.lean", "import D5.Second"),
    ];
    let error = |roots: &[&str]| scope(&files, roots).err().unwrap();
    assert_eq!(
        error(&["Reg.Y", "Reg.X", "Reg.Z"]),
        "scoped Lean report target does not exist or is not a report module: Reg/Z.lean"
    );
    assert_eq!(
        error(&["Reg.Y", "Reg.X"]),
        "scoped Lean report import closure is missing module D5.Second imported by Reg/Y.lean"
    );
    assert_eq!(
        error(&["Reg..X"]),
        "Invalid repository path. (Parameter 'value')"
    );
}

#[test]
fn inventory_only_is_distinct_from_an_empty_file() {
    let file = "D5/A.lean";
    let report = ReportScope::create([(file, None)].into(), &["D5.A".into()]);
    assert_eq!(
        report.err().unwrap(),
        "scoped Lean report source bytes are unavailable: D5/A.lean"
    );
    assert!(scope(&[(file, "")], &["D5.A"]).is_ok());
}

#[test]
fn refutations_follow_all_root_references_but_only_a_transitive_claim() {
    let header = "/- GID: owner\n   generality: G\n   mirror-B: none\n   mirror-E: none\n   anchors: []\n   utility: kind=checker; basis=refutes=gid:D5/S0/A/B.x; result=D5/S0/A/R.x; claim=D5/S0/A/C.x\n   digest: x -/";
    let files = [
        ("D5/Root.lean", "import D5.Mid"),
        ("D5/Mid.lean", header),
        ("D5/S0/A/C.lean", ""),
    ];
    let report = scope(&files, &["D5.Root"]).unwrap();
    assert!(report.paths.contains("D5/S0/A/C.lean"));
    assert_eq!(
        scope(&files, &["D5.Mid"]).err().unwrap(),
        "scoped Lean report utility input source is missing: D5/S0/A/B.lean"
    );
    let without_result = header.replace("; result=D5/S0/A/R.x", "");
    assert!(utility::paths(&without_result, false).is_empty());
}

#[test]
fn collision_precedes_a_missing_root() {
    let files = [
        ("D5/A.lean", ""),
        ("D5.A.lean", ""),
        (
            "lean-report-inputs.json",
            r#"{"dependency_sources":{"include":[{"pattern":"D5.A.lean","optional":false}],"exclude":[]}}"#,
        ),
    ];
    assert_eq!(
        scope(&files, &["Reg.Missing"]).err().unwrap(),
        "An item with the same key has already been added. Key: D5.A"
    );
}
