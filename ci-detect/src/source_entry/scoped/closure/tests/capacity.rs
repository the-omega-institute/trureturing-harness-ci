use super::*;
use crate::report_sources::sha256_hex;
use crate::source_entry::{materials::ENGINEERING, rules};
use serde_json::json;
use std::fs;

const REGISTRY: &str = "Meta/ci-checks.json";
const LOCK: &str = "tools/StrataLint.Cli/packages.lock.json";
const DECLARATION: &str = "Meta/ReportProducers/managed-analyzer-inputs.json";
const ANALYZERS: [&str; 3] = [
    "tools/Architecture/BannedSymbols.txt",
    "tools/Architecture/BannedSymbols.Determinism.txt",
    "tools/Architecture/BannedSymbols.Guid.txt",
];

fn rows(findings: &[Finding]) -> Vec<(String, String, Option<i32>)> {
    let text = |s: &Option<Vec<u16>>| String::from_utf16(s.as_ref().unwrap()).unwrap();
    findings
        .iter()
        .map(|f| (text(&f.path), text(&f.message), f.effect))
        .collect()
}

#[test]
fn current_capacity_reads_registration_before_buckets_and_leaves_block_implicit() {
    let mut inputs = Inputs::default();
    let now = &mut inputs.current;
    put(now, "Meta/FILEMAP.toml", Some(FILEMAP));
    put(now, "Meta/domains.yaml", Some(DOMAINS));
    for i in 0..193 {
        put(now, &format!("D/{i}"), None);
    }
    put(now, "b", Some(&[b'\n'; 1001]));
    put(now, "a", Some(&[b'\n'; 801]));
    put(now, "ignored", Some(&[b'\n'; 1001]));
    let mut scope = CheckedScope {
        policy: manifest::load(now).unwrap(),
        inputs,
        plan: LeanPlan {
            targets: vec![],
            programs: vec![],
            definitions: IndexMap::new(),
            projection_affected: false,
        },
        files: IndexMap::new(),
        profile: None,
    };
    let managed = Path::new("install/managed");
    assert_eq!(
        rows(&scope.current_capacity(managed).unwrap()),
        [(
            "Meta/ci-checks.json".into(),
            "missing check material registration: Meta/ci-checks.json: SL-003".into(),
            None
        )]
    );
    let registration = br#"{"schema":"ci-check-input-registration-v2",
        "checks":[{"id":"SL-003","materials":["b","a"],"material_excludes":[]}]}"#;
    put(
        &mut scope.inputs.current,
        "Meta/ci-checks.json",
        Some(registration),
    );
    assert_eq!(
        rows(&scope.current_capacity(managed).unwrap()),
        [
            (
                "a".into(),
                "artifact spans 801 lines (soft limit 800, hard limit 1000)".into(),
                Some(0)
            ),
            ("b".into(), "artifact exceeds 1000 lines".into(), None),
            (
                "D".into(),
                "directory contains 193 files (repository tolerance 192)".into(),
                None
            ),
        ]
    );
    put(
        &mut scope.inputs.current,
        "Blueprint/D5/F.md",
        Some(b"# test"),
    );
    let unread = scope.current_rules(managed, Some(&[]), no_scribe_source);
    assert_eq!(unread.exit, 2);
    assert_eq!(
        unread.stderr,
        "INFRASTRUCTURE_FAILURE Repository canonicalization failed closed: Required admission input was not read: D/0.\n"
    );
    for i in 0..193 {
        put(&mut scope.inputs.current, &format!("D/{i}"), Some(b""));
    }
    let out = scope.current_rules(managed, Some(&[]), no_scribe_source);
    assert_eq!(out.exit, 1);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rows: Vec<_> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| matches!(r["RuleId"]["Value"].as_str(), Some("SL-003" | "SL-025")))
        .map(|r| {
            (
                r["Path"].as_str().unwrap(),
                r["AdmissionEffect"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [("D", 1), ("a", 0), ("b", 1), ("Blueprint/D5/F.md", 1)]
    );
}

#[test]
fn current_capacity_reports_published_material_errors_in_order_and_recovers() {
    let read = |now: &mut Snapshot, bindings: &str| {
        let registration = r#"{"schema":"ci-check-input-registration-v2","checks":[
            {"id":"SL-003","materials":["CLI"],"material_excludes":[]},
            {"id":"SL-004","materials":["CLI"],"material_excludes":[]},
            {"id":"SL-015","materials":[],"material_excludes":[]}
        ],"published_materials":BINDINGS}"#
            .replace("BINDINGS", bindings)
            .replace("CLI", LOCK)
            .replace("HASH", &"a".repeat(64))
            .replace("UPPER", &"A".repeat(64))
            .replace("NONHEX", &"g".repeat(64));
        put(now, REGISTRY, Some(registration.as_bytes()));
        rows(&rules::current_capacity(now, Path::new("install/managed")).unwrap())
    };
    let mut now = Snapshot::default();
    let high = "invalid published_materials string: Cannot read incomplete UTF-16 JSON text as string with missing low surrogate.";
    let low = "invalid published_materials string: Cannot read invalid UTF-16 JSON text as string. Invalid surrogate value: '0xDFFF'.";
    let unknown = "unknown published_materials path: other.json";
    let digest = format!("invalid or duplicate published_materials digest: {LOCK}");
    for (bindings, detail) in [
        (r#"{"\uD800":"HASH"}"#, high),
        (r#"{"CLI":"\uD800"}"#, high),
        (r#"{"CLI":"HASH","CLI":"\uD800"}"#, high),
        (r#"{"CLI":"\uDFFF","\uD800":"HASH"}"#, low),
        (r#"{"CLI":"bad","\uD800":"HASH"}"#, digest.as_str()),
        (r#"{"CLI":"UPPER"}"#, digest.as_str()),
        (r#"{"CLI":"NONHEX"}"#, digest.as_str()),
        (
            r#"{"tools/../TOWER.yaml":"HASH"}"#,
            "unknown published_materials path: tools/../TOWER.yaml",
        ),
        (r#"{"other.json":"\uD800"}"#, unknown),
        (r#"{"other.json":"HASH","\uD800":"HASH"}"#, unknown),
        (
            r#"{"\uD800":"HASH"},"published_materials":{}"#,
            "duplicate published_materials declaration",
        ),
    ] {
        let message = format!("invalid check material registration: {REGISTRY}: SL-003: {detail}");
        assert_eq!(
            read(&mut now, bindings),
            [(REGISTRY.into(), message, None)],
            "{bindings}"
        );
    }
    put(&mut now, LOCK, Some(b"{}\n"));
    assert!(read(&mut now, r#"{"CLI":"HASH"}"#).is_empty());
}

fn registered_literal(path: &str, published: serde_json::Value) -> Snapshot {
    registered_inputs(&[path], published)
}

fn registered_inputs(paths: &[&str], published: serde_json::Value) -> Snapshot {
    let mut now = Snapshot::default();
    let registration = json!({
        "schema": "ci-check-input-registration-v2",
        "checks": [{"id":"SL-003", "materials":paths, "material_excludes":[]}],
        "published_materials": published
    });
    put(
        &mut now,
        REGISTRY,
        Some(registration.to_string().as_bytes()),
    );
    now
}

#[track_caller]
fn check_registration(now: &Snapshot, managed: &Path, error: Option<&str>) {
    let findings = rows(&rules::current_capacity(now, managed).unwrap());
    if let Some(detail) = error {
        let message = format!("invalid check material registration: {REGISTRY}: SL-003: {detail}");
        assert_eq!(findings, [(REGISTRY.into(), message, None)]);
    } else {
        assert!(findings.is_empty(), "{findings:?}");
    }
}

#[test]
fn current_capacity_only_skips_published_hashes_for_present_or_indexed_pins() {
    use crate::source_entry::git::PIN;
    let mut now = registered_literal(LOCK, json!(null));
    let managed = Path::new("install/managed");
    let missing = format!("registered input is absent: SL-003: {LOCK}");
    now.inventory.insert(PIN.into(), Some("100644".into()));
    check_registration(&now, managed, Some(&missing));
    now.inventory.insert(PIN.into(), None);
    check_registration(&now, managed, Some("published_materials must be an object"));
    now.inventory.shift_remove(PIN);
    put(&mut now, PIN, Some(b"{}"));
    check_registration(&now, managed, Some(&missing));
}

#[test]
fn current_capacity_prefers_local_then_index_before_published_literals() {
    let root = tempfile::tempdir().unwrap();
    let managed = root.path();
    let member = managed.join("CheckMaterials").join(LOCK);
    let bytes = b"{}\n";
    fs::create_dir_all(member.parent().unwrap()).unwrap();
    fs::write(&member, bytes).unwrap();
    let mut now = registered_literal(LOCK, json!({(LOCK): sha256_hex(bytes)}));
    let missing = format!("registered input is absent: SL-003: {LOCK}");
    let corrupt = format!("invalid published material: {LOCK}: published member SHA-256 mismatch");

    now.inventory.insert(LOCK.into(), None);
    check_registration(&now, managed, None);
    now.inventory.insert(LOCK.into(), Some("100644".into()));
    check_registration(&now, managed, Some(&missing));
    fs::write(&member, b"changed").unwrap();
    put(&mut now, LOCK, Some(b"{\"local\":true}\n"));
    check_registration(&now, managed, None);
    now.files.shift_remove(LOCK);
    now.inventory.insert(LOCK.into(), None);
    check_registration(&now, managed, Some(&corrupt));
    fs::write(&member, bytes).unwrap();
    check_registration(&now, managed, None);
}

#[test]
fn current_capacity_any_observed_analyzer_disables_the_whole_published_set() {
    use crate::source_entry::git::PIN;
    let paths = ANALYZERS;
    let root = tempfile::tempdir().unwrap();
    let managed = root.path();
    let scripting = managed.join("Scripting");
    fs::create_dir(&scripting).unwrap();
    let bytes = [b'\n'; 1001];
    let mut files = json!({});
    for path in paths {
        fs::write(scripting.join(path.rsplit('/').next().unwrap()), bytes).unwrap();
        files[path] = json!(sha256_hex(&bytes));
    }
    let declaration = json!({"schema":"managed-analyzer-inputs-v1", "files":files}).to_string();
    for (i, sibling) in paths.into_iter().enumerate() {
        let selected = paths[(i + 1) % paths.len()];
        let mut now = registered_literal(selected, json!({}));
        put(&mut now, DECLARATION, Some(declaration.as_bytes()));
        let missing = format!("registered input is absent: SL-003: {selected}");
        for mode in [None, Some("100644".into())] {
            now.inventory.insert(sibling.into(), mode);
            check_registration(&now, managed, Some(&missing));
        }
        now.inventory.shift_remove(sibling);
        put(&mut now, sibling, Some(b"local\n"));
        check_registration(&now, managed, Some(&missing));
        now.files.shift_remove(sibling);
        assert_eq!(
            rows(&rules::current_capacity(&now, managed).unwrap()),
            [(selected.into(), "artifact exceeds 1000 lines".into(), None)]
        );
    }

    let [main, determinism, _] = paths;
    let mut now = registered_inputs(&paths, json!({}));
    let missing = format!("registered input is absent: SL-003: {main}");
    check_registration(&now, managed, Some(&missing));
    put(&mut now, DECLARATION, Some(declaration.as_bytes()));
    put(&mut now, PIN, Some(b"{}"));
    check_registration(&now, managed, Some(&missing));
    now.files.shift_remove(PIN);
    now.inventory.insert(main.into(), Some("100644".into()));
    check_registration(&now, managed, Some(&missing));
    now.inventory.shift_remove(main);
    put(&mut now, main, Some(b"tracked\n"));
    check_registration(
        &now,
        managed,
        Some(&format!(
            "registered input is absent: SL-003: {determinism}"
        )),
    );

    let mut tracked = registered_literal(main, json!({}));
    put(&mut tracked, main, Some(b"tracked\n"));
    put(&mut tracked, DECLARATION, Some(b"invalid declaration"));
    let Ok(selected) = crate::source_entry::materials::read(&tracked, managed) else {
        panic!("a local analyzer must not require the published declaration");
    };
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].0, main);
    assert_eq!(selected[0].1.as_ref(), b"tracked\n");
    assert!(std::sync::Arc::ptr_eq(
        &selected[0].1,
        tracked.files[main].body.as_ref().unwrap()
    ));
}

#[test]
fn current_capacity_selects_exact_analyzers_and_preserves_missing_literal_order() {
    let [main, determinism, guid] = ANALYZERS;
    let root = tempfile::tempdir().unwrap();
    let managed = root.path();
    let scripting = managed.join("Scripting");
    fs::create_dir(&scripting).unwrap();
    let mut files = json!({});
    for path in ANALYZERS {
        let text = format!("{path}\r\n");
        fs::write(scripting.join(path.rsplit('/').next().unwrap()), &text).unwrap();
        files[path] = json!(sha256_hex(text.as_bytes()));
    }
    let valid = json!({"schema":"managed-analyzer-inputs-v1","files":files}).to_string();
    let snapshot = |paths: &[&str], declaration: &str| {
        let mut now = registered_inputs(paths, json!({}));
        put(&mut now, DECLARATION, Some(declaration.as_bytes()));
        now
    };
    let only = |now: &Snapshot, path: &str, bytes: &[u8]| {
        let Ok(selected) = crate::source_entry::materials::read(now, managed) else {
            panic!("expected only {path}");
        };
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].0, path);
        assert_eq!(selected[0].1.as_ref(), bytes);
    };
    let missing = |now: &Snapshot, path: &str| {
        check_registration(
            now,
            managed,
            Some(&format!("registered input is absent: SL-003: {path}")),
        );
    };
    let glob = "tools/Architecture/*.txt";
    let other = "tools/Architecture/Other.txt";
    let mut unrelated = snapshot(&[glob, "README.md"], "invalid declaration");
    put(&mut unrelated, "README.md", Some(b"body\n"));
    only(&unrelated, "README.md", b"body\n");
    missing(&snapshot(&[other], &valid), other);
    only(
        &snapshot(&[main, glob], &valid),
        main,
        format!("{main}\r\n").as_bytes(),
    );

    let engine = "tools/StrataLint.Engine/packages.lock.json";
    let tower = "tools/TOWER.yaml";
    let mut now = snapshot(&[main, determinism, guid, LOCK, engine, tower], &valid);
    for path in [LOCK, engine, tower] {
        missing(&now, path);
        let first = snapshot(&[path, main, determinism, guid], "invalid declaration");
        missing(&first, path);
        put(&mut now, path, Some(b"{}"));
    }
    check_registration(&now, managed, None);
}

#[test]
fn current_capacity_rejects_analyzer_faults_and_counts_only_snapshot_directory_members() {
    let [main, determinism, _] = ANALYZERS;
    let root = tempfile::tempdir().unwrap();
    let managed = root.path();
    let scripting = managed.join("Scripting");
    fs::create_dir(&scripting).unwrap();
    let member = |path: &str| scripting.join(path.rsplit('/').next().unwrap());
    let mut declaration = json!({"schema":"managed-analyzer-inputs-v1","files":{}});
    for path in ANALYZERS {
        let text = format!("{path}\r\n");
        fs::write(member(path), &text).unwrap();
        declaration["files"][path] = json!(sha256_hex(text.as_bytes()));
    }
    let valid = declaration.to_string();
    let mut all = registered_inputs(&ANALYZERS, json!({}));
    let mut reject = |document: &str, reason: &str| {
        put(&mut all, DECLARATION, Some(document.as_bytes()));
        let error = format!("invalid published analyzer material: {determinism}: {reason}");
        check_registration(&all, managed, Some(&error));
    };
    let file = member(determinism);
    let mismatch = "published member SHA-256 mismatch";
    let missing = "missing, empty or non-regular published member";
    let pinned = declaration["files"][determinism].as_str().unwrap();
    reject(&valid.replace(pinned, &"0".repeat(64)), mismatch);
    fs::write(&file, b"changed\n").unwrap();
    reject(&valid, mismatch);
    fs::write(&file, b"").unwrap();
    reject(&valid, missing);
    fs::remove_file(&file).unwrap();
    reject(&valid, missing);
    fs::create_dir(&file).unwrap();
    reject(&valid, missing);
    fs::remove_dir(&file).unwrap();
    fs::write(&file, format!("{determinism}\r\n")).unwrap();
    check_registration(&all, managed, None);

    let mut now = registered_literal(main, json!({}));
    let text = "line\r\n".repeat(1001);
    fs::write(member(main), &text).unwrap();
    declaration["files"][main] = json!(sha256_hex(text.as_bytes()));
    put(
        &mut now,
        DECLARATION,
        Some(declaration.to_string().as_bytes()),
    );
    for i in 0..192 {
        put(
            &mut now,
            &format!("tools/Architecture/member{i}.txt"),
            Some(b"body\n"),
        );
    }
    let Ok(selected) = crate::source_entry::materials::read(&now, managed) else {
        panic!("expected restored analyzer material");
    };
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].0, main);
    assert_eq!(selected[0].1.as_ref(), text.as_bytes());
    let mut expected = vec![(
        main.to_owned(),
        "artifact exceeds 1000 lines".to_owned(),
        None,
    )];
    assert_eq!(
        rows(&rules::current_capacity(&now, managed).unwrap()),
        expected
    );
    assert!(!now.files.contains_key(main));
    put(
        &mut now,
        "tools/Architecture/member192.txt",
        Some(b"body\n"),
    );
    expected.push((
        "tools/Architecture".into(),
        "directory contains 193 files (repository tolerance 192)".into(),
        None,
    ));
    assert_eq!(
        rows(&rules::current_capacity(&now, managed).unwrap()),
        expected
    );
}

#[test]
fn current_capacity_distinguishes_present_and_index_only_pins() {
    use crate::source_entry::git::PIN;
    let mut now = Snapshot::default();
    let registration = br#"{"schema":"ci-check-input-registration-v2","checks":[{
        "id":"SL-003","materials":["tools/Architecture/BannedSymbols.txt"],"material_excludes":[]}]}"#;
    put(&mut now, "Meta/ci-checks.json", Some(registration));
    put(
        &mut now,
        "Meta/ReportProducers/managed-analyzer-inputs.json",
        Some(b"{"),
    );
    now.inventory.insert(PIN.into(), Some("100644".into()));
    let check = |s: &Snapshot| {
        let result = rules::current_capacity(s, Path::new("install/managed")).unwrap();
        assert_eq!(result.len(), 1);
        rows(&result).remove(0).1
    };
    assert!(check(&now).contains("invalid analyzer declaration"));
    put(&mut now, PIN, Some(b"pin"));
    assert!(
        check(&now)
            .ends_with("registered input is absent: SL-003: tools/Architecture/BannedSymbols.txt")
    );
}

#[test]
fn delta_capacity_preserves_the_first_lazy_text_error_then_recovers() {
    use crate::source_entry::rules::delta_capacity;
    let mut now = Snapshot::default();
    let old = Snapshot::default();
    let added = "D5/B.lean";
    let copied = "D5/A.lean";
    let opaque = "docs/develop/theory/x";
    let changes = IndexMap::from([(opaque.into(), 0), (added.into(), 0), (copied.into(), 3)]);
    put(&mut now, copied, Some(b"\xff"));
    put(&mut now, opaque, Some(b"\xfe"));
    put(&mut now, added, Some(b"a\xe2\x82"));
    assert!(now.decode().is_err());
    // An explicitly constructed lazy snapshot can reach the rule without decode.
    for (path, bytes, index) in [(added, "[E2][82]", 1), (copied, "[FF]", 0)] {
        assert_eq!(
            delta_capacity(&now, &old, &changes).err(),
            Some(format!(
                "Unable to translate bytes {bytes} at index {index} from specified code page to Unicode."
            ))
        );
        put(&mut now, path, Some(b"ok"));
    }
    now.decode().unwrap();
    assert!(delta_capacity(&now, &old, &changes).unwrap().is_empty());
}

#[test]
fn delta_capacity_keeps_raw_copy_sources_and_reads_only_delta_inputs() {
    let mut now = Snapshot::default();
    let mut old = Snapshot::default();
    put(
        &mut now,
        ENGINEERING,
        Some(br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":[]}"#),
    );
    put(&mut now, "Meta/ci-checks.json", Some(b"{"));
    for i in 0..97 {
        let path = format!("D/{i}");
        put(&mut now, &path, None);
        put(&mut old, &path, None);
    }
    let opaque = "docs/develop/theory/x";
    let note = "Library/x.Md";
    put(&mut now, opaque, Some(b"\xff"));
    put(&mut now, note, Some(&[b'\n'; 3001]));
    now.decode().unwrap();
    let changes = IndexMap::from([("D/0".into(), 3), (opaque.into(), 0), (note.into(), 0)]);
    let profile = Profile::evaluate(&changes).unwrap();
    let check = |base: &Snapshot| {
        DeltaRuleContext::create(
            profile.view(&changes),
            &now,
            base,
            |_| true,
            Path::new("install/managed"),
        )
        .unwrap()
        .delta_capacity()
        .unwrap()
    };
    let findings = rows(&check(&old));
    assert_eq!(findings.len(), 2);
    let message = "library document spans 3001 lines (hard limit 3000); split material into separate notes and link related notes";
    assert_eq!(findings[0], (note.into(), message.into(), None));
    assert_eq!(findings[1].0, "D");
    assert_eq!(findings[1].2, Some(0));
    old.files.shift_remove("D/96");
    put(&mut old, "D/old", None);
    let growth = rows(&check(&old));
    assert_eq!(growth[1].2, None);
    assert!(growth[1].1.starts_with("directory contains 97 files"));
}

const NOTE: &str = "Library/notes/Note.md";
const LONG_NOTE: &str = "library document spans 3001 lines (hard limit 3000); split material into separate notes and link related notes";
const NEW_MEMBER: &str = "directory contains 97 files (admission limit 96, repository tolerance 192; split per CLAUDE.md 8)";

fn source_scope() -> CheckedScope {
    assert!(
        std::env::var_os("TRURETURING_CHECK_MATERIALS").is_none_or(|s| s.is_empty()),
        "source fixture requires the in-process material selector"
    );
    let mut map = String::from(
        r#"schema_version=6
residence_policy={case_id="TEST",desired="data-must-live-outside-tools",known_violation_count=0,status="closed"}
evidence.artifact_kinds.md={profile="opaque-text",selectors=["result"],path_selectors=["formal"]}
"#,
    );
    for pattern in [
        "Blueprint/**",
        "D5/**",
        "Library/**",
        "Meta/FILEMAP.toml",
        REGISTRY,
        "Meta/domains.yaml",
        ENGINEERING,
        "docs/develop/theory/**",
        "lake-manifest.json",
        "tools/**",
    ] {
        let kind = if pattern.starts_with("Meta/") {
            "data"
        } else {
            "program"
        };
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
        (
            REGISTRY,
            Some(
                br#"{"schema":"ci-check-input-registration-v2","checks":[
                {"id":"SL-003","materials":["**"],"material_excludes":[]},
                {"id":"SL-015","materials":["**/*.json"],"material_excludes":[]}]}"#,
            ),
        ),
        (
            ENGINEERING,
            Some(
                br#"{"version":1,"projects":[],"historical_projects":[],"rule_build_inputs":[]}"#,
            ),
        ),
    ])
}

