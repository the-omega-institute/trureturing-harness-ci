use super::*;

const B: &str = "D5/B/S0/Carrier/Ring";
const E: &str = "D5/E/S0/Carrier/Ring.result--json";
const WAIVER: &str = "none(waiver:reason)";
const MISSING_B: &str = "missing mirror Blueprint/D5/S0/Carrier/Ring.md";
const MISSING_E: &str = "missing evidence mirror Evidence/D5/S0/Carrier/Ring.result.json";
const INVALID_B: &str = "mirror-B must be a full GID or explicit waiver";
const INVALID_E: &str = "mirror-E must be a full GID or explicit waiver";

fn header(b: &str, e: &str) -> String {
    format!(
        "/- GID: owner\n   generality: I\n   mirror-B: {b}\n   mirror-E: {e}\n   anchors: []\n   digest: ok -/\n"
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
    let rows = scope.current_mirrors().unwrap();
    assert_eq!(rows.len(), expected.len(), "{rows:?}");
    for (row, (path, message)) in rows.iter().zip(expected) {
        assert_eq!(row.path, Some(path.encode_utf16().collect()));
        assert_eq!(row.message, Some(message.encode_utf16().collect()));
        assert_eq!(row.effect, None);
    }
}

#[test]
fn current_files_in_snapshot_order_even_outside_the_report() {
    let mut scope = empty();
    check(&scope, &[]);
    let z = "D5/X_Frontier/Z.lean";
    let a = "D5/A.lean";
    let now = &mut scope.inputs.current;
    for path in [
        "Reg/D5/X.lean",
        "d5/X.lean",
        "D5/C.LEAN",
        "D5.lean",
        "D5/A.lean.md",
    ] {
        put(now, path, Some(&[0xff]));
    }
    put(now, z, Some(header(B, E).as_bytes()));
    put(now, "D5/Unknown.lean", None);
    put(
        now,
        a,
        Some(header("none(waiver:\u{85}\u{3000})", B).as_bytes()),
    );
    let expected = [
        (z, MISSING_B),
        (z, MISSING_E),
        (a, "mirror-B waiver has no reason"),
        (a, INVALID_E),
    ];
    check(&scope, &expected);
    scope
        .files
        .insert(a.into(), AuthenticatedModule::duplicate_fixture(a, vec![]));
    check(&scope, &expected);
    assert!(scope.files[a].duplicate_materials_unread());
}

#[test]
fn only_exact_current_file_membership_matters_for_resolved_gids() {
    let mut scope = empty();
    let p = "D5/.lean";
    let b = "Blueprint/D5/S0/Carrier/Ring.md";
    let e = "Evidence/D5/S0/Carrier/Ring.result.json";
    let now = &mut scope.inputs.current;
    put(
        now,
        p,
        Some(header(&format!("\u{a0}{B} "), &format!("{E}\t")).as_bytes()),
    );
    now.inventory.insert(b.into(), Some("100644".into()));
    put(now, "Evidence/D5/S0/Carrier/Ring.result.JSON", None);
    let mut old = Snapshot::default();
    put(&mut old, e, None);
    scope.inputs.baseline = Some(old);
    check(&scope, &[(p, MISSING_B), (p, MISSING_E)]);
    put(&mut scope.inputs.current, b, None);
    put(&mut scope.inputs.current, e, Some(b"not JSON"));
    check(&scope, &[]);
}

#[test]
fn only_ordinary_headers_and_a_nonblank_digest_enable_the_checks() {
    let mut scope = empty();
    let p = "D5/X.lean";
    let valid = header(B, E);
    for bad in [
        format!("\u{feff}{valid}"),
        valid.replace('\n', "\r\n"),
        valid.replace("ok", "\t\u{2007}"),
        valid.replace("[]", "[lit/a2024a,\n     lit/b2023b]"),
        valid.replace("generality: I", "generality: i"),
        header("", E),
        header(B, ""),
    ] {
        put(&mut scope.inputs.current, p, Some(bad.as_bytes()));
        check(&scope, &[]);
    }
    for good in [
        valid.replace("   digest:", "   utility: \n   digest:"),
        valid.replace("ok -/", "  -/ ok -/trailing"),
        valid.replace("[]", "[noncanonical]"),
    ] {
        put(&mut scope.inputs.current, p, Some(good.as_bytes()));
        check(&scope, &[(p, MISSING_B), (p, MISSING_E)]);
    }
}

#[test]
fn waivers_and_gid_families_use_the_issued_decisions() {
    let mut scope = empty();
    let p = "D5/S0/A/M.lean";
    for (b, e, messages) in [
        ("none(waiver:))", "none(waiver:\u{200b})", vec![]),
        (
            "none(waiver:)",
            "none(waiver:\t)",
            vec![
                "mirror-B waiver has no reason",
                "mirror-E waiver has no reason",
            ],
        ),
        ("  ", "none(waiver:x)!", vec![INVALID_B, INVALID_E]),
        (E, B, vec![INVALID_B, INVALID_E]),
        (
            "D5/B/S0/A/M.x",
            "D5/E/kernels/Proof--json",
            vec![INVALID_B, INVALID_E],
        ),
        (
            "D5/B/S0/A/A/M",
            "D5/E/experiments/D5-X0001.out--txt",
            vec![
                INVALID_B,
                "missing evidence mirror Evidence/D5/experiments/D5-X0001.out.txt",
            ],
        ),
        (
            "D5/B/X_Assumptions/M",
            "D5/E/kernels/Proof.out--json",
            vec![
                "missing mirror Blueprint/D5/X_Assumptions/M.md",
                "missing evidence mirror Evidence/D5/kernels/Proof.out.json",
            ],
        ),
        (WAIVER, WAIVER, vec![]),
    ] {
        put(&mut scope.inputs.current, p, Some(header(b, e).as_bytes()));
        check(
            &scope,
            &messages.into_iter().map(|m| (p, m)).collect::<Vec<_>>(),
        );
    }
}

#[test]
fn full_text_fault_discards_earlier_findings_and_a_fresh_read_recovers() {
    let mut scope = empty();
    let first = "D5/A.lean";
    put(
        &mut scope.inputs.current,
        first,
        Some(header(B, E).as_bytes()),
    );
    let mut bad = header(WAIVER, WAIVER).into_bytes();
    let index = bad.len() + 8;
    bad.extend_from_slice(b"1\n2\n3\n4\n\xff");
    put(&mut scope.inputs.current, "D5/B.lean", Some(&bad));
    put(&mut scope.inputs.current, "D5/C.lean", Some(&[0xfe]));
    assert_eq!(
        scope.current_mirrors().unwrap_err(),
        format!(
            "Unable to translate bytes [FF] at index {index} from specified code page to Unicode."
        )
    );
    put(&mut scope.inputs.current, "D5/B.lean", None);
    assert_eq!(
        scope.current_mirrors().unwrap_err(),
        "Unable to translate bytes [FE] at index 0 from specified code page to Unicode."
    );
    put(&mut scope.inputs.current, "D5/C.lean", None);
    check(&scope, &[(first, MISSING_B), (first, MISSING_E)]);
}
