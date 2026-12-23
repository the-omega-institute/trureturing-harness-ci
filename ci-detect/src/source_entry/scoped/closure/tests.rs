mod affected;
mod capacity;
mod constructor_budget;
mod headers;
mod mirrors;
mod narrative;
mod proof_findings;
mod structured;

use super::*;
use crate::source_entry::{render::Diagnostic, scoped::Declaration, snapshot::Entry};

pub(super) fn scope(files: &[(&str, Option<&[u8]>)]) -> CheckedScope {
    let mut inputs = Inputs::default();
    put(&mut inputs.current, "Meta/FILEMAP.toml", Some(FILEMAP));
    put(&mut inputs.current, "Meta/domains.yaml", Some(DOMAINS));
    for &(path, bytes) in files {
        put(&mut inputs.current, path, bytes);
    }
    CheckedScope {
        policy: manifest::load(&inputs.current).unwrap(),
        inputs,
        plan: LeanPlan {
            targets: vec![],
            programs: vec![],
            definitions: IndexMap::new(),
            projection_affected: false,
        },
        files: IndexMap::new(),
        profile: None,
    }
}

fn no_scribe_source(_: &str) -> Result<[i32; 8]> {
    panic!("fixture has no Scribe source to count")
}

fn put(snapshot: &mut Snapshot, name: &str, body: Option<&[u8]>) {
    snapshot.files.insert(
        name.to_owned(),
        Entry {
            body: body.map(Into::into),
            identity: None,
            mode: "100644",
        },
    );
}