#[track_caller]
fn source_diagnostics(
    scope: &CheckedScope,
    protected: Option<(&Snapshot, &IndexMap<String, u8>)>,
    exit: i32,
) -> serde_json::Value {
    use crate::source_entry::render;

    let now = &scope.inputs.current;
    let mut plane = Vec::new();
    let empty = IndexMap::new();
    let (base, changes) = match protected {
        Some((base, changes)) => {
            manifest::plane(now, base, changes, &mut plane).unwrap();
            (Some(base), changes)
        }
        None => (None, &empty),
    };
    now.decode().unwrap();
    if let Some(base) = base {
        base.decode().unwrap();
    }
    let stage = rules::evaluate(
        now,
        base,
        changes,
        &scope.policy,
        Path::new("install/managed"),
    )
    .unwrap();
    assert_eq!(stage.executed, [3, 15]);
    assert_eq!(
        stage.skipped,
        [
            22, 23, 2, 12, 31, 26, 6, 25, 4, 10, 11, 21, 28, 19, 8, 20, 1, 17, 30, 32, 34
        ]
    );
    assert!(stage.deferred.is_empty());
    let out = render::completed(stage, &plane).unwrap();
    assert_eq!(out.exit, exit, "{}", out.stderr);
    let mut report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    report["diagnostics"].take()
}

