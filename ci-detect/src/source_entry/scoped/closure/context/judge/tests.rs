use super::*;
use crate::source_entry::{materials::ENGINEERING, scoped::bootstrap::Profile, snapshot::Entry};
use std::{cell::RefCell, path::Path};

const SCRIPT: &str = "tools/scripts/workflow/check.sh";
const ACTION: &str = ".github/workflows/check.yml";
const SHOW: &str = "git show operand 'OLD:p' materializes another revision's file; only HEAD may be materialized on the judge surface";

fn add(s: &mut Snapshot, path: &str, body: Option<&[u8]>) {
    s.files.insert(
        path.into(),
        Entry {
            body: body.map(Into::into),
            identity: None,
            mode: "100644",
        },
    );
}

fn check(now: &mut Snapshot, paths: &[&str]) -> Result<Vec<Finding>> {
    let registry =
        br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":[]}"#;
    add(now, ENGINEERING, Some(registry));
    let delta = paths.iter().map(|p| (p.to_string(), 1)).collect();
    let profile = Profile::evaluate(&delta)?;
    DeltaRuleContext::create(
        profile.view(&delta),
        now,
        &Snapshot::default(),
        |_| false,
        Path::new("install/managed"),
    )?
    .judge_surface_revision_materialization()
}

fn scan(path: &str, body: &str) -> Vec<String> {
    let mut snapshot = Snapshot::default();
    add(&mut snapshot, path, Some(body.as_bytes()));
    check(&mut snapshot, &[path])
        .unwrap()
        .into_iter()
        .map(|row| {
            assert_eq!(String::from_utf16(&row.path.unwrap()).unwrap(), path);
            assert_eq!(row.effect, None);
            let msg = String::from_utf16(&row.message.unwrap()).unwrap();
            msg.strip_suffix(SUFFIX).unwrap().to_owned()
        })
        .collect()
}

#[test]
fn author_and_current_agree_on_the_same_selected_text() {
    use serde_json::{Value, json};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    for (path, body) in [
        (ACTION, "run: git show OLD:p"),
        ("tools/ci/actions/a.yaml", "run: git show HEAD:p"),
        ("tools/ci/workflows/a.yml", "run: ["),
        ("tools/scripts/workflow/x.yaml", "git show OLD:p"),
        (SCRIPT, "git show OLD:p\ngit archive T"),
    ] {
        let current: Vec<_> = scan(path, body).into_iter().map(|s| s + SUFFIX).collect();
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body).unwrap();
        let mut output = Vec::new();
        author::scan(dir.path(), std::iter::once(path.into()), &mut output).unwrap();
        let rows: Vec<Value> = serde_json::Deserializer::from_slice(&output)
            .into_iter()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            rows,
            [
                json!({"path": path, "messages": current}),
                json!({"files": 1, "findings": current.len()}),
            ]
        );
    }
}

#[test]
fn complete_counts_never_wrap() {
    use crate::policy::judge_inputs::add_record;
    assert_eq!(
        add_record(u64::MAX - 1, u64::MAX - 2, 2),
        Some((u64::MAX, u64::MAX))
    );
    assert_eq!(add_record(u64::MAX, 0, 0), None);
    assert_eq!(add_record(1, u64::MAX, 1), None);
}

#[test]
fn scope_before_opaque_before_impact_before_utf8() {
    let mut now = Snapshot::default();
    for p in [
        "tools/ci/actions/f.yml",
        ".github/a",
        ".github/b",
        "tools/scripts/workflows/f.sh",
    ] {
        add(&mut now, p, Some(b"\xff"));
    }
    let calls = RefCell::new(Vec::new());
    let rows = findings(
        &now,
        |p| {
            calls.borrow_mut().push(format!("opaque {p}"));
            p == ".github/a"
        },
        |p| {
            calls.borrow_mut().push(format!("changed {p}"));
            false
        },
    )
    .unwrap();
    assert!(rows.is_empty());
    assert_eq!(
        calls.into_inner(),
        [
            "opaque .github/a",
            "opaque .github/b",
            "changed .github/b",
            "opaque tools/ci/actions/f.yml",
            "changed tools/ci/actions/f.yml"
        ]
    );
}

#[test]
fn missing_body_and_implementation_recheck() {
    let mut now = Snapshot::default();
    add(&mut now, ACTION, None);
    add(&mut now, SCRIPT, Some(b"git show OLD:p"));
    assert!(check(&mut now, &[ACTION]).unwrap().is_empty());
    assert!(check(&mut now, &[".github/missing"]).unwrap().is_empty());
    let rows = check(&mut now, &[ENGINEERING]).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        String::from_utf16(rows[0].path.as_ref().unwrap()).unwrap(),
        SCRIPT
    );
}

