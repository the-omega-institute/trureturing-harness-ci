use super::*;

fn scope(files: &[(&str, Option<&[u8]>)]) -> CheckedScope {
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

const Z: &str = "Blueprint/Z.scribe.cs";
const A: &str = "Blueprint/.scribe.cs";
const B: &str = "Blueprint/nested/𝒳.md.scribe.cs";

fn check(row: &Finding, name: &str, kind: &str, n: i32) {
    assert_eq!(row.path, Some(name.encode_utf16().collect()));
    let expected = format!(
        "legacy Scribe constructor {kind} is present {n} time(s); the Scribe migration retired it; use the report-derived interface"
    );
    assert_eq!(row.message, Some(expected.encode_utf16().collect()));
    assert_eq!(row.effect, None);
}

#[test]
fn scans_only_lexical_sources_and_passes_the_original_text() {
    let skipped = [
        "blueprint/X.scribe.cs",
        "Blueprint/X.scribe.CS",
        "Blueprint/X.md",
        "Docs/Blueprint/X.scribe.cs",
        "BlueprintX/X.scribe.cs",
        "Blueprint/X.scribe.cs.md",
    ];
    let mut current = scope(&[]);
    for name in skipped {
        put(&mut current.inputs.current, name, Some(&[255]));
    }
    assert!(
        current
            .scribe_legacy_constructor_budget(|_| panic!("unselected"))
            .unwrap()
            .is_empty()
    );
    let raw = "\u{feff}DefinitionDsl.Header(\r\n𝒟\0";
    put(&mut current.inputs.current, Z, Some(raw.as_bytes()));
    put(&mut current.inputs.current, B, None);
    put(&mut current.inputs.current, A, Some(b""));
    let mut calls = Vec::new();
    let rows = current
        .scribe_legacy_constructor_budget(|text| {
            calls.push(text.to_owned());
            Ok([0; 8])
        })
        .unwrap();
    assert!(rows.is_empty());
    assert_eq!(calls, [raw, "", ""]);
}

#[test]
fn snapshot_order_then_kind_order_with_fresh_counts_per_source() {
    let current = scope(&[(Z, Some(b"all")), (B, Some(b"header")), (A, Some(b"all"))]);
    let mut calls = Vec::new();
    let rows = current
        .scribe_legacy_constructor_budget(|text| {
            calls.push(text.to_owned());
            Ok(match text {
                "all" => [1, 1, 1, 1, 3, 1, 2, 1],
                "header" => [0, 0, 0, 0, 0, 0, 1, 0],
                _ => panic!("unexpected source"),
            })
        })
        .unwrap();
    assert_eq!(calls, ["all", "header", "all"]);
    assert_eq!(rows.len(), 17);
    for (name, start) in [(Z, 0), (A, 9)] {
        for (row, (kind, n)) in rows[start..].iter().zip([
            ("DescribeTheorem", 1),
            ("DescribeDefinition", 1),
            ("DescribeProposition", 1),
            ("DescribeLemma", 1),
            ("LeanTheorem", 3),
            ("LeanDeclarationRefCreate", 1),
            ("Header", 2),
            ("UnassessedProvenance", 1),
        ]) {
            check(row, name, kind, n);
        }
    }
    check(&rows[8], B, "Header", 1);
}

#[test]
fn absent_owner_is_skipped_before_reading_or_counting() {
    let paths = [Z, "docs/A", B, A].map(str::to_owned);
    let mut calls = Vec::new();
    let rows = crate::finding_order::scoped_constructor_budget(paths.iter(), |path| {
        calls.push(path.to_owned());
        Ok((path == B).then_some([0, 0, 0, 0, 0, 1, 0, 0]))
    })
    .unwrap();
    assert_eq!(calls, [Z, B, A]);
    assert_eq!(rows.len(), 1);
    check(&rows[0], B, "LeanDeclarationRefCreate", 1);
}

#[test]
fn scanner_and_decode_errors_stop_at_first_failure_and_recover() {
    let mut current = scope(&[(Z, Some(b"first")), (B, Some(b"bad")), (A, Some(b"a\xff"))]);
    let count = |text: &str| {
        if text == "bad" {
            Err("Value cannot be null. (Parameter 'source')".to_owned())
        } else {
            Ok([0, 0, 0, 0, 1, 0, 0, 0])
        }
    };
    assert_eq!(
        current.scribe_legacy_constructor_budget(count).unwrap_err(),
        "Value cannot be null. (Parameter 'source')"
    );
    put(&mut current.inputs.current, B, Some(b"second"));
    let mut calls = Vec::new();
    assert_eq!(
        current
            .scribe_legacy_constructor_budget(|text| {
                calls.push(text.to_owned());
                count(text)
            })
            .unwrap_err(),
        "Unable to translate bytes [FF] at index 1 from specified code page to Unicode."
    );
    assert_eq!(calls, ["first", "second"]);
    put(&mut current.inputs.current, A, Some(b"third"));
    let rows = current.scribe_legacy_constructor_budget(count).unwrap();
    assert_eq!(rows.len(), 3);
    for (row, path) in rows.iter().zip([Z, B, A]) {
        check(row, path, "LeanTheorem", 1);
    }
}

#[test]
fn current_catalog_uses_verified_records_and_the_original_snapshot() {
    use crate::source_entry::scoped::DescribeLatexRecord;
    let scope = scope(&[(Z, Some(b"original"))]);
    let path: Vec<_> = "Blueprint/other.scribe.cs".encode_utf16().collect();
    let kind = b"lemma".map(u16::from);
    let record = DescribeLatexRecord {
        node_id: &[65],
        definition_path: &path,
        kind: Some(&kind),
        has_valid_latex: true,
        formula_provenance: None,
        projection_failure_reason: None,
    };
    let managed = Path::new("install/managed");
    for fail in [false, true, false] {
        let mut calls = 0;
        let out = scope.current_rules(managed, Some(std::slice::from_ref(&record)), |source| {
            assert_eq!(source, "original");
            calls += 1;
            if fail {
                Err("scanner failed".into())
            } else {
                Ok([0, 0, 0, 0, 0, 0, 2, 0])
            }
        });
        assert_eq!(calls, 1);
        if fail {
            assert_eq!(out.exit, 2);
            assert!(out.stdout.is_empty());
            assert_eq!(
                out.stderr,
                "Rule catalog execution failed closed: scanner failed\n"
            );
            continue;
        }
        assert_eq!(out.exit, 1, "{}", out.stderr);
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let rows: Vec<_> = v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| matches!(r["RuleId"]["Value"].as_str(), Some("SL-023" | "SL-026")))
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["Path"], "Blueprint/other.scribe.cs");
        // The explicit Block finding also overrides the default warning.
        assert_eq!(rows[0]["DisplaySeverity"], 2);
        assert_eq!(rows[0]["AdmissionEffect"], 1);
        assert_eq!(rows[1]["Path"], Z);
        assert_eq!(rows[1]["DisplaySeverity"], 2);
        assert_eq!(rows[1]["AdmissionEffect"], 1);
    }
    let invalid = DescribeLatexRecord {
        kind: None,
        ..record
    };
    let out = scope.current_rules(managed, Some(&[invalid]), |_| panic!("SL-023 failed first"));
    assert_eq!(out.exit, 2);
    assert!(
        out.stderr
            .contains("Value cannot be null. (Parameter 'kind')")
    );
}