fn pressure(path: &str, message: &str, effect: i32) -> serde_json::Value {
    json!({"RuleId":{"Value":"SL-003"},"Title":"Capacity pressure",
        "DisplaySeverity":if effect == 0 { 1 } else { 2 },"AdmissionEffect":effect,
        "Path":path,"Message":message})
}

#[test]
fn source_catalog_orders_current_then_protected_capacity_before_path_rejections() {
    let mut scope = source_scope();
    let now = &mut scope.inputs.current;
    let current = "tools/fixtures/Capacity.cs";
    let invalid = "unexpected/path.txt";
    put(now, current, Some(&[b'\n'; 801]));
    put(now, NOTE, Some(&[b'\n'; 3001]));
    put(now, invalid, Some(b"invalid path\n"));
    let base = source_scope().inputs.current;
    let changes = IndexMap::from([(NOTE.to_owned(), 0)]);
    let soft = pressure(
        current,
        "artifact spans 801 lines (soft limit 800, hard limit 1000)",
        0,
    );
    let shape = json!({"RuleId":{"Value":"SL-000"},"Title":"Repository entry shape",
        "DisplaySeverity":2,"AdmissionEffect":1,"Path":invalid,
        "Message":"path must match exactly one FILEMAP entry; matches=0"});
    assert_eq!(source_diagnostics(&scope, None, 1), json!([soft, shape]));
    assert_eq!(
        source_diagnostics(&scope, Some((&base, &changes)), 1),
        json!([soft, pressure(NOTE, LONG_NOTE, 1), shape])
    );
}

