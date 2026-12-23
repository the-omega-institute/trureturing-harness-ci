use super::*;

const INVALID: &str = "expected the canonical Lean header at byte zero (six-line legacy header or seven-line header with utility)";
const GID: &str = "D5/S0/A/M";

fn header(gid: &str) -> String {
    format!(
        "/- GID: {gid}\n   generality: G\n   mirror-B: none\n   mirror-E: none\n   anchors: []\n   digest: ok -/\n"
    )
}

fn empty() -> CheckedScope {
    let mut inputs = Inputs::default();
    put(&mut inputs.current, "Meta/FILEMAP.toml", Some(FILEMAP));
    put(&mut inputs.current, "Meta/domains.yaml", Some(DOMAINS));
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

fn check(scope: &CheckedScope, expected: &[(&str, &str)]) {
    let rows = scope.current_headers().unwrap();
    assert_eq!(rows.len(), expected.len(), "{rows:?}");
    for (row, (path, message)) in rows.iter().zip(expected) {
        assert_eq!(row.path, Some(path.encode_utf16().collect()));
        assert_eq!(row.message, Some(message.encode_utf16().collect()));
        assert_eq!(row.effect, None);
    }
}

#[test]
fn noncanonical_domains_preserve_findings_and_stop_before_artifacts() {
    let mut scope = empty();
    put(&mut scope.inputs.current, "D5/A.lean", Some(b"prelude"));
    put(
        &mut scope.inputs.current,
        "Meta/domains.yaml",
        Some(b"domains: {A: {stratum: S2, definition: text}}"),
    );
    scope.policy = manifest::load(&scope.inputs.current).unwrap();
    let out = scope.current_rules(Path::new("install/managed"), Some(&[]), no_scribe_source);
    assert_eq!(out.exit, 2);
    assert!(String::from_utf8_lossy(&out.stdout).contains("SL-012"));
    assert_eq!(
        out.stderr,
        "INFRASTRUCTURE_FAILURE Repository canonicalization failed closed: Repository domain bytes do not match the validated canonical policy.\n"
    );
}

#[test]
fn current_stamps_both_rules_even_without_lean_targets() {
    let mut scope = empty();
    put(&mut scope.inputs.current, "D5/A.lean", Some(b"prelude"));
    put(
        &mut scope.inputs.current,
        "Blueprint/Metallic/X.md",
        Some(b""),
    );
    check_blocked(
        &scope,
        &[
            ("SL-012", "D5/A.lean", INVALID),
            (
                "SL-021",
                "Blueprint/Metallic/X.md",
                "Metallic 未实例化(压力未至,D5-T0009)",
            ),
        ],
    );
}

fn check_blocked(scope: &CheckedScope, expected: &[(&str, &str, &str)]) {
    let out = scope.current_rules(Path::new("install/managed"), Some(&[]), no_scribe_source);
    assert_eq!(out.exit, 1, "{}", out.stderr);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rows = v["diagnostics"].as_array().unwrap();
    for &(id, path, message) in expected {
        let matches: Vec<_> = rows.iter().filter(|r| r["RuleId"]["Value"] == id).collect();
        assert_eq!(matches.len(), 1, "{v}");
        let row = matches[0];
        assert_eq!(row["Path"], path);
        assert_eq!(row["Message"], message);
        assert_eq!(row["DisplaySeverity"], 2);
        assert_eq!(row["AdmissionEffect"], 1);
    }
}

#[test]
fn invalid_headers_precede_unique_mismatches_in_snapshot_order_even_outside_the_report() {
    let mut scope = empty();
    check(&scope, &[]);
    let now = &mut scope.inputs.current;
    for path in [
        "Reg/X.lean",
        "d5/F.lean",
        "D5/X.LEAN",
        "D5.lean",
        "D5/X.lean.md",
    ] {
        put(now, path, Some(&[0xff]));
    }
    let z = "D5/X_Frontier/Z.lean";
    let a = "D5/.lean";
    let b = "D5/𐀀.lean";
    let c = "D5/A.lean";
    put(now, z, Some(header(&format!("\u{85}{GID}\t")).as_bytes()));
    put(now, a, None);
    put(now, b, Some(header("D5/B/S0/A/M").as_bytes()));
    put(now, c, Some(b"bad"));
    let expected = [
        (a, INVALID),
        (c, INVALID),
        (z, "GID 'D5/S0/A/M' does not match 'D5/X_Frontier/Z'"),
        (b, "GID 'D5/B/S0/A/M' does not match 'D5/𐀀'"),
    ];
    check(&scope, &expected);
    scope
        .files
        .insert(c.into(), AuthenticatedModule::duplicate_fixture(c, vec![]));
    check(&scope, &expected);
    assert!(scope.files[c].duplicate_materials_unread());
}

#[test]
fn trimmed_valid_headers_alone_contribute_to_ordinal_duplicate_counts() {
    let mut scope = empty();
    let now = &mut scope.inputs.current;
    for (path, gid) in [
        ("D5/A.lean", GID),
        ("D5/B.lean", "\u{a0}D5/S0/A/M\u{3000}"),
        ("D5/C.lean", "not a gid"),
        ("D5/D.lean", " "),
        ("D5/E.lean", "D5/S0/A/M.𐀀"),
        ("D5/X_Frontier/F.lean", "D5/X_Frontier/F"),
        ("D5/F.lean", "D5/S0/A/M.α"),
        ("D5/G.lean", "D5/S0/A/M.Α"),
    ] {
        put(now, path, Some(header(gid).as_bytes()));
    }
    let bad = header("D5/S0/A/M.α").replace("ok", "\u{2007}");
    put(now, "D5/H.lean", Some(bad.as_bytes()));
    check(
        &scope,
        &[
            ("D5/H.lean", INVALID),
            ("D5/F.lean", "GID 'D5/S0/A/M.α' does not match 'D5/F'"),
            ("D5/G.lean", "GID 'D5/S0/A/M.Α' does not match 'D5/G'"),
        ],
    );
}

#[test]
fn ordinary_six_and_seven_line_headers_require_a_nonblank_digest_at_byte_zero() {
    let path = "D5/S0/A/M.lean";
    let good = header(GID);
    let ring = "D5/S0/Carrier/Ring.lean";
    let missing_space = header("D5/S0/Carrier/Ring")
        .replace("   anchors: []\n", "   anchors: []\n   utility:none\n");
    for (path, bad) in [
        (path, format!("\u{feff}{good}")),
        (path, good.replace('\n', "\r\n")),
        (path, header("")),
        (path, good.replace("ok", " \t")),
        (path, good.replace("[]", "[lit/a2024a,\n   lit/b2024b]")),
        (ring, missing_space),
    ] {
        let scope = super::scope(&[(path, Some(bad.as_bytes()))]);
        check(&scope, &[(path, INVALID)]);
        if path == ring {
            assert_eq!(
                crate::source_entry::scoped::utility::raw_header(&bad, false),
                None
            );
            check_blocked(&scope, &[("SL-012", ring, INVALID)]);
        }
    }
    let mut scope = empty();
    for text in [
        good.clone(),
        good.replace("ok -/", "  -/ later -/suffix"),
        good.replace("   digest:", "   utility: \n   digest:"),
        good.replace("   digest:", "   utility: malformed\n   digest:"),
    ] {
        let mut bytes = text.into_bytes();
        bytes.push(0xff);
        put(&mut scope.inputs.current, path, Some(&bytes));
        check(&scope, &[]);
        bytes.remove(bytes.len() - 2);
        put(&mut scope.inputs.current, path, Some(&bytes));
        assert_eq!(
            scope.current_headers().unwrap_err(),
            format!(
                "Unable to translate bytes [FF] at index {} from specified code page to Unicode.",
                bytes.len() - 1
            )
        );
    }
}

#[test]
fn first_prefix_error_discards_partial_findings_and_recovery_starts_fresh() {
    let mut scope = empty();
    let now = &mut scope.inputs.current;
    put(now, "D5/A.lean", None);
    put(now, "D5/Z.lean", Some(b"a\xfe"));
    put(now, "D5/B.lean", Some(b"\xff"));
    assert_eq!(
        scope.current_headers().unwrap_err(),
        "Unable to translate bytes [FE] at index 1 from specified code page to Unicode."
    );
    put(
        &mut scope.inputs.current,
        "D5/Z.lean",
        Some(header(GID).as_bytes()),
    );
    assert_eq!(
        scope.current_headers().unwrap_err(),
        "Unable to translate bytes [FF] at index 0 from specified code page to Unicode."
    );
    put(
        &mut scope.inputs.current,
        "D5/B.lean",
        Some(header(GID).as_bytes()),
    );
    check(&scope, &[("D5/A.lean", INVALID)]);
}

fn messages(rows: Vec<Finding>) -> Vec<(String, String)> {
    rows.into_iter()
        .map(|row| {
            assert_eq!(row.effect, None);
            (
                String::from_utf16(&row.path.unwrap()).unwrap(),
                String::from_utf16(&row.message.unwrap()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn duplicate_groups_follow_first_path_and_keep_the_two_project_headers() {
    let mut scope = empty();
    let paths = [
        "Blueprint/A.csproj",
        "Blueprint/B.csproj",
        "D5/S2/A/First.lean",
        "D5/S2/A/Last.lean",
    ];
    for (&path, gid) in paths.iter().zip([" . ", "/z-_0", "/z-_0", "."]).rev() {
        put(
            &mut scope.inputs.current,
            path,
            Some(header(gid).as_bytes()),
        );
    }
    let rows = messages(scope.duplicate_gids().unwrap());
    let expected: Vec<_> = [(0, 3, "."), (1, 2, "/z-_0")]
        .into_iter()
        .flat_map(|(a, b, gid)| {
            let message = format!("duplicate GID {gid} at {}, {}", paths[a], paths[b]);
            [a, b].map(|i| (paths[i].to_owned(), message.clone()))
        })
        .collect();
    assert_eq!(rows, expected);
    assert!(scope.gid_character_set().unwrap().is_empty());
}

#[test]
fn invalid_gids_do_not_collide_but_repeated_invalid_anchors_still_report() {
    let mut scope = empty();
    let mut expected = vec![];
    for path in ["D5/S2/A/First.lean", "D5/S2/A/Last.lean"] {
        let h = header(" α ").replace(
            "[]",
            "[ ,bad, lit/a2025b, lake/module/A.B, mathlib/decl/_.x, \u{a0}bad, ]",
        );
        put(&mut scope.inputs.current, path, Some(h.as_bytes()));
        expected.extend([path; 2].map(|p| {
            (
                p.to_owned(),
                "anchor 'bad' is not a canonical external anchor".to_owned(),
            )
        }));
    }
    assert!(scope.duplicate_gids().unwrap().is_empty());
    assert_eq!(messages(scope.header_anchors().unwrap()), expected);
    let rows = messages(scope.gid_character_set().unwrap());
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|(_, m)| m == "GID violates the machine-field character set")
    );
}

#[test]
fn content_forces_the_whole_text_only_after_path_validation() {
    let mut scope = empty();
    for path in [
        "Meta/BACKFILL.yaml",
        "Meta/Digestion/atoms/a",
        "docs/develop/theory/b",
    ] {
        put(&mut scope.inputs.current, path, Some(&[0xfe]));
    }
    let path = "D5/S2/A/Ring.lean";
    let good = header(" G ");
    let mut bad = good.clone().into_bytes();
    bad.push(0xff);
    put(&mut scope.inputs.current, path, Some(&bad));
    assert!(scope.current_headers().is_ok());
    // SL-012 reads every D5 Lean prefix. SL-015 skips invalid paths.
    put(
        &mut scope.inputs.current,
        "D5/S2/Bad/Invalid.lean",
        Some(&[0xfe]),
    );
    assert!(scope.current_headers().unwrap_err().contains("[FE]"));
    for result in [
        scope.duplicate_gids(),
        scope.gid_character_set(),
        scope.header_anchors(),
    ] {
        assert_eq!(
            result.unwrap_err(),
            format!(
                "Unable to translate bytes [FF] at index {} from specified code page to Unicode.",
                good.len()
            )
        );
    }
    put(&mut scope.inputs.current, path, Some(good.as_bytes()));
    assert!(scope.duplicate_gids().unwrap().is_empty());
    assert!(scope.gid_character_set().unwrap().is_empty());
    assert!(scope.header_anchors().unwrap().is_empty());
}

#[test]
fn current_path_findings_report_evidence_before_blueprint_composition_and_recover() {
    let mut map = FILEMAP.to_vec();
    map.extend_from_slice(br#"evidence.artifact_kinds.json={profile="structured-json",selectors=["result"],path_selectors=["formal"]}
"#);
    let mut scope = super::scope(&[
        ("Meta/FILEMAP.toml", Some(&map)),
        (
            "Meta/domains.yaml",
            Some(b"domains:\n  Carrier:\n    stratum: S0\n    definition: The golden integer carrier.\n"),
        ),
    ]);
    let check_paths = |current: &Snapshot, expected: &[(&str, &str)]| {
        let rows = crate::source_entry::rules::path_findings(current, &scope.policy).unwrap();
        assert_eq!(rows.len(), expected.len(), "{rows:?}");
        for (row, &(path, message)) in rows.iter().zip(expected) {
            assert_eq!(row.rule, 15);
            assert_eq!(row.title, "Machine field and GID grammar");
            assert_eq!((row.severity, row.effect), (2, 1));
            assert_eq!(row.path.0, Some(path.encode_utf16().collect()));
            assert_eq!(row.message.0, Some(message.encode_utf16().collect()));
        }
    };
    let evidence = (
        "Evidence/D5/S0/Carrier/Probe.unknown.json",
        "path is outside the FILEMAP Evidence policy or controlled domain vocabulary",
    );
    let first = "Blueprint/One.csproj";
    let composition = (
        "Blueprint/Two.csproj",
        "Blueprint composition root allows at most one direct .csproj",
    );
    let now = &mut scope.inputs.current;
    put(now, composition.0, Some(b"<Project />\n"));
    check_paths(now, &[]);
    put(now, evidence.0, Some(b"{}\n"));
    check_paths(now, &[evidence]);
    put(now, first, Some(b"<Project />\n"));
    check_paths(now, &[evidence, composition]);

    now.files.shift_remove(evidence.0).unwrap();
    put(
        now,
        "Evidence/D5/S0/Carrier/Probe.result.json",
        Some(b"{}\n"),
    );
    check_paths(now, &[composition]);
    put(now, first, Some(b"<Project><PropertyGroup /></Project>\n"));
    check_paths(now, &[composition]);
    put(
        now,
        composition.0,
        Some(b"<Project><ItemGroup /></Project>\n"),
    );
    check_paths(now, &[composition]);
    now.files.shift_remove(composition.0).unwrap();
    check_paths(now, &[]);
}

// Only the TestFileMap registrations and vocabulary used by these paths.
fn registered_policy(conflict: bool) -> manifest::Policy {
    let mut map = String::from(
        r#"schema_version=6
residence_policy={case_id="TEST",desired="data-must-live-outside-tools",known_violation_count=0,status="closed"}
evidence.artifact_kinds.json={profile="structured-json",selectors=["check","legacy","quote","result","run"],path_selectors=["experiments","formal","kernels","special"]}
"#,
    );
    for pattern in [
        "Blueprint/**",
        if conflict { "D5/S0/**" } else { "D5/**" },
        "Evidence/**",
        if conflict {
            "Evidence/D5/**"
        } else {
            "Generated/**"
        },
        "Meta/Digestion/**",
        "Problems/**",
        "Reg/D5/**/*.lean",
    ] {
        let (kind, plane, readers, checks) = match pattern {
            "Reg/D5/**/*.lean" => (
                "data",
                "content",
                r#"["Lean","StrataLint"]"#,
                r#"["lean-build","lean-inspector"]"#,
            ),
            "Meta/Digestion/**" => ("data", "judge", r#"["reader"]"#, r#"["repository-policy"]"#),
            _ => (
                "program",
                "judge",
                r#"["reader"]"#,
                r#"["repository-policy"]"#,
            ),
        };
        map.push_str(&format!(
            "[[files]]\npattern=\"{pattern}\"\nkind=\"{kind}\"\nadmission_plane=\"{plane}\"\n\
             produced_by=\"none\"\nconsumed_by={readers}\nverified_by={checks}\n\
             artifact_id=\"none\"\nruntime_disposition=\"committed-source\"\n"
        ));
    }
    super::scope(&[
        ("Meta/FILEMAP.toml", Some(map.as_bytes())),
        (
            "Meta/domains.yaml",
            Some(b"domains:\n  Carrier:\n    stratum: S0\n    definition: The golden integer carrier.\n"),
        ),
    ])
    .policy
}

fn check_registered_paths(
    policy: &manifest::Policy,
    paths: &[&str],
    expected: &[(i32, &str, &str)],
) {
    let mut current = Snapshot::default();
    for &path in paths {
        put(&mut current, path, Some(b"\n"));
    }
    let rows = crate::source_entry::rules::path_findings(&current, policy).unwrap();
    assert_eq!(rows.len(), expected.len(), "{rows:?}");
    for (row, &(rule, path, message)) in rows.iter().zip(expected) {
        let title = match rule {
            0 => "Repository entry shape",
            15 => "Machine field and GID grammar",
            _ => unreachable!(),
        };
        assert_eq!((row.rule, row.title.as_str()), (rule, title), "{path}");
        assert_eq!((row.severity, row.effect), (2, 1), "{path}");
        assert_eq!(row.path.0, Some(path.encode_utf16().collect()), "{path}");
        assert_eq!(
            row.message.0,
            Some(message.encode_utf16().collect()),
            "{path}"
        );
    }
}

// The current entry selects every path and fixes the SL-015 descriptor.
// Exercise the optional scope and numeric descriptor at the shared evaluator.
fn check_path_pass<'a>(
    policy: &manifest::Policy,
    paths: &[&'a str],
    mode: u32,
    stamp: (i32, i32),
    selected: Option<&[&str]>,
    expected: &[(i32, &str, &str)],
) -> Vec<&'a str> {
    use crate::coordinates::Event;
    use std::cell::{Cell, RefCell};

    let names: Vec<Vec<_>> = paths
        .iter()
        .map(|path| path.encode_utf16().collect())
        .collect();
    let visited = RefCell::new(Vec::new());
    let next = Cell::new(0usize);
    crate::finding_order::evaluate_with(
        mode,
        &names.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        &|event, index, x, y, severity, effect| {
            let path = paths[index as usize];
            match event {
                Event::Scope => {
                    visited.borrow_mut().push(path);
                    Ok((u32::from(selected.is_none_or(|s| s.contains(&path))), 0, 0))
                }
                Event::Match => Ok(policy.lookup(if x.is_empty() { path } else { x })),
                Event::Domain => {
                    assert!(path.starts_with("D5/"), "{path}");
                    assert_eq!(x, "S0");
                    assert!(matches!(y, "Carrier" | "Unknown"));
                    match policy.domains.get(y) {
                        Some(&registered) => Ok((3, 0, registered)),
                        None => Ok((1, 0, 0)),
                    }
                }
                Event::Shape | Event::Policy => {
                    let i = next.get();
                    assert_eq!((event as i32, path, x), expected[i]);
                    if event == Event::Shape {
                        assert_eq!((y, severity, effect), ("Repository entry shape", 2, 1));
                    } else {
                        assert_eq!(y, "");
                        assert_eq!((severity, effect), stamp);
                    }
                    next.set(i + 1);
                    Ok((0, 0, 0))
                }
                _ => panic!("unexpected {event:?} for {path}"),
            }
        },
        stamp.0,
        stamp.1,
    )
    .unwrap();
    assert_eq!(next.get(), expected.len());
    visited.into_inner()
}

const OUTSIDE: &str = "path is outside the FILEMAP Evidence policy or controlled domain vocabulary";

#[test]
fn registered_path_findings_precede_composition_in_utf16_scope_order() {
    let policy = registered_policy(false);
    let a = "Blueprint/A.csproj";
    let b = "Blueprint/B.csproj";
    let c = "Blueprint/C.csproj";
    let supplementary = "Blueprint/\u{10000}.txt";
    let private = "Blueprint/\u{e000}.txt";
    let unknown = "D5/S0/Unknown/Ring.lean";
    let paths = [private, c, unknown, supplementary, b, a];
    let shape = "noncanonical Blueprint artifact: path is not a canonical semantic artifact";
    let composition = "Blueprint composition root allows at most one direct .csproj";
    let expected = [
        (0, supplementary, shape),
        (0, private, shape),
        (15, unknown, OUTSIDE),
        (15, b, composition),
        (15, c, composition),
    ];
    check_registered_paths(&policy, &paths, &expected);
    assert_eq!(
        check_path_pass(&policy, &paths, 3, (1, 0), None, &expected),
        [a, b, c, supplementary, private, unknown, a]
    );
    let visited = check_path_pass(
        &policy,
        &paths,
        3,
        (1, 0),
        Some(&[b, private, unknown]),
        &expected[1..],
    );
    assert_eq!(visited, [a, b, c, supplementary, private, unknown, a, b]);
    check_registered_paths(&policy, &[a], &[]);
    check_registered_paths(&policy, &paths, &expected);
}

#[test]
fn experimental_materials_precede_registration_conflicts_and_coordinate_errors() {
    use crate::source_entry::rules;

    let policy = registered_policy(true);
    let bad = "Evidence/D5/S0/Unknown/raw.json";
    let external = "Evidence/D5/experiments/D5-X0001.result.json";
    let orphan = "Reg/D5/X_Assumptions/Ring.lean";
    let owner = "D5/X_Assumptions/Ring.lean";
    let formal = "D5/S0/Carrier/Algebra/Ring.lean";
    let definition = "Blueprint/D5/S0/Carrier/Algebra/Ring.scribe.cs";
    let unknown = "D5/S0/Unknown/Ring.lean";
    let paths = [orphan, external, definition, bad, formal, unknown];
    assert_eq!(policy.lookup(bad).1, 2);
    assert_eq!(policy.lookup(external).1, 2);
    assert_eq!(policy.lookup(orphan).1, 1);
    assert_eq!(policy.lookup(owner).1, 0);
    let experimental = concat!(
        "experimental programs, data and reports belong in the separate ",
        "trureturing-experiments repository; only the reports entrypoint, ",
        "licenses and notices may remain here"
    );
    let expected = [
        (15, unknown, OUTSIDE),
        (
            0,
            bad,
            "path must match exactly one FILEMAP entry; matches=2",
        ),
        (0, external, experimental),
        (0, orphan, "noncanonical Reg declaration artifact"),
    ];
    check_registered_paths(&policy, &paths, &expected);
    for mode in [1, 3] {
        assert_eq!(
            check_path_pass(&policy, &paths, mode, (42, -1), None, &expected),
            [definition, formal, unknown, bad, external, orphan]
        );
    }
    for item in expected {
        assert!(!rules::valid_path(item.1, &policy).unwrap());
        assert!(check_path_pass(&policy, &[item.1], 0, (0, 0), None, &[item]).is_empty());
    }
    assert!(rules::resolved(formal, &policy).unwrap());
    assert!(rules::valid_path(definition, &policy).unwrap());
    assert!(!rules::resolved(definition, &policy).unwrap());

    let restored = registered_policy(false);
    assert_eq!(restored.lookup(bad).1, 1);
    assert_eq!(restored.lookup(external).1, 1);
    assert_eq!(restored.lookup(owner).1, 1);
    assert!(rules::valid_path(orphan, &restored).unwrap());
    check_registered_paths(
        &restored,
        &paths,
        &[
            (15, unknown, OUTSIDE),
            (
                0,
                bad,
                "noncanonical Evidence artifact: Evidence filename needs module.selector.kind",
            ),
            (0, external, experimental),
        ],
    );
    check_registered_paths(&policy, &paths, &expected);
}

#[test]
fn problem_pool_and_retired_digestion_paths_require_registration_and_shape() {
    use crate::source_entry::rules;

    let policy = registered_policy(false);
    let top = Some("unknown top-level artifact");
    let meta = Some("unknown Meta artifact");
    let atom = "Meta/Digestion/atoms/sha256";
    let hash = "a".repeat(64);
    for (path, count, error) in [
        ("Problems/wall-sun-sun-golden-unit-lift.md", 1, None),
        ("Problems/sub/x.md", 1, top),
        ("Problems/index.json", 1, top),
        ("Problems/Foo.md", 1, top),
        ("Problems/wall-sun-sun.md.bak", 1, top),
        ("Problems/.md", 1, top),
        (
            "ProblemsX/a.md",
            0,
            Some("path must match exactly one FILEMAP entry; matches=0"),
        ),
        ("Generated/echo-residuals/source-a.md", 1, top),
        (
            &format!("Meta/Digestion/formalizations/{hash}.v1.json"),
            1,
            meta,
        ),
        (&format!("{atom}/{}", "a".repeat(63)), 1, meta),
        (&format!("{atom}/{}", "A".repeat(64)), 1, meta),
        (&format!("{atom}/{hash}/extra"), 1, meta),
        (&format!("{atom}/{hash}"), 1, None),
    ] {
        assert_eq!(policy.lookup(path).1, count, "{path}");
        assert_eq!(
            rules::valid_path(path, &policy).unwrap(),
            error.is_none(),
            "{path}"
        );
        assert!(!rules::resolved(path, &policy).unwrap(), "{path}");
        assert!(crate::gid::resolved_gid(path).is_none(), "{path}");
        let expected = error.map(|message| (0, path, message));
        check_registered_paths(&policy, &[path], expected.as_slice());
    }
}

#[test]
fn evidence_keys_require_valid_kinds_and_paths_but_never_decode_text() {
    let mut scope = empty();
    let mut map = FILEMAP.to_vec();
    map.extend_from_slice(br#"evidence.artifact_kinds.csv={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#);
    put(&mut scope.inputs.current, "Meta/FILEMAP.toml", Some(&map));
    scope.policy = manifest::load(&scope.inputs.current).unwrap();
    for stem in [
        "S2/A/Ring.x",
        "S2/A/Ring.z",
        "S2/A/Other.x",
        "S2/Bad/Other.x",
    ] {
        for kind in ["txt", "zzz", "csv"] {
            if stem == "S2/A/Other.x" && kind == "txt" {
                continue;
            }
            put(
                &mut scope.inputs.current,
                &format!("Evidence/D5/{stem}.{kind}"),
                Some(&[0xff]),
            );
        }
    }
    let paths = ["Evidence/D5/S2/A/Ring.x.csv", "Evidence/D5/S2/A/Ring.x.txt"];
    let expected = paths.map(|p| {
        (
            p.to_owned(),
            format!(
                "evidence selector has multiple artifact kinds: {}",
                paths.join(", ")
            ),
        )
    });
    assert_eq!(messages(scope.evidence_selectors().unwrap()), expected);
}

#[test]
fn machine_fields_keep_all_six_passes_in_order_and_discard_rows_on_error() {
    let mut scope = empty();
    let mut map = FILEMAP.to_vec();
    map.extend_from_slice(br#"evidence.artifact_kinds.csv={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#);
    let now = &mut scope.inputs.current;
    put(now, "Meta/FILEMAP.toml", Some(&map));
    scope.policy = manifest::load(now).unwrap();
    for name in ["B", "A"] {
        put(
            now,
            &format!("D5/S2/A/{name}.lean"),
            Some(header("G").as_bytes()),
        );
    }
    for kind in ["txt", "csv"] {
        put(now, &format!("Evidence/D5/S2/A/Ring.x.{kind}"), Some(b""));
    }
    let bad = header("α").replace("[]", "[bad]");
    put(now, "D5/S2/A/C.lean", Some(bad.as_bytes()));
    let managed = Path::new("install/managed");
    for fail in [false, true, false] {
        if fail {
            put(
                &mut scope.inputs.current,
                "Meta/ci-checks.json",
                Some(b"\xff"),
            );
            assert!(scope.machine_fields(managed).unwrap_err().contains("[FF]"));
            continue;
        }
        scope
            .inputs
            .current
            .files
            .shift_remove("Meta/ci-checks.json");
        let rows = messages(scope.machine_fields(managed).unwrap());
        assert_eq!(rows.len(), 11, "{rows:?}");
        assert_eq!(rows[0].0, "Reg/lake-manifest.json");
        assert!(
            rows[1..4]
                .iter()
                .all(|(_, m)| m.contains("Inspector agreement command"))
        );
        assert!(
            rows[4..6]
                .iter()
                .all(|(_, m)| m.starts_with("duplicate GID "))
        );
        assert!(
            rows[6..8]
                .iter()
                .all(|(_, m)| m.starts_with("evidence selector "))
        );
        assert_eq!(rows[8].0, "Meta/ci-checks.json");
        assert!(rows[9].1.starts_with("GID violates"));
        assert!(rows[10].1.starts_with("anchor 'bad'"));
    }
}