pub(super) fn with_delta<T>(
    paths: &[(&str, u8)],
    queries: Option<&[u8]>,
    run: impl FnOnce(DeltaRuleContext<'_>) -> T,
) -> T {
    use crate::source_entry::{git::PIN, materials::ENGINEERING};
    let mut current = Snapshot::default();
    let mut base = Snapshot::default();
    let mut changes = IndexMap::new();
    for &(path, kind) in paths {
        changes.insert(path.to_owned(), kind);
        if kind != 2 {
            put(&mut current, path, Some(b"now"));
        }
        if kind != 0 {
            put(
                &mut base,
                path,
                Some(if kind == 3 { b"now" } else { b"old" }),
            );
        }
    }
    put(&mut current, ENGINEERING, Some(br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":["Meta/tools-release.json"]}"#));
    put(&mut current, PIN, Some(b"physical"));
    if let Some(bytes) = queries {
        put(&mut current, "Library/queries.yaml", Some(bytes));
    }
    let profile = Profile::evaluate(&changes).unwrap();
    let ctx = DeltaRuleContext::create(
        profile.view(&changes),
        &current,
        &base,
        |_| true,
        Path::new("install/managed"),
    )
    .unwrap();
    run(ctx)
}

fn row() -> Module {
    let address = format!("sha256:{}", "a".repeat(64));
    Module {
        imports: vec!["Init".into()],
        declarations: vec![Declaration {
            name: "name".into(),
            name_key: "key".into(),
            kind: "theorem".into(),
            type_sha256: address.clone(),
            statement_id: address,
            include_in_statement: false,
            axioms: vec!["not-allowlisted".into()],
        }],
        protected: true,
        information_templates: None,
        information_registration_errors: None,
        refutation: None,
    }
}

#[test]
fn scoped_rows_precede_field_checks_and_unreported_sources_are_irrelevant() {
    let mut snapshot = Snapshot::default();
    put(&mut snapshot, "Reg/Missing.lean", None);
    let mut bad = row();
    bad.imports.push(" \t".into());
    assert!(
        validate(
            &snapshot,
            [("tools/Other.lean", &bad), ("D5/Z.txt", &bad)].into_iter()
        )
        .is_ok()
    );
    let path = "Reg/Check.lean";
    let fault = |s: &Snapshot| validate(s, [(path, &bad)].into_iter()).unwrap_err();
    assert_eq!(
        fault(&snapshot),
        "Lean environment report source is missing for Reg/Check.lean."
    );
    put(&mut snapshot, path, None);
    assert_eq!(
        fault(&snapshot),
        "Lean source bytes are unavailable for Reg/Check.lean."
    );
    put(&mut snapshot, path, Some(&[]));
    assert_eq!(
        fault(&snapshot),
        "Lean environment report is malformed for Reg/Check.lean."
    );
    assert!(validate(&snapshot, [(path, &row())].into_iter()).is_ok());
    assert!(validate(&snapshot, std::iter::empty()).is_ok());
}

#[test]
fn closure_validates_blank_fields_and_preserves_frozen_address_syntax() {
    let mut snapshot = Snapshot::default();
    let path = "Trureturing.lean";
    put(&mut snapshot, path, Some(b""));
    let check = |row: &Module| validate(&snapshot, [(path, row)].into_iter());
    let mut good = row();
    good.declarations[0].type_sha256.push('\n');
    good.declarations[0].statement_id.push('\n');
    assert!(check(&good).is_ok());
    for index in 0..6 {
        let mut bad = row();
        let d = &mut bad.declarations[0];
        match index {
            0 => d.name.clear(),
            1 => d.name_key = "\u{a0}".into(),
            2 => d.kind = "\u{2028} ".into(),
            3 => d.type_sha256.push_str("\n\n"),
            4 => d.statement_id.make_ascii_uppercase(),
            _ => d.axioms.push("\u{85}".into()),
        }
        assert_eq!(
            check(&bad).unwrap_err(),
            "Lean environment report is malformed for Trureturing.lean."
        );
    }
}

const DOMAINS: &[u8] = b"domains:\n  A:\n    stratum: S2\n    definition: text\n";
const FILEMAP: &[u8] = br#"schema_version=6
files=[{pattern="**",kind="truth",admission_plane="content",produced_by="none",consumed_by=["Lean"],verified_by=["lean-build"],artifact_id="none",runtime_disposition="committed-source"}]
residence_policy={case_id="X",desired="x",known_violation_count=0,status="x"}
evidence.artifact_kinds.txt={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#;

fn registered_path_scope() -> CheckedScope {
    let mut map = String::from(
        r#"schema_version=6
residence_policy={case_id="TEST",desired="data-must-live-outside-tools",known_violation_count=0,status="closed"}
evidence.artifact_kinds.json={profile="structured-json",selectors=["check","legacy","quote","result","run"],path_selectors=["experiments","formal","kernels","special"]}
"#,
    );
    for (pattern, kind) in [
        ("Blueprint/**", "program"),
        ("D5/**", "program"),
        ("Evidence/**", "program"),
        ("Golden/**", "program"),
        ("Library/**", "program"),
        ("Makefile", "program"),
        ("Meta/FILEMAP.*.toml", "data"),
        ("Meta/FILEMAP.toml", "data"),
        ("Meta/domains.yaml", "data"),
        ("tools/**", "program"),
    ] {
        map.push_str(&format!(
            r#"[[files]]
pattern="{pattern}"
kind="{kind}"
admission_plane="judge"
produced_by="none"
consumed_by=["reader"]
verified_by=["repository-policy"]
artifact_id="none"
runtime_disposition="committed-source"
"#
        ));
    }
    scope(&[
        ("Meta/FILEMAP.toml", Some(map.as_bytes())),
        (
            "Meta/domains.yaml",
            Some(b"domains:\n  Carrier:\n    stratum: S0\n    definition: The golden integer carrier.\n"),
        ),
    ])
}

fn reject_registered_path(scope: &mut CheckedScope, path: &str, rule: i32, message: &str) {
    use crate::source_entry::rules;

    let policy = &scope.policy;
    assert_eq!(policy.lookup(path).1, 1, "{path}");
    assert!(!rules::valid_path(path, policy).unwrap(), "{path}");
    assert!(!rules::resolved(path, policy).unwrap(), "{path}");
    let current = &mut scope.inputs.current;
    put(current, path, Some(b""));
    let rows = rules::path_findings(current, policy).unwrap();
    let [row] = rows.as_slice() else {
        panic!("{path}: {rows:?}");
    };
    assert_eq!((row.rule, row.severity, row.effect), (rule, 2, 1), "{path}");
    let title = if rule == 0 {
        "Repository entry shape"
    } else {
        "Machine field and GID grammar"
    };
    assert_eq!(row.title, title, "{path}");
    assert_eq!(row.path.0, Some(path.encode_utf16().collect()));
    assert_eq!(
        row.message.0,
        Some(message.encode_utf16().collect()),
        "{path}"
    );
    current.files.shift_remove(path).unwrap();
    assert!(rules::path_findings(current, policy).unwrap().is_empty());
}

#[test]
fn registered_formal_and_evidence_coordinates_round_trip_but_definitions_have_no_gid() {
    use crate::{gid, source_entry::rules};

    let mut scope = registered_path_scope();
    for (path, expected) in [
        (
            "D5/S0/Carrier/Algebra/Ring.lean",
            "D5/S0/Carrier/Algebra/Ring",
        ),
        (
            "Evidence/D5/S0/Carrier/Algebra/Ring.result.json",
            "D5/E/S0/Carrier/Algebra/Ring.result--json",
        ),
        (
            "D5/S0/Carrier/Algebra/Graded/Ring.lean",
            "D5/S0/Carrier/Algebra/Graded/Ring",
        ),
        (
            "Evidence/D5/S0/Carrier/Algebra/Graded/Ring.result.json",
            "D5/E/S0/Carrier/Algebra/Graded/Ring.result--json",
        ),
    ] {
        assert_eq!(scope.policy.lookup(path).1, 1, "{path}");
        assert!(rules::resolved(path, &scope.policy).unwrap(), "{path}");
        assert_eq!(gid::resolved_gid(path).as_deref(), Some(expected));
        assert_eq!(gid::target_path(expected).as_deref(), Some(path));
        put(&mut scope.inputs.current, path, Some(b""));
    }
    for path in [
        "Blueprint/D5/S0/Carrier/Algebra/Ring.scribe.cs",
        "Blueprint/D5/S1/Digit/Raw.scribe.cs",
    ] {
        assert_eq!(scope.policy.lookup(path).1, 1, "{path}");
        assert!(rules::valid_path(path, &scope.policy).unwrap(), "{path}");
        assert!(!rules::resolved(path, &scope.policy).unwrap(), "{path}");
        assert_eq!(gid::resolved_gid(path), None, "{path}");
        put(&mut scope.inputs.current, path, Some(b""));
    }
    reject_registered_path(
        &mut scope,
        "D5/S0/Carrier/Algebra/Algebra/Ring.lean",
        0,
        "noncanonical formal artifact: formal address must be Sn/Domain[/SubDomain...]/Module or X_Zone/Module",
    );
    let library = "Library/Unknown/sample2026paper.md";
    assert_eq!(
        gid::resolved_gid(library).as_deref(),
        Some("D5/L/Unknown/sample2026paper")
    );
    reject_registered_path(
        &mut scope,
        library,
        15,
        "path is outside the FILEMAP Evidence policy or controlled domain vocabulary",
    );
    reject_registered_path(
        &mut scope,
        "Blueprint/D5/S1/Digit/raw.scribe.cs",
        0,
        "noncanonical Blueprint artifact: path is not a canonical semantic artifact",
    );
}

#[test]
fn registered_golden_residences_reject_noncanonical_neighbors() {
    use crate::{gid, source_entry::rules};

    let mut scope = registered_path_scope();
    for path in [
        "tools/TestSupport/StrataLint.ConfigurationTestSupport/TestFileMap.cs",
        "Golden/Projection/x.json",
        "Golden/Frozen/state/D5/S0/Carrier/Ring.lean.json",
    ] {
        assert_eq!(scope.policy.lookup(path).1, 1, "{path}");
        assert!(rules::valid_path(path, &scope.policy).unwrap(), "{path}");
        assert_eq!(gid::resolved_gid(path), None, "{path}");
        put(&mut scope.inputs.current, path, Some(b""));
    }
    for path in [
        "Golden/other.toml",
        "Golden/values-kernels.toml",
        "Golden/Other/x.json",
        "Golden/Projection/nested/x.json",
        "Golden/Projection/x.toml",
        "Golden/Projection/.json",
        "Golden/Projection/bad.name.json",
        "Golden/Projection/bad+name.json",
        "Golden/Projection/café.json",
        "Golden/Frozen/other/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.json",
        "Golden/Frozen/state/D5/S0/Carrier/Ring.json",
    ] {
        assert_eq!(gid::resolved_gid(path), None, "{path}");
        reject_registered_path(&mut scope, path, 0, "unknown top-level artifact");
    }
}

#[test]
fn registered_gate_makefile_and_filemap_each_trigger_protected_verification() {
    use crate::{gid, source_entry::rules};

    let scope = registered_path_scope();
    for path in [
        "tools/scripts/local-harness-gate.sh",
        "Makefile",
        "Meta/FILEMAP.toml",
    ] {
        assert_eq!(scope.policy.lookup(path).1, 1, "{path}");
        assert!(rules::valid_path(path, &scope.policy).unwrap(), "{path}");
        assert_eq!(gid::resolved_gid(path), None, "{path}");
        let changes = IndexMap::from([(path.to_owned(), 1)]);
        let profile = Profile::evaluate(&changes).unwrap();
        let delta = profile.view(&changes);
        assert_eq!(delta.protected().unwrap(), [path]);
        assert!(delta.bootstrap_affected().unwrap());
        assert_eq!(
            delta.bootstrap_findings().unwrap(),
            [(path, "protected-surface change detected (SL-022)")]
        );
    }
    let changes = IndexMap::from([("D5/S0/Carrier/Algebra/Ring.lean".to_owned(), 1)]);
    let profile = Profile::evaluate(&changes).unwrap();
    let delta = profile.view(&changes);
    assert!(delta.protected().is_none());
    assert!(!delta.bootstrap_affected().unwrap());
    assert!(delta.bootstrap_findings().unwrap().is_empty());
}

#[test]
fn release_failure_keeps_plane_observations_and_never_replaces_a_refusal() {
    let mut inputs = Inputs::default();
    for mixed in [false, true] {
        if mixed {
            inputs.observations.push(Diagnostic {
                rule: 29,
                title: "Admission plane partition".into(),
                severity: 1,
                effect: 0,
                path: "Meta/FILEMAP.toml".into(),
                message: "mixed".into(),
            });
        }
        for exit in 0..=3 {
            for release in [0, 2] {
                let output = Output {
                    exit,
                    stdout: b"catalog".to_vec(),
                    stderr: "first".into(),
                };
                let result = inputs.after_release(output, release);
                if release != 0 && matches!(exit, 0 | 3) {
                    assert_eq!(result.exit, 2);
                    assert_eq!(
                        result.stderr,
                        "INFRASTRUCTURE_FAILURE Scribe session release failed\n"
                    );
                    assert_eq!(result.stdout, inputs.failure("later".into()).stdout);
                    assert_eq!(
                        String::from_utf8_lossy(&result.stdout).contains("SL-029"),
                        mixed
                    );
                } else {
                    assert_eq!(result.exit, exit);
                    assert_eq!(result.stdout, b"catalog");
                    assert_eq!(result.stderr, "first");
                }
            }
        }
    }
}

#[test]
fn current_policy_precedes_lean_and_both_keep_plane_observations() {
    let mut inputs = Inputs::default();
    inputs.observations.push(Diagnostic {
        rule: 29,
        title: "Admission plane partition".into(),
        severity: 1,
        effect: 0,
        path: "Meta/FILEMAP.toml".into(),
        message: "mixed".into(),
    });
    let report = row();
    let check = |inputs: &Inputs| check_policy(inputs, [("D5/M.lean", &report)].into_iter());
    let policy = check(&inputs).err().unwrap();
    assert_eq!(policy.exit, 2);
    assert!(String::from_utf8_lossy(&policy.stdout).contains("SL-029"));
    assert_eq!(
        policy.stderr,
        "INFRASTRUCTURE_FAILURE current snapshot lacks Meta/domains.yaml\n"
    );
    put(&mut inputs.current, "Meta/FILEMAP.toml", Some(FILEMAP));
    put(
        &mut inputs.current,
        "Meta/domains.yaml",
        Some(b"domains: {A: {stratum: S2, definition: text}}"),
    );
    let closure = check(&inputs).err().unwrap();
    assert_eq!(closure.exit, 2);
    assert_eq!(closure.stdout, policy.stdout);
    assert_eq!(
        closure.stderr,
        "INFRASTRUCTURE_FAILURE Lean environment report source is missing for D5/M.lean.\n"
    );
    put(&mut inputs.current, "D5/M.lean", Some(b"prelude\n"));
    let policy = check(&inputs).ok().unwrap();
    assert_eq!(policy.lookup("D5/M.lean").1, 1);
}

// The host may have installed either projection program. Exercise local
// callbacks in a child without changing the environment of sibling tests.
fn rerun_without_installed_projection() -> bool {
    const CURRENT: &str = "TRURETURING_SCRIBE_PROJECTION";
    const DELTA: &str = "TRURETURING_DELTA_SCRIBE_PROJECTION";
    if std::env::var_os(CURRENT).is_none() && std::env::var_os(DELTA).is_none() {
        return false;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", std::thread::current().name().unwrap()])
        .env_remove(CURRENT)
        .env_remove(DELTA)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && log.contains("1 passed"),
        "{log}{}",
        String::from_utf8_lossy(&child.stderr)
    );
    true
}

#[test]
fn empty_scope_reads_no_reports_and_preserves_planning_failure_order() {
    use std::{ffi::OsString, fs, process::Command};
    if rerun_without_installed_projection() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    git(&["init", "-q", "--object-format=sha1"]);
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/FILEMAP.toml"), FILEMAP).unwrap();
    fs::write(root.join("Meta/domains.yaml"), DOMAINS).unwrap();
    git(&["add", "--", "Meta"]);
    let changes = root.join(".git/changes");
    fs::write(&changes, []).unwrap();
    let args = [
        OsString::from("check-current"),
        OsString::from("--changed-paths-from"),
        changes.into_os_string(),
    ];
    let mut opts = crate::source_entry::scoped::parse(&args).unwrap();
    let reports = root.join(".git/reports");
    opts.reports = Some(&reports);
    let run = |fail| {
        opts.check_scope(
            root,
            root,
            None,
            |inputs, paths| {
                assert!(inputs.paths.is_empty() && paths.is_empty());
                if fail {
                    Err("selection failed".into())
                } else {
                    Ok(IndexMap::new())
                }
            },
            |_| Ok(false),
            |_| panic!("unaffected projection"),
        )
    };
    assert_eq!(
        run(true).err().unwrap().stderr,
        "INFRASTRUCTURE_FAILURE selection failed\n"
    );
    assert!(
        run(false)
            .err()
            .unwrap()
            .stderr
            .contains("Could not find file")
    );
    fs::write(&reports, []).unwrap();
    let scope = run(false).unwrap_or_else(|o| panic!("{}", o.stderr));
    assert!(scope.plan().targets.is_empty() && scope.files().is_empty());
    assert!(scope.inputs().paths.is_empty());
    assert_eq!(scope.inputs().root, root);
    assert_eq!(scope.policy().lookup("x").1, 1);

    // Exercise the real path pre-pass against the validated snapshot.
    // The verifier sees the read snapshot even after the checkout changes.
    fs::write(root.join("Meta/domains.yaml"), b"bad").unwrap();
    let mut verified = false;
    let output = scope.run(
        &root.join("managed"),
        |request| {
            verified = true;
            assert!(request.selected.is_empty() && !request.projection_affected);
            assert!(request.report.is_empty() && request.changes().is_empty());
            assert_eq!(
                request
                    .snapshot()
                    .find(|(p, _)| *p == "Meta/domains.yaml")
                    .unwrap()
                    .1,
                Some(DOMAINS)
            );
            Ok(&[])
        },
        no_scribe_source,
        |_| panic!("delta syntax"),
    );
    assert!(verified);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["deferred"].as_array().unwrap().len(), 4);
    assert_eq!(json["executed"].as_array().unwrap().len(), 16);
    assert_eq!(json["skipped"].as_array().unwrap().len(), 7);
}

#[test]
fn only_delta_checks_project_registration_after_a_successful_closure() {
    use std::{fs, process::Command};
    if rerun_without_installed_projection() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    };
    git(&["init", "-q", "--object-format=sha1"]);
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/FILEMAP.toml"), FILEMAP).unwrap();
    fs::write(
        root.join("Meta/domains.yaml"),
        b"domains: {A: {stratum: S2, definition: text}}",
    )
    .unwrap();
    git(&["add", "--", "Meta"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgSign=false",
        "commit",
        "-qm",
        "protected",
    ]);
    let base = git(&["rev-parse", "HEAD"]);
    let changes = root.join(".git/changes");
    fs::write(&changes, []).unwrap();
    let run = |delta| {
        let options = Options {
            delta,
            manifest: &changes,
            reports: None,
            base: Some(base.as_str().into()),
            installed_handoff: false,
        };
        options.check_scope(
            root,
            root,
            None,
            |_, _| Ok(IndexMap::new()),
            |_| Ok(false),
            |_| Ok(vec![]),
        )
    };
    let check = |delta| run(delta).unwrap_or_else(|o| panic!("{}", o.stderr));
    assert!(check(false).delta().is_none());
    assert!(check(false).delta_context(root).ok().unwrap().is_none());
    let o = run(true).err().unwrap();
    assert_eq!(o.exit, 2);
    assert_eq!(
        o.stderr,
        "INFRASTRUCTURE_FAILURE missing engineering project registration: Meta/engineering-projects.json\n"
    );
    fs::write(
        root.join("Meta/engineering-projects.json"),
        br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":[]}"#,
    )
    .unwrap();
    git(&["add", "--", "Meta"]);
    let stale = run(true).err().unwrap();
    assert!(stale.stderr.contains("changed-path manifest differs"));
    fs::write(&changes, b"Meta/engineering-projects.json\0").unwrap();
    assert!(check(true).delta().unwrap().protected().is_none());

    // --find-copies-harder sees a protected source even though the caller
    // must supply only the destination and the new registration.
    fs::copy(root.join("Meta/domains.yaml"), root.join("Notes.txt")).unwrap();
    git(&["add", "--", "Notes.txt"]);
    fs::write(&changes, b"Notes.txt\0Meta/engineering-projects.json\0").unwrap();
    let scope = check(true);
    let scribe = TestScribe::default();
    let checked = Options {
        delta: true,
        manifest: &changes,
        reports: None,
        base: Some(base.as_str().into()),
        installed_handoff: false,
    }
    .check_with_scribe(root, root, None, &scribe);
    assert_eq!(
        scribe.calls.into_inner(),
        ["select", "projection", "fixtures"]
    );
    let out = scope.run(
        root,
        |_| panic!("delta called VerifyScoped"),
        no_scribe_source,
        |_| panic!("no narrative"),
    );
    assert_eq!(
        (checked.exit, &checked.stdout, &checked.stderr),
        (out.exit, &out.stdout, &out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("SL-022"),
        "{}",
        out.stderr
    );
    let context = scope
        .delta_context(root)
        .unwrap_or_else(|o| panic!("{}", o.stderr))
        .unwrap();
    assert!(context.implementation_changed());
    assert!(context.base_fact_affected("unrelated"));
    assert!(!context.module_state_affected());
    let delta = context.changes();
    assert_eq!(
        scope.inputs().paths,
        ["Notes.txt", "Meta/engineering-projects.json"]
    );
    assert_eq!(
        delta.rule_inputs().collect::<Vec<_>>(),
        [
            ("Meta/domains.yaml", 3),
            ("Meta/engineering-projects.json", 0),
            ("Notes.txt", 0)
        ]
    );
    assert_eq!(delta.protected().unwrap(), ["Meta/domains.yaml"]);
    assert!(delta.bootstrap_affected().unwrap());
    assert_eq!(
        delta.bootstrap_findings().unwrap(),
        [(
            "Meta/domains.yaml",
            "protected-surface change detected (SL-022)"
        )]
    );
    assert!(check(false).delta().is_none());
    fs::write(root.join("Notes.txt"), b"no longer a copy").unwrap();
    git(&["add", "--", "Notes.txt"]);
    assert!(check(true).delta().unwrap().protected().is_none());

    // A pure copy from a registered file triggers the implementation
    // recheck even though the caller supplies only the destination.
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgSign=false",
        "commit",
        "-qm",
        "registered",
    ]);
    let base = git(&["rev-parse", "HEAD"]);
    let options = Options {
        delta: true,
        manifest: &changes,
        reports: None,
        base: Some(base.as_str().into()),
        installed_handoff: false,
    };
    fs::write(&changes, b"New.txt\0").unwrap();
    for copy in [false, true, false] {
        if copy {
            fs::copy(
                root.join("Meta/engineering-projects.json"),
                root.join("New.txt"),
            )
            .unwrap();
        } else {
            fs::write(root.join("New.txt"), b"new text").unwrap();
        }
        git(&["add", "--", "New.txt"]);
        let scope = options
            .check_scope(
                root,
                root,
                None,
                |_, _| Ok(IndexMap::new()),
                |_| Ok(false),
                |_| Ok(vec![]),
            )
            .unwrap_or_else(|o| panic!("{}", o.stderr));
        let context = scope
            .delta_context(root)
            .unwrap_or_else(|o| panic!("{}", o.stderr))
            .unwrap();
        assert_eq!(context.implementation_changed(), copy);
        assert!(context.base_fact_affected("New.txt"));
        assert_eq!(context.base_fact_affected("unrelated"), copy);
    }
}

#[test]
fn changed_input_order_uses_current_presence_before_registration() {
    let owner = "D5/Module_A.lean";
    let frozen = "Golden/Frozen/state/D5/Module_A.lean.json";
    let changes = [
        ("D5/Copied.lean".to_owned(), 3),
        ("Golden/Frozen/state/D5/bad.lean.json".into(), 0),
        (frozen.into(), 1),
        ("Reg/A.lean".into(), 0),
    ]
    .into();
    let profile = Profile::evaluate(&changes).unwrap();
    let baseline = Snapshot::default();
    let mut current = Snapshot::default();
    for path in changes
        .keys()
        .map(String::as_str)
        .chain([owner, "D5/bad.lean"])
    {
        put(&mut current, path, None);
    }
    let failure = |current: &Snapshot, keys: &[&str]| {
        DeltaRuleContext::create(
            profile.view(&changes),
            current,
            &baseline,
            |path| keys.contains(&path),
            Path::new("install/managed"),
        )
        .err()
        .unwrap()
    };
    let missing = |path| format!("scoped Lean evidence is missing for changed input {path}");
    assert_eq!(failure(&current, &[]), missing(frozen));
    assert_eq!(failure(&current, &[owner]), missing("Reg/A.lean"));
    current.files.shift_remove(owner);
    assert_eq!(failure(&current, &[]), missing("Reg/A.lean"));
    put(&mut current, owner, None);
    current.files.shift_remove(frozen);
    assert_eq!(failure(&current, &[]), missing("Reg/A.lean"));
    assert_eq!(
        failure(&current, &["Reg/A.lean"]),
        "missing engineering project registration: Meta/engineering-projects.json"
    );
}

#[test]
fn physical_pin_selects_the_registry_but_is_not_implementation_input() {
    use crate::source_entry::{git::PIN, materials::ENGINEERING};
    let binding = "Meta/ReportProducers/source-rule-build-inputs.json";
    let mut current = Snapshot::default();
    put(&mut current, ENGINEERING, Some(br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":["Meta/tools-release.json"]}"#));
    put(&mut current, PIN, Some(b"pin"));
    current.inventory.insert(binding.into(), None);
    let changes = [(PIN.to_owned(), 1)].into();
    let profile = Profile::evaluate(&changes).unwrap();
    let baseline = Snapshot::default();
    let create = || {
        DeltaRuleContext::create(
            profile.view(&changes),
            &current,
            &baseline,
            |_| false,
            Path::new("install/managed"),
        )
    };
    let context = create().unwrap();
    assert!(context.registered_inputs().contains(PIN));
    assert!(context.registered_inputs().contains(ENGINEERING));
    assert!(!context.implementation_changed());
    assert!(context.base_fact_affected(PIN));
    assert!(!context.base_fact_affected("meta/tools-release.json"));
    current.files.shift_remove(PIN);
    assert_eq!(
        DeltaRuleContext::create(
            profile.view(&changes),
            &current,
            &baseline,
            |_| false,
            Path::new("install/managed")
        )
        .err()
        .unwrap(),
        format!("invalid protected rule build input binding: {binding}")
    );
}

#[test]
fn protected_registration_never_substitutes_an_unread_file() {
    use crate::source_entry::materials::{ENGINEERING, build_inputs};
    let binding = "Meta/ReportProducers/source-rule-build-inputs.json";
    let profile = "Meta/current-admission/mise.toml";
    let path = "tools/Architecture/BannedSymbols.txt";
    let mut current = Snapshot::default();
    let dir = tempfile::tempdir().unwrap();
    let read = |snapshot: &Snapshot| build_inputs(snapshot, &dir.path().join("managed"));
    put(
        &mut current,
        binding,
        Some(br#"{"schema":"source-rule-build-inputs-v1"}"#),
    );
    current.inventory.insert(binding.into(), None);
    put(&mut current, ENGINEERING, None);
    assert_eq!(
        read(&current).unwrap_err(),
        format!("missing engineering project registration: {ENGINEERING}")
    );
    put(&mut current, ENGINEERING, Some(br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":["tools/Architecture/BannedSymbols.txt"]}"#));
    current
        .inventory
        .insert(profile.into(), Some("100644".into()));
    put(&mut current, profile, Some(b"profile"));
    current.files[profile].mode = "120000";
    assert_eq!(
        read(&current).unwrap_err(),
        format!("registered admission profile is absent or not a tracked regular file: {profile}")
    );
    put(&mut current, profile, Some(b"profile"));
    put(&mut current, path, None);
    assert_eq!(
        read(&current).unwrap_err(),
        format!("registered rule build input is absent: {path} (registration {ENGINEERING})")
    );
    put(&mut current, path, Some(b""));
    assert!(read(&current).unwrap().contains(path));
}

#[test]
fn module_state_requires_a_new_d5_addition_even_when_implementation_changes() {
    use crate::source_entry::materials::ENGINEERING;
    let path = "D5/X_Frontier/New.lean";
    let mut current = Snapshot::default();
    put(
        &mut current,
        ENGINEERING,
        Some(br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":[]}"#),
    );
    put(&mut current, path, Some(b""));
    for (kind, existed, hit) in [
        (0, false, true),
        (0, true, false),
        (1, false, false),
        (3, false, false),
    ] {
        let mut base = Snapshot::default();
        if existed {
            put(&mut base, path, None);
        }
        let changes = [(ENGINEERING.to_owned(), 3), (path.to_owned(), kind)].into();
        let profile = Profile::evaluate(&changes).unwrap();
        let context = DeltaRuleContext::create(
            profile.view(&changes),
            &current,
            &base,
            |key| key == path,
            Path::new("install/managed"),
        )
        .unwrap();
        assert!(context.implementation_changed());
        assert_eq!(context.module_state_affected(), hit);
    }
}

#[test]
fn registration_import_direction_reads_base_first_and_propagates_the_reg_failure() {
    use crate::source_entry::{git::PIN, materials::ENGINEERING};
    let mut current = Snapshot::default();
    put(&mut current, ENGINEERING, Some(br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":["Meta/tools-release.json"]}"#));
    put(&mut current, PIN, Some(b"physical"));
    let path = "D5/S1/A.lean";
    let changes = IndexMap::from([(path.to_owned(), 2)]);
    let profile = Profile::evaluate(&changes).unwrap();
    let root = tempfile::tempdir().unwrap();
    put(
        &mut current,
        "Reg/lakefile.toml",
        Some(b"[[lean_lib]]\nname='R'"),
    );
    put(
        &mut current,
        "Reg/R.lean",
        Some(b"import LeanInformationAudit.X"),
    );
    let check = |bytes: &[u8], fail: bool| {
        let mut base = Snapshot::default();
        put(&mut base, path, Some(bytes));
        if fail {
            put(
                &mut base,
                "Reg/lakefile.toml",
                Some(b"[[lean_lib]]\nname='R'"),
            );
            put(
                &mut base,
                "Reg/R.lean",
                Some(b"import LeanInformationAuditInterface.Model"),
            );
            put(
                &mut base,
                ".config/mise/conf.d/reg-interface.toml",
                Some(b""),
            );
            put(&mut base, "Reg/lake-manifest.json", Some(b"null"));
        }
        let ctx = DeltaRuleContext::create(
            profile.view(&changes),
            &current,
            &base,
            |_| false,
            Path::new("install/managed"),
        )
        .unwrap();
        ctx.registration_import_direction(&IndexMap::new(), root.path(), root.path())
    };
    assert_eq!(
        check(b"import Reg.A /-", true).unwrap_err(),
        "Lean block comment is unterminated."
    );
    let valid = b"public meta import all \xc2\xabReg\xc2\xbb.A\nimport Reg.A\ndef x := /-";
    assert_eq!(
        check(valid, true).unwrap_err(),
        "The requested operation requires an element of type 'Object', but the target element has type 'Null'."
    );
    let rows = check(valid, false).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].effect, Some(0));
    assert_eq!(
        String::from_utf16(rows[0].message.as_ref().unwrap()).unwrap(),
        "registration import debt: base=1, candidate=0"
    );
    assert_eq!(
        String::from_utf16(rows[1].message.as_ref().unwrap()).unwrap(),
        "REG-IMPLEMENTATION: forbidden dependency import:LeanInformationAudit.X"
    );
}

#[test]
fn scribe_sees_deleted_index_entries_and_untracked_files_before_and_after_planning() {
    use crate::source_entry::git::PIN;
    let analyzer = "tools/Architecture/BannedSymbols.txt";
    let definition = "Blueprint/A.scribe.cs";
    let mut scope = scope(&[
        (definition, Some(b"definition")),
        (analyzer, Some(b"local")),
    ]);
    scope.inputs.paths.push(PIN.into());
    scope.plan.definitions.insert(definition.into(), vec![]);
    for pin_mode in [Some("100644"), None, Some("100755")] {
        scope.inputs.current.inventory = IndexMap::from([
            (PIN.into(), pin_mode.map(str::to_owned)),
            (definition.into(), Some("100644".into())),
            (analyzer.into(), None),
        ]);
        let inputs = scope.inputs();
        let expected = [
            (PIN, pin_mode),
            (definition, Some("100644")),
            (analyzer, None),
        ];
        assert!(inputs.index_modes().eq(expected));
        assert!(!inputs.snapshot().any(|(path, _)| path == PIN));
        let out = scope.run(
            Path::new("install/managed"),
            |request| {
                assert_eq!(request.selected, [definition]);
                assert_eq!(request.changes(), [PIN]);
                assert!(request.index_modes().eq(expected));
                assert!(request.snapshot().eq(inputs.snapshot()));
                assert_eq!(
                    request.snapshot().last(),
                    Some((analyzer, Some(&b"local"[..])))
                );
                Err(ScribeFailure::Infrastructure("SDK unavailable".into()))
            },
            |_| panic!("rules after SDK failure"),
            |_| panic!("unexpected delta"),
        );
        assert_eq!(out.exit, 2);
        assert_eq!(out.stderr, "INFRASTRUCTURE_FAILURE SDK unavailable\n");
    }
}

#[test]
fn verify_even_when_only_the_projection_changed_and_stop_before_rules() {
    let mut scope = scope(&[("Blueprint/A.scribe.cs", Some(b"bad")), ("missing", None)]);
    scope.plan.projection_affected = true;
    scope.plan.targets.push("D5.M".into());
    scope.inputs.paths.push("Blueprint/gone.md".into());
    scope.files.insert(
        "D5/M.lean".into(),
        AuthenticatedModule::duplicate_fixture("D5/M.lean", vec![]),
    );
    for expected in [
        vec![],
        vec!["Blueprint/A.scribe.cs", "Blueprint/B.scribe.cs"],
    ] {
        scope.plan.definitions = expected.iter().map(|s| (s.to_string(), vec![])).collect();
        let out = scope.run(
            Path::new("install/managed"),
            |request| {
                assert!(request.projection_affected);
                assert_eq!(request.selected, expected);
                assert_eq!(request.changes(), ["Blueprint/gone.md"]);
                assert!(std::ptr::eq(request.report, scope.files()));
                assert_eq!(request.snapshot().last(), Some(("missing", None)));
                Err(ScribeFailure::Rejected("projection".into()))
            },
            |_| panic!("current rules after rejection"),
            |_| panic!("delta syntax"),
        );
        assert_eq!(out.exit, 1);
        assert!(out.stdout.is_empty());
        assert_eq!(out.stderr, "projection\n");
    }
}

#[derive(Default)]
struct TestScribe {
    calls: std::cell::RefCell<Vec<&'static str>>,
    reject: bool,
}

impl ScopedScribe for TestScribe {
    fn select(
        &self,
        inputs: &Inputs,
        _: &IndexSet<String>,
    ) -> Result<IndexMap<String, Vec<String>>> {
        self.calls.borrow_mut().push("select");
        assert!(inputs.snapshot().any(|(p, _)| p == "Meta/domains.yaml"));
        Ok(IndexMap::new())
    }

    fn projection_affected(&self) -> Result<bool> {
        self.calls.borrow_mut().push("projection");
        Ok(true)
    }

    fn fixture_roots(&self) -> Result<Vec<String>> {
        self.calls.borrow_mut().push("fixtures");
        Ok(vec![])
    }

    fn verify(
        &self,
        request: Verification<'_>,
    ) -> std::result::Result<Vec<ScribeEmission>, ScribeFailure> {
        self.calls.borrow_mut().push("verify");
        assert!(request.projection_affected && request.selected.is_empty());
        assert!(request.report.is_empty());
        if self.reject {
            return Err(ScribeFailure::Rejected("projection rejected".into()));
        }
        Ok(vec![ScribeEmission {
            node_id: vec![65, 0xd800],
            definition_path: "Blueprint/owned.scribe.cs".encode_utf16().collect(),
            kind: Some("lemma".encode_utf16().collect()),
            has_valid_latex: true,
            formula_provenance: None,
            projection_failure_reason: None,
        }])
    }

    fn count(&self, source: &str) -> Result<[i32; 8]> {
        self.calls.borrow_mut().push("count");
        assert_eq!(source, "captured");
        Ok([0; 8])
    }

    fn scan(&self, _: &str) -> Result<Vec<Vec<u16>>> {
        panic!("no narrative")
    }
}

#[test]
fn installed_session_checks_retired_inspector_before_scribe_without_changing_the_caller() {
    use crate::{report_sources::REGISTRATIONS, source_entry::git::PIN};
    use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};

    const HANDOFF: &str = "TRURETURING_NATIVE_INSPECTOR_HANDOFF";
    const CONTENT: &str = "TRURETURING_SCRIBE_CONTENT";
    // Isolate the caller's settings from other tests in the same process.
    if env::var_os(CONTENT).as_deref() != Some("test-inspector-reader".as_ref()) {
        for setting in [None, Some("0"), Some("1")] {
            let mut child = Command::new(env::current_exe().unwrap());
            child
                .args(["--exact", std::thread::current().name().unwrap()])
                .env(CONTENT, "test-inspector-reader")
                .env_remove(HANDOFF)
                .env_remove("TRURETURING_SCRIBE_PROJECTION");
            if let Some(value) = setting {
                child.env(HANDOFF, value);
            }
            let output = child.output().unwrap();
            let log = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && log.contains("1 passed"),
                "{setting:?}: {log}{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q", "--object-format=sha1"]);
    for path in REGISTRATIONS {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, b"{}").unwrap();
    }
    // The malformed binding only fails when the handoff tries to read it.
    fs::write(root.join(REGISTRATIONS[2]), b"{").unwrap();
    fs::write(root.join("Meta/FILEMAP.toml"), FILEMAP).unwrap();
    fs::write(root.join("Meta/domains.yaml"), DOMAINS).unwrap();
    fs::write(
        root.join(PIN),
        format!(r#"{{"sha256":"{}"}}"#, "ab".repeat(32)),
    )
    .unwrap();
    git(&["add", "-f", "."]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgSign=false",
        "commit",
        "-qm",
        "baseline",
    ]);
    let base = git(&["rev-parse", "HEAD"]);
    git(&["rm", "-q", PIN]);
    let managed = root.join(".git/managed");
    fs::create_dir(&managed).unwrap();
    let selector = managed.join("tools-release-members");
    fs::write(
        &selector,
        b"#!/bin/sh\necho tools/lean-inspector/Example.lean\n",
    )
    .unwrap();
    fs::set_permissions(selector, fs::Permissions::from_mode(0o700)).unwrap();
    let changes = root.join(".git/changes");
    fs::write(&changes, format!("{PIN}\0")).unwrap();
    let args = [
        "check-current",
        "--scope-base",
        &base,
        "--changed-paths-from",
        changes.to_str().unwrap(),
    ]
    .map(std::ffi::OsString::from);
    let options = crate::source_entry::scoped::parse(&args).unwrap();
    let before = env::var_os(HANDOFF);
    let scribe = TestScribe {
        reject: true,
        ..Default::default()
    };
    let output = options.check_with_scribe(root, &managed, None, &scribe);
    assert_eq!(output.exit, 2, "{}", output.stderr);
    assert!(
        output.stderr.contains("Expected depth to be zero"),
        "{}",
        output.stderr
    );
    assert!(scribe.calls.into_inner().is_empty());
    assert_eq!(env::var_os(HANDOFF), before);
    let lower = options.read_repository(root, &managed);
    if before.as_deref() == Some("1".as_ref()) {
        assert_eq!(lower.err().unwrap().stderr, output.stderr);
    } else {
        assert!(lower.is_ok_and(|inputs| inputs.unchanged_inspector.is_empty()));
    }
}

#[test]
fn one_scribe_session_owns_records_only_after_successful_verification() {
    use std::{fs, process::Command};
    if rerun_without_installed_projection() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(
        Command::new("git")
            .current_dir(root)
            .args(["init", "-q", "--object-format=sha1"])
            .status()
            .unwrap()
            .success()
    );
    fs::create_dir(root.join("Meta")).unwrap();
    fs::write(root.join("Meta/FILEMAP.toml"), FILEMAP).unwrap();
    fs::write(root.join("Meta/domains.yaml"), DOMAINS).unwrap();
    fs::create_dir(root.join("Blueprint")).unwrap();
    fs::write(root.join("Blueprint/Z.scribe.cs"), b"captured").unwrap();
    let manifest = root.join(".git/changes");
    fs::write(&manifest, []).unwrap();
    let reports = root.join(".git/reports");
    let options = Options {
        delta: false,
        manifest: &manifest,
        reports: Some(&reports),
        base: None,
        installed_handoff: false,
    };
    for (missing, reject) in [(true, false), (false, false), (false, true), (false, false)] {
        if !missing {
            fs::write(&reports, []).unwrap();
        }
        let scribe = TestScribe {
            reject,
            ..Default::default()
        };
        let out = options.check_with_scribe(root, root, Some(root), &scribe);
        let mut expected = vec!["select", "projection", "fixtures"];
        if missing {
            assert_eq!(out.exit, 2);
            assert!(out.stderr.contains("Could not find file"), "{}", out.stderr);
        } else if reject {
            expected.push("verify");
            assert_eq!(out.exit, 1);
            assert_eq!(out.stderr, "projection rejected\n");
        } else {
            expected.extend(["verify", "count"]);
            assert_eq!(out.exit, 1, "{}", out.stderr);
            let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            assert!(
                v["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["RuleId"]["Value"] == "SL-023"
                        && r["Path"] == "Blueprint/owned.scribe.cs")
            );
        }
        assert_eq!(scribe.calls.into_inner(), expected);
    }

    // A nonempty manifest checks the binding before opening a bundle. A
    // missing manifest or empty list above does not need an executable.
    fs::write(&reports, b"missing-report\0").unwrap();
    let absent = root.join(".git/no-workspace");
    for invalid in [absent.as_path(), root, reports.as_path()] {
        let scribe = TestScribe::default();
        let out = options.check_with_scribe(root, root, Some(invalid), &scribe);
        assert_eq!(out.exit, 2);
        assert_eq!(
            out.stderr,
            "INFRASTRUCTURE_FAILURE scoped reports require an absolute TRURETURING_ADMISSION_REPORT_WORKSPACE\n"
        );
        assert_eq!(
            scribe.calls.into_inner(),
            ["select", "projection", "fixtures"]
        );
    }
    let executable = std::env::current_exe().unwrap();
    let output = options.check_with_scribe(root, root, Some(&executable), &TestScribe::default());
    assert_eq!(output.exit, 2);
    assert!(
        output.stderr.contains("missing-report.provenance.json"),
        "{}",
        output.stderr
    );
}