#[test]
fn source_capacity_matches_the_scoped_owners_on_registered_and_excluded_materials() {
    let mut scope = source_scope();
    let ring = "D5/S0/Carrier/Ring.lean";
    let theory = "docs/develop/theory/Long.md";
    let library = "Library/notes/Long.md";
    let mut body = b"def goldenRing : Nat := 0\n".to_vec();
    body.extend_from_slice(&[b'\n'; 1001]);
    put(&mut scope.inputs.current, ring, Some(&body));
    for (path, count) in [
        (theory, 5001),
        (library, 3001),
        ("lake-manifest.json", 1001),
        ("Blueprint/D5/S0/Carrier/Ring.md", 1001),
    ] {
        put(&mut scope.inputs.current, path, Some(&vec![b'\n'; count]));
    }
    let base = source_scope().inputs.current;
    let changes = IndexMap::from([(theory.to_owned(), 1), (library.to_owned(), 0)]);
    let managed = Path::new("install/managed");
    let current = rows(&scope.current_capacity(managed).unwrap());
    assert_eq!(
        current,
        [(ring.into(), "artifact exceeds 1000 lines".into(), None)]
    );
    let profile = Profile::evaluate(&changes).unwrap();
    let context = DeltaRuleContext::create(
        profile.view(&changes),
        &scope.inputs.current,
        &base,
        |_| false,
        managed,
    )
    .unwrap();
    let delta = rows(&context.delta_capacity().unwrap());
    assert_eq!(delta, [(library.into(), LONG_NOTE.into(), None)]);
    let normal = |(path, message, effect): &(String, String, Option<i32>)| {
        pressure(path, message, effect.unwrap_or(1))
    };
    assert_eq!(
        source_diagnostics(&scope, None, 1),
        json!([normal(&current[0])])
    );
    assert_eq!(
        source_diagnostics(&scope, Some((&base, &changes)), 1),
        json!([normal(&current[0]), normal(&delta[0])])
    );
}

