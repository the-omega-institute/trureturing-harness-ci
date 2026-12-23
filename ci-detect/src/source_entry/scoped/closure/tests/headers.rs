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
    put(
        &mut inputs.current,
        "Meta/domains.yaml",
        Some(b"domains: {A: {stratum: S2, definition: text}}"),
    );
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
fn current_stamps_both_rules_even_without_lean_targets() {
    let mut scope = empty();
    put(&mut scope.inputs.current, "D5/A.lean", Some(b"prelude"));
    put(
        &mut scope.inputs.current,
        "Blueprint/Metallic/X.md",
        Some(b""),
    );
    let out = scope.current_rules(
        Path::new("install/managed"),
        || {
            Ok(|id| {
                assert!(!matches!(id, 12 | 21));
                Ok(vec![])
            })
        },
        || Ok(Canonical::Accepted),
    );
    assert_eq!(out.exit, 1, "{}", out.stderr);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rows = v["diagnostics"].as_array().unwrap();
    for (id, path, message) in [
        ("SL-012", "D5/A.lean", INVALID),
        (
            "SL-021",
            "Blueprint/Metallic/X.md",
            "Metallic 未实例化(压力未至,D5-T0009)",
        ),
    ] {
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
    let mut scope = empty();
    let path = "D5/S0/A/M.lean";
    let good = header(GID);
    for bad in [
        format!("\u{feff}{good}"),
        good.replace('\n', "\r\n"),
        header(""),
        good.replace("ok", " \t"),
        good.replace("[]", "[lit/a2024a,\n   lit/b2024b]"),
    ] {
        put(&mut scope.inputs.current, path, Some(bad.as_bytes()));
        check(&scope, &[(path, INVALID)]);
    }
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
