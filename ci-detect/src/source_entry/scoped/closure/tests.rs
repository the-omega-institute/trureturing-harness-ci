use super::*;
use crate::source_entry::{render::Diagnostic, scoped::Declaration, snapshot::Entry};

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

const FILEMAP: &[u8] = br#"schema_version=6
files=[{pattern="**",kind="truth",admission_plane="content",produced_by="none",consumed_by=["Lean"],verified_by=["lean-build"],artifact_id="none",runtime_disposition="committed-source"}]
residence_policy={case_id="X",desired="x",known_violation_count=0,status="x"}
evidence.artifact_kinds.txt={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#;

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

#[test]
fn empty_scope_reads_no_reports_and_preserves_planning_failure_order() {
    use std::{ffi::OsString, fs, process::Command};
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
    fs::write(
        root.join("Meta/domains.yaml"),
        "domains: {A: {stratum: S2, definition: text}}",
    )
    .unwrap();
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
    assert_eq!(scope.policy().lookup("x").1, 1);
}

#[test]
fn only_delta_checks_project_registration_after_a_successful_closure() {
    use std::{fs, process::Command};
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
    let delta = scope.delta().unwrap();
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
}