fn source_notes(count: usize, added: bool) -> (CheckedScope, Snapshot) {
    let mut scope = source_scope();
    let mut base = source_scope().inputs.current;
    for i in 0..count {
        let path = format!("Library/notes/Note{i}.md");
        put(&mut scope.inputs.current, &path, Some(b"note\n"));
        if !added || i + 1 < count {
            put(&mut base, &path, Some(b"note\n"));
        }
    }
    (scope, base)
}

#[test]
fn source_directory_tolerance_and_protected_membership_are_independent() {
    let directory = "Library/notes";
    for (count, added, current_exit, protected_exit) in [
        (96, false, 0, 0),
        (97, true, 0, 1),
        (97, false, 0, 0),
        (192, false, 0, 0),
        (193, false, 1, 1),
    ] {
        let (scope, base) = source_notes(count, added);
        let path = format!("{directory}/Note{}.md", count - 1);
        let changes = IndexMap::from([(path, if added { 0 } else { 1 })]);
        let mut expected = Vec::new();
        if count == 193 {
            expected.push(pressure(
                directory,
                "directory contains 193 files (repository tolerance 192)",
                1,
            ));
        }
        assert_eq!(
            source_diagnostics(&scope, None, current_exit),
            json!(expected)
        );
        if added {
            expected.push(pressure(directory, NEW_MEMBER, 1));
        } else if count != 96 {
            let message = format!(
                "directory is overfull at {count} files (admission limit 96, repository tolerance 192), but this change introduced no capacity-counted path absent from the protected baseline; split per CLAUDE.md 8"
            );
            expected.push(pressure(directory, &message, 0));
        }
        assert_eq!(
            source_diagnostics(&scope, Some((&base, &changes)), protected_exit),
            json!(expected)
        );
    }
}