#[test]
fn ordinal_first_error_returns_no_partial_rows_and_recovers() {
    let mut now = Snapshot::default();
    let first = ".github/\u{10000}";
    let second = ".github/\u{e000}";
    let paths = [second, first, ".github/a"];
    add(&mut now, second, Some(b"\xff"));
    add(&mut now, first, Some(b"ok\xfe"));
    add(&mut now, paths[2], Some(b"git show OLD:p"));
    assert_eq!(
        check(&mut now, &paths).unwrap_err(),
        "Unable to translate bytes [FE] at index 2 from specified code page to Unicode."
    );
    for path in [first, second] {
        add(&mut now, path, Some(b"git show OLD:p"));
    }
    for _ in 0..2 {
        let rows = check(&mut now, &paths).unwrap();
        let order: Vec<_> = rows
            .iter()
            .map(|row| String::from_utf16(row.path.as_ref().unwrap()).unwrap())
            .collect();
        assert_eq!(order, [paths[2], first, second]);
        now.files.reverse();
    }
}

#[test]
fn actions_suffix_and_script_suffix_are_distinct() {
    for p in [
        ACTION,
        "tools/ci/actions/a.yaml",
        "tools/ci/workflows/a.yml",
    ] {
        assert!(scan(p, "git show OLD:p").is_empty());
        assert_eq!(scan(p, "run: git show OLD:p"), [format!("line 1: {SHOW}")]);
    }
    for p in [".github/a.YML", "tools/scripts/workflow/x.yaml", SCRIPT] {
        assert_eq!(scan(p, "git show OLD:p"), [format!("line 1: {SHOW}")]);
    }
}

#[test]
fn nested_commands_precede_outer_and_redirects_do_not_hide_words() {
    let rows = scan(
        SCRIPT,
        "# comment\r\nif git -C . show 2>&1 OLD:p \"$(git archive T)\"; then :; fi",
    );
    assert_eq!(rows,["line 2: git archive 'T' materializes another revision's tree; only HEAD may be materialized on the judge surface".to_owned(),format!("line 2: {SHOW}")]);
    assert_eq!(
        scan(SCRIPT, "echo ok\n$'\\147it' \\\nshow OLD:p"),
        [format!("line 2: {SHOW}")]
    );
    assert_eq!(
        scan(
            SCRIPT,
            &format!("{}git show OLD:p{}", "echo $(".repeat(17), ")".repeat(17))
        ),
        ["line 1: shell nesting deeper than 16 levels is fail-closed"]
    );
}

#[test]
fn options_are_verb_specific_and_use_the_effective_source() {
    for t in [
        "git show HEAD:x -- OTHER:path",
        "git cat-file -e ID",
        "git archive --list OLD",
        "git worktree add z HEAD",
        "git checkout -- OLD",
        "git restore --sour=X --no-source f",
        "git read-tree HEAD HEAD^{tree}",
    ] {
        assert!(scan(SCRIPT, t).is_empty(), "{t}");
    }
    for t in [
        "git show OLD:p",
        "git cat-file --batch",
        "git archive -l --no-list OLD",
        "git worktree add z OLD",
        "git checkout OLD",
        "git checkout-index",
        "git restore -sHEAD --source=OLD f",
        "git read-tree HEAD OLD",
        "git --unknown show HEAD:x",
        "git $verb HEAD",
    ] {
        assert_eq!(scan(SCRIPT, t).len(), 1, "{t}");
    }
}

#[test]
fn unknown_short_option_reports_one_clr_char() {
    let mut messages = vec![];
    shell::scan("git archive -😀", 1, &mut messages).unwrap();
    let msg = &messages[0];
    let prefix: Vec<_> = "line 1: git archive option '-".encode_utf16().collect();
    assert!(msg.starts_with(&prefix));
    assert_eq!(&msg[prefix.len()..][..2], &[0xd83d, 39]);
}

#[test]
fn stream_must_load_before_any_shell_is_visited() {
    let bad = scan(ACTION, "run: git show OLD:p\n---\nrun: [");
    assert_eq!(
        bad,
        [
            "line 4: YAML on the judge surface does not parse (While parsing a node, did not find expected node content.) — fail-closed"
        ]
    );
    let duplicate = scan(ACTION, "run: git show OLD:p\nrun: ok\nother: [");
    assert_eq!(
        duplicate,
        ["line 2: YAML on the judge surface does not parse (Duplicate key run) — fail-closed"]
    );
    assert_eq!(
        scan(ACTION, "run: git show OLD:p"),
        [format!("line 1: {SHOW}")]
    );
}

#[test]
fn yaml_uses_visits_command_before_run_and_ref() {
    let rows = scan(
        ACTION,
        "run: git show OLD:p\nwith:\n  command: [bad]\n  ref: github.base_ref\nuses: job",
    );
    assert_eq!(rows.len(), 3);
    assert!(rows[0].starts_with("line 3: a ") && rows[0].contains("with.command:"));
    assert_eq!(rows[1], format!("line 1: {SHOW}"));
    assert!(rows[2].starts_with("line 4: a ") && rows[2].contains("'github.base_ref'"));
}