#[test]
fn source_library_limit_only_blocks_added_or_modified_current_documents() {
    for (lines, kind, exit) in [
        (3000, 0, 0),
        (3001, 0, 1),
        (3000, 1, 0),
        (3001, 1, 1),
        (3001, 2, 0),
        (3001, 3, 0),
    ] {
        let mut scope = source_scope();
        let mut base = source_scope().inputs.current;
        let text = vec![b'\n'; lines];
        put(&mut base, NOTE, Some(&text));
        if kind != 2 {
            put(&mut scope.inputs.current, NOTE, Some(&text));
        }
        let changes = IndexMap::from([(NOTE.to_owned(), kind)]);
        let expected = if exit == 1 {
            json!([pressure(NOTE, LONG_NOTE, 1)])
        } else {
            json!([])
        };
        assert_eq!(
            source_diagnostics(&scope, Some((&base, &changes)), exit),
            expected,
            "lines={lines}, kind={kind}"
        );
        assert_eq!(source_diagnostics(&scope, None, 0), json!([]));
    }
}

#[test]
fn source_directory_rejects_a_replacement_even_at_zero_net_growth() {
    let (mut scope, base) = source_notes(97, false);
    let unrelated = "docs/develop/theory/Note.md";
    put(&mut scope.inputs.current, unrelated, Some(b"theory\n"));
    let changes = IndexMap::from([(unrelated.to_owned(), 1)]);
    assert_eq!(
        source_diagnostics(&scope, Some((&base, &changes)), 0),
        json!([])
    );
    let removed = "Library/notes/Note0.md";
    let added = "Library/notes/Renamed.md";
    scope.inputs.current.files.shift_remove(removed).unwrap();
    put(&mut scope.inputs.current, added, Some(b"note\n"));
    let changes = IndexMap::from([(removed.to_owned(), 2), (added.to_owned(), 0)]);
    assert_eq!(
        source_diagnostics(&scope, Some((&base, &changes)), 1),
        json!([pressure("Library/notes", NEW_MEMBER, 1)])
    );
    assert_eq!(source_diagnostics(&scope, None, 0), json!([]));
}

#[test]
#[ignore = "current-admission builds the Rust material selector mock separately"]
fn registered_material_selector_contract() {
    use crate::source_entry::materials::{Failure, formula_inputs};
    use std::env;
    let selector = Path::new(&env::var_os("RUNNER_TEMP").unwrap()).join("mock-material-selector");
    assert_eq!(
        env::var_os("TRURETURING_CHECK_MATERIALS").as_deref(),
        Some(selector.as_os_str())
    );
    let root = tempfile::tempdir().unwrap();
    let managed = root.path();
    let request = managed.join("request");
    let member = managed.join("CheckMaterials").join(LOCK);
    fs::create_dir_all(member.parent().unwrap()).unwrap();
    let raw = b"{}\r\n";
    let registration = json!({
        "schema": "ci-check-input-registration-v2",
        "checks": [{"id":"SL-003","materials":[LOCK, "*.cs"],"material_excludes":["B.cs"]}],
        "published_materials": {(LOCK): sha256_hex(raw)}
    });
    let mut now = Snapshot::default();
    put(&mut now, "A.cs", Some(&b"\r\n".repeat(1001)));
    put(&mut now, "B.cs", Some(&[b'\n'; 1001]));
    put(
        &mut now,
        REGISTRY,
        Some(registration.to_string().as_bytes()),
    );

    // The selector cannot override a failed declaration or a bad digest.
    let mut conflict = registration.clone();
    conflict["checks"][0]["material_excludes"] = json!([LOCK]);
    put(&mut now, REGISTRY, Some(conflict.to_string().as_bytes()));
    check_registration(
        &now,
        managed,
        Some(&format!(
            "conflicting required registered input and exclusion: SL-003: {LOCK}"
        )),
    );
    assert!(!request.exists());
    put(
        &mut now,
        REGISTRY,
        Some(registration.to_string().as_bytes()),
    );
    fs::write(&member, b"\xff").unwrap();
    check_registration(
        &now,
        managed,
        Some(&format!(
            "invalid published material: {LOCK}: published member SHA-256 mismatch"
        )),
    );
    assert!(!request.exists());
    fs::write(member, raw).unwrap();

    let reply = |code: i32, stdout: &str, stderr: &str| {
        fs::write(managed.join("code"), code.to_string()).unwrap();
        fs::write(managed.join("stdout"), stdout).unwrap();
        fs::write(managed.join("stderr"), stderr).unwrap();
    };
    fs::write(managed.join("rule"), "SL-003").unwrap();
    let run = |code: i32, stdout: &str, stderr: &str| {
        reply(code, stdout, stderr);
        let result = rules::current_capacity(&now, managed);
        let sent: serde_json::Value = serde_json::from_slice(&fs::read(&request).unwrap()).unwrap();
        fs::remove_file(&request).unwrap();
        assert_eq!(
            sent,
            json!({
                "paths":["A.cs","B.cs",REGISTRY,LOCK],
                "materials":[LOCK,"*.cs"],"material_excludes":["B.cs"]
            })
        );
        result.map(|findings| rows(&findings))
    };
    assert_eq!(
        run(1, "bad", "rejected\n").unwrap(),
        [(
            REGISTRY.into(),
            format!("invalid check material registration: {REGISTRY}: SL-003: rejected"),
            None,
        )]
    );
    assert_eq!(
        run(2, "[]", "broken \r\n").unwrap_err(),
        "registered check material selector failed (2): broken"
    );
    assert_eq!(
        run(0, "{", "").unwrap_err(),
        "registered check material selector returned invalid JSON"
    );
    for invalid in [
        json!(null),
        json!(["absent"]),
        json!(["A.cs", "A.cs"]),
        json!([LOCK, "A.cs"]),
    ] {
        assert_eq!(
            run(0, &invalid.to_string(), "").unwrap_err(),
            "registered check material selector returned an invalid path array"
        );
    }
    assert_eq!(
        run(0, &json!(["A.cs", LOCK]).to_string(), "").unwrap(),
        [("A.cs".into(), "artifact exceeds 1000 lines".into(), None)]
    );
    assert!(!now.files.contains_key(LOCK));
    assert!(!now.inventory.contains_key(LOCK));

    // SL-015 shares the selector but sends the managed UTF-16 escape spelling.
    fs::write(managed.join("rule"), "SL-015").unwrap();
    let mut formula = registration;
    formula["checks"][0]["id"] = json!("SL-015");
    // Supply the lock locally to isolate this call from the material-sources command.
    formula
        .as_object_mut()
        .unwrap()
        .remove("published_materials");
    put(&mut now, REGISTRY, Some(formula.to_string().as_bytes()));
    put(&mut now, "雪.cs", Some(b"local\n"));
    put(&mut now, LOCK, Some(raw));
    let select = |code, stdout: &str, stderr: &str| {
        reply(code, stdout, stderr);
        let result = formula_inputs(&now, managed);
        let sent = fs::read_to_string(&request).unwrap();
        fs::remove_file(&request).unwrap();
        assert!(sent.contains(r#""\u96EA.cs""#));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&sent).unwrap(),
            json!({
                "paths":["A.cs","B.cs",REGISTRY,"雪.cs",LOCK],
                "materials":[LOCK,"*.cs"],"material_excludes":["B.cs"]
            })
        );
        result
    };
    assert!(matches!(select(1, "[]", "rejected\n"),
        Err(Failure::Invalid(m)) if m == format!("invalid check material registration: {REGISTRY}: SL-015: rejected")));
    assert!(matches!(select(2, "[]", "broken\n"),
        Err(Failure::Infrastructure(m)) if m == "registered check material selector failed (2): broken"));
    let Ok(selected) = select(0, &json!(["A.cs", LOCK, "雪.cs"]).to_string(), "") else {
        panic!("SL-015 should recover after a selector failure");
    };
    assert_eq!(
        selected.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
        ["A.cs", LOCK, "雪.cs"]
    );
    assert_eq!(selected[1].1.as_ref(), raw);
    assert_eq!(selected[2].1.as_ref(), b"local\n");
}

#[test]
fn source_command_recovers_after_rule_and_repository_failures() {
    use crate::{policy::source_catalog, source_entry::Command};

    const MAP: &str = "Meta/FILEMAP.toml";
    const UNKNOWN: &str = "unexpected/path.txt";
    let mut current = source_scope().inputs.current;
    let registry = current.files[REGISTRY].bytes().to_vec();
    let map = current.files[MAP].bytes().to_vec();
    let check = |current: &mut Snapshot, exit, prefix: &str| {
        let mut command = Command {
            root: Path::new("unused"),
            managed: Path::new("install/managed"),
            base: "",
            revision: String::new(),
            changes: IndexMap::new(),
            retired: None,
            current: std::mem::take(current),
            baseline: None,
            policy: None,
            observations: vec![],
            output: None,
        };
        source_catalog::execute(&[5, 6, 7], &mut command);
        *current = command.current;
        let output = command.output.unwrap();
        assert_eq!(output.exit, exit, "{}", output.stderr);
        assert!(output.stderr.starts_with(prefix), "{}", output.stderr);
        assert_eq!(output.stdout.is_empty(), exit == 2);
        if exit == 0 {
            assert!(output.stderr.is_empty());
        }
    };

    check(&mut current, 0, "");
    put(&mut current, UNKNOWN, Some(b"unexpected\n"));
    check(&mut current, 1, "SL-000 unexpected/path.txt: ");
    current.files.shift_remove(UNKNOWN);
    put(&mut current, REGISTRY, Some(b"{"));
    check(&mut current, 1, "SL-003 ");
    put(&mut current, MAP, Some(b"{\n"));
    check(
        &mut current,
        2,
        "INFRASTRUCTURE_FAILURE Invalid FILEMAP at Meta/FILEMAP.toml: invalid TOML:",
    );
    put(&mut current, MAP, Some(&map));
    check(&mut current, 1, "SL-003 ");
    put(&mut current, REGISTRY, Some(&registry));
    check(&mut current, 0, "");
}