#[test]
fn graph_identity_and_document_local_aliases() {
    let rows = scan(ACTION, "foo: &x [*x, {run: git show OLD:p}]\nbar: *x");
    assert_eq!(rows, [format!("line 1: {SHOW}")]);
    assert_eq!(
        scan(ACTION, "a: {run: *cmd}\nb: &cmd !!str git show OLD:p"),
        [format!("line 2: {SHOW}")]
    );
    let bad = scan(ACTION, "x: &a git show OLD:p\n---\nrun: *a");
    assert!(bad[0].contains("The anchor 'a' does not exists"));
}

#[test]
fn representation_and_walk_limits_are_distinct() {
    let nested = |n| scan(ACTION, &format!("{}x{}", "[".repeat(n), "]".repeat(n)));
    assert!(nested(64).is_empty());
    assert_eq!(
        nested(65),
        ["line 1: YAML nesting deeper than 64 levels is fail-closed"]
    );
    assert_eq!(nested(99), nested(65));
    assert_eq!(
        nested(100),
        [
            "line 1: YAML on the judge surface does not parse (The maximum depth has been exceeded.) — fail-closed"
        ]
    );
}

#[test]
fn folding_and_surrogate_pairs_preserve_scalar_location_and_value() {
    assert!(scan(ACTION, "- run: 'git show\n\n    OLD:p'").is_empty());
    assert_eq!(
        scan(ACTION, "steps:\n- run: >-\n    git show\n    OLD:p"),
        [format!("line 3: {SHOW}")]
    );
    assert!(scan(ACTION, "run: >\u{2028}  git show\u{2028}  OLD:p").is_empty());
    assert_eq!(
        scan(ACTION, r#"run: "git show \uD83D\uDE00:p""#),
        scan(ACTION, "run: git show 😀:p")
    );
    assert_eq!(scan(ACTION, "ref: pull_request.base𐐀").len(), 1);
    assert!(scan(ACTION, "ref: pull_request.baseé").is_empty());
}

#[test]
fn flow_keys_and_block_indentation_have_distinct_diagnostics() {
    assert_eq!(
        scan(ACTION, "[run: git show OLD:p]"),
        [format!("line 1: {SHOW}")]
    );
    assert_eq!(
        scan(ACTION, "x: [\n  run: git show OLD:p\n]"),
        [format!("line 2: {SHOW}")]
    );
    assert_eq!(
        scan(ACTION, "x: [\nrun: git show OLD:p\n]"),
        [
            "line 1: YAML on the judge surface does not parse (Operation is not valid due to the current state of the object.) — fail-closed"
        ]
    );
}

#[test]
fn verbatim_tags_consume_the_entire_uri_before_reading_shell() {
    let rows = scan(ACTION, "run: !<tag:yaml.org,2002:str> |\n  git show OLD:p");
    assert_eq!(rows, [format!("line 2: {SHOW}")]);
    let rows = scan(ACTION, "{run: !<tag:yaml.org,2002:str> 'git show OLD:p'}");
    assert_eq!(rows, [format!("line 1: {SHOW}")]);
    let bad = scan(ACTION, "run: !<unterminated git show OLD:p");
    assert!(bad[0].contains("While scanning a tag, did not find the expected '>'."));
}

#[test]
fn depth_is_checked_before_testing_the_aliased_node_for_identity() {
    for levels in [63, 64] {
        let nested = format!(
            "first: &x {{ref: github.base_ref}}\nagain: {}*x{}",
            "[".repeat(levels),
            "]".repeat(levels)
        );
        let rows = scan(ACTION, &nested);
        assert_eq!(rows.len(), levels - 62);
        if levels == 64 {
            assert!(rows[1].starts_with("line 1: YAML nesting deeper than 64"));
        }
    }
}

#[test]
fn quoted_continuation_and_tag_faults_use_the_original_first_error() {
    let malformed = "job:\n  run: \"git show\n  OLD:p\"";
    let rows = scan(ACTION, malformed);
    assert!(rows[0].starts_with("line 2: YAML") && rows[0].contains("wrong indentation"));
    assert_eq!(
        scan(ACTION, "job:\n  run: 'git show\n  OLD:p'"),
        [format!("line 2: {SHOW}")]
    );
    assert!(scan(ACTION, "run: &a &b git show OLD:p")[0].contains("found more than one anchor."));
    assert!(scan(ACTION, "run: x\nother")[0].contains("could not find expected ':'"));
    assert!(scan(ACTION, "run: x\nother\n")[0].contains("did not find expected key."));
}
