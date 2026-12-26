//! All external selection and enumeration boundaries are supplied in memory.
//! File contents below are inert scan tokens, XML and solution records.
use architecture_policy::{FailureKind, File, Inputs, METHODS, Observation, Outcome, evaluate};
use std::{fs, io, path::Path};

const BRIDGE: &str = "tools/TestSupport/StrataLint.TestSupport/TestScratchRoot.cs";
const TOKENS: &str = "internal static class TestEnvironmentBridge\rinternal static DateTime UtcNow()\ninternal static void PauseBeforeCleanupRetry()\nTimeProvider.System.GetUtcNow()\r\nretryPause.Wait(25)";
const D5: &str = "D5/X_Frontier/Hearts.lean";
const ANCHOR: &str =
    "tools/tests/StrataLint.ArchitectureTests/RepositoryIo/WorkflowTestProhibitionTests.cs";
const EXEMPT: &str = "tools/tests/StrataLint.Tests/Admission/ReviewRegressionTests.Helpers.cs";
const SYNTHETIC: &str = "tools/tests/StrataLint.Tests/Rules/JudgeSurfaceRevisionRuleTests.cs";
const REAL: &str = "TestRepositoryLayout.FindRoot() .github/workflows";
const SLN: &str = r#"Project(x) = "Trureturing.Truth.Tests", "tests\Trureturing.Truth.Tests\Trureturing.Truth.Tests.csproj", y"#;

fn file<'a>(relative_path: &'a str, full_path: &'a Path) -> File<'a> {
    File {
        relative_path,
        full_path,
    }
}

fn empty(path: &Path) -> Inputs<'_> {
    Inputs {
        files: &[],
        tests: &[],
        d5: &[],
        solution: path,
        functional: path,
        architecture: path,
        scribe: path,
    }
}

fn failure(row: &Observation, expected: FailureKind) -> &str {
    let Outcome::Failed { kind, message } = &row.outcome else {
        panic!("{} passed", row.display_name)
    };
    assert_eq!(*kind, expected);
    message
}

fn assertion(row: &Observation) -> &str {
    failure(row, FailureKind::Assertion)
}

fn project(owners: &[&str], support: &[&str]) -> String {
    let mut xml = String::from(
        r#"<Project xmlns:p="urn:test"><ItemGroup><p:ProjectReference p:Include="ignored"/><Other Include="ignored"/>"#,
    );
    let paths = owners
        .iter()
        .map(|s| format!("../../StrataLint.{s}/StrataLint.{s}.csproj"))
        .chain(support.iter().map(|s| {
            format!("../../TestSupport/StrataLint.{s}TestSupport/StrataLint.{s}TestSupport.csproj")
        }));
    for path in paths.rev() {
        xml.push_str(&format!("<p:ProjectReference Include=\"{path}\"/>"));
    }
    xml.push_str("</ItemGroup></Project>");
    xml
}

fn reference_projects() -> [String; 3] {
    [
        project(
            &["Cli"],
            &[
                "Admission",
                "Cli",
                "Configuration",
                "DeclaredTemplate",
                "Lean",
                "Process",
                "Registration",
                "Rule",
                "",
            ],
        ),
        project(
            &[
                "Cli",
                "Configuration",
                "Engine",
                "FileMap",
                "Scribe",
                "TestEvidence",
            ],
            &["Admission", "Configuration", "Process", "Registration", ""],
        ),
        project(&["Scribe"], &["Registration", ""]),
    ]
}

#[test]
fn complete_inputs_execute_all_methods_in_order() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = |s: &str| tmp.path().join(s);
    let (f, a, s, sl, bridge, anchor, exempt) = (
        path("f"),
        path("a"),
        path("s"),
        path("solution"),
        path("bridge"),
        path("anchor"),
        path("exempt"),
    );
    for (path, xml) in [&f, &a, &s].into_iter().zip(reference_projects()) {
        fs::write(path, xml)?;
    }
    fs::write(&sl, format!("\u{feff} {SLN}\r{SLN}"))?;
    fs::write(&bridge, TOKENS)?;
    fs::write(&anchor, "")?;
    fs::write(&exempt, "\".github\"\u{2003},\t\"workflows\"")?;
    let protected = file(D5, &sl);
    let tests = [file(ANCHOR, &anchor), file(EXEMPT, &exempt)];
    let files = [protected, tests[0], tests[1], file(BRIDGE, &bridge)];
    let inputs = Inputs {
        files: &files,
        d5: &[protected],
        tests: &tests,
        solution: &sl,
        functional: &f,
        architecture: &a,
        scribe: &s,
    };
    let rows = evaluate(inputs);
    let mut ids = std::collections::HashSet::new();
    for (method, row) in METHODS.iter().zip(&rows) {
        assert_eq!(row.outcome, Outcome::Passed, "{}", row.display_name);
        assert_eq!(row, &method.execute(inputs));
        assert_eq!(row.assembly, "StrataLint.ArchitectureTests");
        assert_eq!(
            row.display_name,
            format!("{}.{}", row.class_name, row.method_name)
        );
        assert!(ids.insert(row.test_id));
    }
    assert_eq!(ids.len(), 13);
    assert_eq!(rows[0].test_id, "fa387231-1f11-8429-8a9c-67c42731fa3f");
    assert_eq!(rows[12].test_id, "6e3f9a08-0e02-29b8-ce0b-0121a293febd");
    // A previously successful run cannot conceal a new read or parsing error.
    fs::remove_file(&f)?;
    fs::write(&a, "<broken>")?;
    let rerun = evaluate(inputs);
    assert!(failure(&rerun[10], FailureKind::InvalidOperation).contains(&*f.display().to_string()));
    assert!(
        failure(&rerun[11], FailureKind::UnsupportedSyntax).contains(&*a.display().to_string())
    );
    assert_eq!(rerun[12], rows[12]);
    Ok(())
}

#[test]
fn calls_are_balanced_raw_sensitive_and_sorted_by_utf16() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    fs::write(
        p,
        concat!(
            "\"\"\"BoundedProcessRunner.Run(HangGuard)\"\"\"\r\n",
            "BoundedProcessRunner.Run(ok) HangGuard\r",
            "BoundedProcessRunner.Run(nested(),HangDetectionBudget)\n",
            "BoundedProcessRunner.Run(HangGuard) BoundedProcessRunner.Run(HangGuard"
        ),
    )?;
    let files = [
        file("tools/tests/\u{e000}.cs", p),
        file("tools/tests/😀.cs", p),
        file("tools/tests/TestProcessRunner.cs", p),
        file("tools/tests/x.CS", p),
        file("tools/src/a.cs", p),
    ];
    let row = METHODS[0].execute(Inputs {
        files: &files,
        ..empty(p)
    });
    assert!(assertion(&row).contains("相反:tools/tests/😀.cs:2, tools/tests/😀.cs:3, tools/tests/😀.cs:3, tools/tests/\u{e000}.cs:2, tools/tests/\u{e000}.cs:3, tools/tests/\u{e000}.cs:3。"));
    Ok(())
}

#[test]
fn physical_build_segments_exclude_only_the_budget_scan() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let obj = tmp.path().join("obj");
    fs::create_dir(&obj)?;
    let p = obj.join("blob");
    let q = tmp.path().join("other");
    fs::write(&p, format!("{TOKENS}\nTimeSpan.FromSeconds(30)"))?;
    fs::write(&q, "TimeSpan.FromSeconds(30)TimeSpan.FromSeconds(30)")?;
    let files = [
        file(BRIDGE, &p),
        file("tools/bin/x.cs", &q),
        file("else/y.cs", &q),
    ];
    let i = Inputs {
        files: &files,
        ..empty(&p)
    };
    assert_eq!(
        assertion(&METHODS[1].execute(i)),
        "Assert.Empty() Failure: Collection was not empty\nCollection: [\"tools/bin/x.cs: 2\"]"
    );
    assert_eq!(METHODS[2].execute(i).outcome, Outcome::Passed);
    let duplicate = [files[0], files[0]];
    assert!(
        assertion(&METHODS[2].execute(Inputs {
            files: &duplicate,
            ..i
        }))
        .contains("2 matching items")
    );
    Ok(())
}

#[test]
fn bridge_preserves_locations_multiplicity_and_first_failure() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("bridge");
    let q = tmp.path().join("other");
    let files = [file(BRIDGE, &p), file("tools/tests/other.cs", &q)];
    let i = Inputs {
        files: &files,
        ..empty(&p)
    };
    fs::write(&p, "retryPause.Wait(25)")?;
    fs::write(&q, "TimeProvider.System.GetUtcNow()")?;
    assert!(assertion(&METHODS[2].execute(i)).contains("Actual:   [\"tools/tests/other.cs\"]"));
    fs::write(&p, TOKENS)?;
    assert!(assertion(&METHODS[2].execute(i)).contains("↑ (pos 1)"));
    fs::write(&q, "")?;
    fs::write(&p, "TimeProvider.System.GetUtcNow()\nretryPause.Wait(25)")?;
    assert_eq!(
        assertion(&METHODS[2].execute(i)),
        "Assert.Contains() Failure: Sub-string not found\nString:    \"TimeProvider.System.GetUtcNow()\\nretryPaus\"···\nNot found: \"internal static class TestEnvironmentBrid\"···"
    );
    fs::write(&p, TOKENS)?;
    assert_eq!(METHODS[2].execute(i).outcome, Outcome::Passed);
    Ok(())
}

#[test]
fn declared_d5_is_an_independent_ordered_projection() {
    let p = Path::new("never-read");
    let a = file(D5, p);
    let b = file("D5/notes", p);
    let files = [a, b, file("D50/z", p)];
    for declared in [&[b, a][..], &[a][..], &[a, b, b][..]] {
        let i = Inputs {
            files: &files,
            d5: declared,
            ..empty(p)
        };
        assert!(assertion(&METHODS[3].execute(i)).starts_with("Assert.Equal()"));
        assert_eq!(METHODS[4].execute(i).outcome, Outcome::Passed);
    }
    assert!(assertion(&METHODS[3].execute(empty(p))).starts_with("Assert.NotEmpty()"));
    for d5 in [&[][..], &[b][..]] {
        assert!(
            assertion(&METHODS[4].execute(Inputs { d5, ..empty(p) }))
                .starts_with("Assert.NotEmpty()")
        );
    }
    let d5 = [file("D5/else.lean", p)];
    assert!(
        assertion(&METHODS[4].execute(Inputs {
            d5: &d5,
            ..empty(p)
        }))
        .contains("Tuple (\"D5/else.lean\", \"never-read\")")
    );
}

#[test]
fn workflow_broad_and_real_scans_have_distinct_ordered_surfaces() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let tests = [file(SYNTHETIC, p), file(EXEMPT, p), file(ANCHOR, p)];
    let i = Inputs {
        tests: &tests,
        ..empty(p)
    };
    fs::write(
        p,
        "RepositoryLayout.FindRoot(); .github/workflows\rRepositoryLayout.FindRoot()\r.github/workflows\n.github/workflows RepositoryLayout.FindRoot()",
    )?;
    for method in &METHODS[5..9] {
        assert_eq!(method.execute(i).outcome, Outcome::Passed);
    }
    fs::write(p, format!("x\r{REAL} {REAL}\r\n{REAL}"))?;
    assert!(assertion(&METHODS[7].execute(i)).contains("Item found in set"));
    let real = METHODS[8].execute(i);
    assert!(assertion(&real).ends_with(&format!(
        "  {SYNTHETIC}:2\n  {SYNTHETIC}:3\n  {EXEMPT}:2\n  {EXEMPT}:3\n  {ANCHOR}:2\n  {ANCHOR}:3"
    )));
    fs::write(p, "\".github\",\n\"workflows\"")?;
    assert!(assertion(&METHODS[6].execute(i)).contains("豁免是僵尸"));
    let absent = Inputs {
        tests: &tests[..1],
        ..i
    };
    assert!(assertion(&METHODS[6].execute(absent)).contains("Not found:"));
    assert!(assertion(&METHODS[5].execute(absent)).contains("Item not found"));
    assert!(assertion(&METHODS[5].execute(empty(p))).starts_with("Assert.NotEmpty()"));
    Ok(())
}

#[test]
fn unreadable_sources_fail_only_methods_that_open_them_and_recover() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("selected");
    let tests = [file(ANCHOR, &p)];
    let i = Inputs {
        files: &tests,
        tests: &tests,
        ..empty(&p)
    };
    let rows = evaluate(i);
    for n in [0, 1, 2, 6, 7, 8, 9, 10, 11, 12] {
        failure(&rows[n], FailureKind::InvalidOperation);
    }
    assert_eq!(rows[5].outcome, Outcome::Passed);
    fs::write(&p, "")?;
    for n in [0, 1, 5, 7, 8] {
        assert_eq!(METHODS[n].execute(i).outcome, Outcome::Passed);
    }
    assert!(assertion(&METHODS[2].execute(i)).contains("did not contain any matching items"));
    Ok(())
}

#[test]
fn xml_retains_duplicates_and_rejects_bad_input_before_recovery() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let check = || METHODS[12].execute(empty(p));
    fs::write(p, "<ProjectReference Include='Bogus'/>")?;
    assert!(assertion(&check()).ends_with("Actual:   [\"Bogus\"]\n           ↑ (pos 0)"));
    fs::write(p, project(&["Scribe", "Scribe"], &["Registration", ""]))?;
    assert!(assertion(&check()).contains("↓ (pos 1)"));
    let mut corrupt = project(&["Scribe"], &["Registration", ""]).into_bytes();
    corrupt.extend_from_slice(b"<!--\xff-->");
    fs::write(p, corrupt)?;
    failure(&check(), FailureKind::UnsupportedSyntax);
    fs::write(p, "<Project>")?;
    failure(&check(), FailureKind::UnsupportedSyntax);
    fs::write(p, project(&["Scribe"], &["Registration", ""]))?;
    assert_eq!(check().outcome, Outcome::Passed);
    Ok(())
}

#[test]
fn solution_requires_one_exact_line_and_supports_boms() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let check = || METHODS[9].execute(empty(p));
    fs::write(p, format!(" {SLN}\n{}", SLN.replace('\\', "/")))?;
    assert_eq!(
        assertion(&check()),
        "Assert.Single() Failure: The collection was empty"
    );
    fs::write(p, format!("{SLN}\r{SLN}"))?;
    assert!(assertion(&check()).contains("contained 2 items"));
    for bytes in [
        format!("\u{feff}{SLN}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
        format!("\u{feff}{SLN}")
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect(),
        format!("\u{feff}{SLN}")
            .chars()
            .flat_map(|c| (c as u32).to_le_bytes())
            .collect(),
        format!("\u{feff}{SLN}")
            .chars()
            .flat_map(|c| (c as u32).to_be_bytes())
            .collect(),
    ] {
        fs::write(p, bytes)?;
        assert_eq!(check().outcome, Outcome::Passed);
    }
    Ok(())
}

#[test]
fn xml_declaration_errors_precede_references_and_recover() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let check = || METHODS[12].execute(empty(p));
    let valid = project(&["Scribe"], &["Registration", ""]);
    for declaration in [
        r#"<?xml version="1.0" encoding="UTF-16"?>"#,
        r#"<?xml version="2.0"?>"#,
        r#"<?xml version="1.1"?>"#,
        r#"<?xml version="1.0" encoding="made-up"?>"#,
        r#"<?xml version="1.0" standalone="true"?>"#,
        "<?xml\tversion = '2.0'?>",
        "<?xml version='1.0'encoding='UTF-8'?>",
    ] {
        for body in [valid.as_str(), "<ProjectReference Include='Bogus'/>"] {
            fs::write(p, format!("{declaration}\n{body}"))?;
            failure(&check(), FailureKind::UnsupportedSyntax);
        }
    }
    for declaration in [
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        "<?xml\tversion = '1.0' encoding = 'uTf-8' standalone = 'yes'?>",
        "<?xml version='1.00' standalone='no'?>",
        "<?xml-stylesheet href='test.xsl'?>",
    ] {
        fs::write(p, format!("{declaration}\n{valid}"))?;
        assert_eq!(check().outcome, Outcome::Passed, "{declaration}");
    }
    fs::write(
        p,
        "<?xml version='1.0'?><ProjectReference Include='Bogus'/>",
    )?;
    assert!(assertion(&check()).contains("Actual:   [\"Bogus\"]"));
    Ok(())
}

#[test]
fn xml_encoding_matches_physical_byte_order() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let check = || METHODS[12].execute(empty(p));
    let valid = project(&["Scribe"], &["Registration", ""]);
    for (label, ok_le, ok_be) in [
        ("UTF-8", false, false),
        ("UTF-16", true, true),
        ("UTF-16LE", true, false),
        ("UTF-16BE", false, true),
    ] {
        let text = format!("\u{feff}<?xml version='1.0' encoding='{label}'?>{valid}");
        for (bytes, ok) in [
            (
                text.encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
                ok_le,
            ),
            (
                text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
                ok_be,
            ),
        ] {
            fs::write(p, bytes)?;
            if ok {
                assert_eq!(check().outcome, Outcome::Passed, "{label}");
            } else {
                failure(&check(), FailureKind::UnsupportedSyntax);
            }
        }
    }
    Ok(())
}

#[test]
fn workflow_reference_can_reuse_the_previous_closing_quote() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let tests = [file(EXEMPT, p)];
    let i = Inputs {
        tests: &tests,
        ..empty(p)
    };
    for text in [
        r#"// ".github".github", "workflows""#,
        "文 \".github\".github\"\u{2003},\t\"workflows\"",
    ] {
        fs::write(p, text)?;
        for method in [&METHODS[6], &METHODS[8]] {
            assert_eq!(method.execute(i).outcome, Outcome::Passed);
        }
    }
    fs::write(p, "// \".github\".github\",\r\"workflows\"")?;
    assert!(assertion(&METHODS[6].execute(i)).contains("豁免是僵尸"));
    Ok(())
}

#[test]
fn duplicate_bridge_reports_all_matching_indices_and_exact_spacing() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    fs::write(p, "x")?;
    let files = [file(BRIDGE, p), file(BRIDGE, p)];
    let row = METHODS[2].execute(Inputs {
        files: &files,
        ..empty(p)
    });
    assert_eq!(
        assertion(&row),
        concat!(
            "Assert.Single() Failure: The collection contained 2 matching items\n",
            "Expected:      (predicate expression)\n",
            "Collection:    [Tuple (\"tools/TestSupport/StrataLint.TestSupport/TestScrat\"···, \"x\"), ",
            "Tuple (\"tools/TestSupport/StrataLint.TestSupport/TestScrat\"···, \"x\")]\n",
            "Match indices: 0, 1"
        )
    );
    Ok(())
}

#[test]
fn d5_missing_tail_aligns_the_shorter_collection_in_both_directions() {
    let files =
        ["D5/0", "D5/1", "D5/2", "D5/3", "D5/4", "D5/5"].map(|s| file(s, Path::new("unused")));
    let check = |all, declared| {
        METHODS[3].execute(Inputs {
            files: all,
            d5: declared,
            ..empty(Path::new("unused"))
        })
    };
    assert_eq!(
        assertion(&check(&files, &files[..5])),
        concat!(
            "Assert.Equal() Failure: Collections differ\n",
            "                                                ↓ (pos 5)\n",
            "Expected: [···, \"D5/1\", \"D5/2\", \"D5/3\", \"D5/4\", \"D5/5\"]\n",
            "Actual:   [···, \"D5/1\", \"D5/2\", \"D5/3\", \"D5/4\"]"
        )
    );
    assert_eq!(
        assertion(&check(&files[..5], &files)),
        concat!(
            "Assert.Equal() Failure: Collections differ\n",
            "Expected: [···, \"D5/1\", \"D5/2\", \"D5/3\", \"D5/4\"]\n",
            "Actual:   [···, \"D5/1\", \"D5/2\", \"D5/3\", \"D5/4\", \"D5/5\"]\n",
            "                                                ↑ (pos 5)"
        )
    );
}

#[test]
fn substring_preview_preserves_quotes_and_escapes_backslashes() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    fs::write(
        p,
        "\"xx\" \\z TimeProvider.System.GetUtcNow()\nretryPause.Wait(25)",
    )?;
    let files = [file(BRIDGE, p)];
    let row = METHODS[2].execute(Inputs {
        files: &files,
        ..empty(p)
    });
    assert_eq!(
        assertion(&row),
        concat!(
            "Assert.Contains() Failure: Sub-string not found\n",
            "String:    \"\"xx\" \\\\z TimeProvider.System.GetUtcNow()\\nr\"···\n",
            "Not found: \"internal static class TestEnvironmentBrid\"···"
        )
    );
    Ok(())
}

#[test]
fn reserved_xml_instructions_fail_before_references_in_any_position() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let check = || METHODS[12].execute(empty(p));
    let good = project(&["Scribe"], &["Registration", ""]);
    for body in [good.as_str(), "<ProjectReference Include='Bogus'/>"] {
        for prefix in [
            "<?XML version='1.0'?>",
            " <?xml\tversion='1.0'?>",
            "<?xml version='1.0'?><?xml\tversion='1.0'?>",
            "<!--comment--><?XmL version='1.0'?>",
            "<?xml?>",
        ] {
            fs::write(p, format!("{prefix}{body}"))?;
            failure(&check(), FailureKind::UnsupportedSyntax);
        }
        for invalid in [
            format!("<root><?xMl data?>{body}</root>"),
            format!("{body}<?XML?>"),
        ] {
            fs::write(p, invalid)?;
            failure(&check(), FailureKind::UnsupportedSyntax);
        }
    }
    for prefix in [
        "<?xml\tversion='1.0'?>",
        "<?xml\nversion='1.0'?>",
        "<?xml-stylesheet href='test'?>",
        "<?xMLother data?>",
        "<!--<?XML version='1.0'?>-->",
    ] {
        fs::write(p, format!("{prefix}{good}"))?;
        assert_eq!(check().outcome, Outcome::Passed, "{prefix}");
    }
    fs::write(p, format!("<root><![CDATA[<?xml?>]]>{good}</root>"))?;
    assert_eq!(check().outcome, Outcome::Passed);
    Ok(())
}

#[test]
fn only_one_xml_bom_is_consumed_before_validating_the_declaration() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let check = || METHODS[12].execute(empty(p));
    let good = project(&["Scribe"], &["Registration", ""]);
    for body in [good.as_str(), "<ProjectReference Include='Bogus'/>"] {
        for decl in ["", "<?xml version='2.0'?>"] {
            let doubled = format!("\u{feff}\u{feff}{decl}{body}");
            for bytes in [
                doubled.as_bytes().to_vec(),
                doubled.encode_utf16().flat_map(u16::to_be_bytes).collect(),
                doubled
                    .chars()
                    .flat_map(|c| (c as u32).to_le_bytes())
                    .collect(),
            ] {
                fs::write(p, bytes)?;
                failure(&check(), FailureKind::UnsupportedSyntax);
            }
        }
    }
    fs::write(
        p,
        format!("\u{feff}<?xml\tversion='1.0'?><!--\u{feff}-->{good}"),
    )?;
    assert_eq!(check().outcome, Outcome::Passed);
    Ok(())
}

#[test]
fn collection_control_escapes_do_not_change_substring_previews() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let files = [file("tools/tests/a.cs", p)];
    for (source, rendered) in [
        ("// x\x1by", r"// x\x1by"),
        (
            "\x01\x19\x1a\x1f☃\u{fffe}\u{ffff}",
            r"\x01\x19\x1a\x1f☃\xfffe\xffff",
        ),
        (
            "\x07\x08\x0b\x0c\0\x7f\u{80}🙂",
            "\\a\\b\\v\\f\\0\x7f\u{80}🙂",
        ),
    ] {
        fs::write(p, source)?;
        let row = METHODS[2].execute(Inputs {
            files: &files,
            ..empty(p)
        });
        assert_eq!(
            assertion(&row),
            format!(
                "Assert.Single() Failure: The collection did not contain any matching items\nExpected:   (predicate expression)\nCollection: [Tuple (\"tools/tests/a.cs\", \"{rendered}\")]"
            )
        );
    }
    let bridge = [file(BRIDGE, p)];
    fs::write(p, "\x1bTimeProvider.System.GetUtcNow()retryPause.Wait(25)")?;
    let row = METHODS[2].execute(Inputs {
        files: &bridge,
        ..empty(p)
    });
    assert!(assertion(&row).starts_with(
        "Assert.Contains() Failure: Sub-string not found\nString:    \"\x1bTimeProvider."
    ));
    Ok(())
}

#[test]
fn processing_instruction_target_requires_a_separator_in_every_project() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    for (method, good) in METHODS[10..].iter().zip(reference_projects()) {
        let check = || method.execute(empty(p));
        let bad = good.replacen("Include=\"../../", "Include=\"Bogus/", 1);
        for body in [&good, &bad] {
            for prefix in [
                "<?xmlversion='1.0'?>",
                "<?xml=\"1.0\"?>",
                "<?xml!version='1.0'?>",
                "<?xml\u{a0}version='1.0'?>",
                "<?xml-stylesheet='oops'?>",
                "<?PI!?>",
                "<?a:b?>",
                "<?other?text?>",
            ] {
                fs::write(p, format!("{prefix}{body}"))?;
                failure(&check(), FailureKind::UnsupportedSyntax);
            }
            fs::write(p, format!("<root>{body}<?other=x?></root>"))?;
            failure(&check(), FailureKind::UnsupportedSyntax);
        }
        fs::write(p, &bad)?;
        assert!(assertion(&check()).contains("Bogus"));
        fs::write(p, good)?;
        assert_eq!(check().outcome, Outcome::Passed);
    }
    Ok(())
}

#[test]
fn valid_processing_instructions_allow_long_targets_and_xml_whitespace() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let good = project(&["Scribe"], &["Registration", ""]);
    for prefix in [
        "<?xml\tversion='1.0'?>",
        "<?xml\r\nversion='1.0'?>",
        "<?xml-stylesheet href='abc'?>",
        "<?xml-stylesheet?>",
        "<?xmlversion?>",
        "<?配置 内容?>",
        "<!--<?xmlversion='1.0'?>-->",
    ] {
        fs::write(p, format!("{prefix}{good}"))?;
        assert_eq!(
            METHODS[12].execute(empty(p)).outcome,
            Outcome::Passed,
            "{prefix}"
        );
    }
    fs::write(
        p,
        format!("<root><?other data?>{good}<![CDATA[<?xml!version='1.0'?>]]></root>"),
    )?;
    assert_eq!(METHODS[12].execute(empty(p)).outcome, Outcome::Passed);
    Ok(())
}

#[test]
fn declaration_values_are_checked_before_version_prefix_and_project_references() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    for (method, good) in METHODS[10..].iter().zip(reference_projects()) {
        let check = || method.execute(empty(p));
        let bad = good.replacen("Include=\"../../", "Include=\"Bogus/", 1);
        for body in [&good, &bad] {
            for suffix in [
                "&amp;", "&", "\t", "\n", "\r", "\"", "<", ">", "&#9;", "\0", "\x1f", "\u{fffe}",
                "\u{ffff}", "🙂",
            ] {
                for space in [" ", "\t"] {
                    fs::write(p, format!("<?xml{space}version='1.0{suffix}'?>{body}"))?;
                    failure(&check(), FailureKind::UnsupportedSyntax);
                }
            }
            for declaration in [
                "<?xml version=\"1.0'\"?>",
                "<?xml version='1.0' encoding='utf-8&amp;'?>",
                "<?xml\tversion='1.0' standalone='yes&amp;'?>",
            ] {
                fs::write(p, format!("{declaration}{body}"))?;
                failure(&check(), FailureKind::UnsupportedSyntax);
            }
        }
        for suffix in [
            "x",
            "0",
            " ",
            "中文",
            "\u{7f}\u{a0}",
            "\u{d7ff}\u{e000}\u{fffd}",
            "?]=",
        ] {
            fs::write(p, format!("\u{feff}<?xml version='1.0{suffix}'?>{good}"))?;
            assert_eq!(check().outcome, Outcome::Passed, "{suffix:?}");
        }
        fs::write(p, format!("<?xml version='1.0x'?>{bad}"))?;
        assert!(assertion(&check()).contains("Bogus"));
    }
    Ok(())
}

#[test]
fn unmarked_xml_repositions_after_the_initial_byte_decoder() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    let good = project(&["Scribe"], &["Registration", ""]);
    let check = || METHODS[12].execute(empty(p));
    for (suffix, extra) in [("中", 3), ("一", 3), ("\u{a0}", 2), ("🙂", 4)] {
        let declaration = format!("<?xml version='1.0{suffix}'?>");
        for n in 0..=extra + 1 {
            fs::write(p, format!("{declaration}{}{good}", " ".repeat(n)))?;
            if n < extra {
                failure(&check(), FailureKind::UnsupportedSyntax);
            } else {
                assert_eq!(check().outcome, Outcome::Passed);
            }
        }
        let marked = format!("\u{feff}{declaration}{good}");
        for bytes in [
            marked.as_bytes().to_vec(),
            marked.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            marked.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        ] {
            fs::write(p, bytes)?;
            if extra == 4 {
                failure(&check(), FailureKind::UnsupportedSyntax);
            } else {
                assert_eq!(check().outcome, Outcome::Passed);
            }
        }
    }
    Ok(())
}

#[test]
fn unmarked_declaration_probe_precedes_unicode_instruction_names() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    for (method, good) in METHODS[10..].iter().zip(reference_projects()) {
        let check = || method.execute(empty(p));
        let bad = good.replacen("Include=\"../../", "Include=\"Bogus/", 1);
        for (body, broken) in [(&good, false), (&bad, true)] {
            for (prefix, valid) in [
                ("<?xmlא?>", false),
                ("\u{feff}<?xmlא?>", true),
                (" <?xmlא?>", true),
                ("<?xml一?>", true),
                ("\u{feff}<?xml一?>", true),
                ("<?a、?>", false),
                ("\u{feff}<?a、?>", false),
                ("<?、a?>", false),
                ("<?a\u{300}?>", true),
                ("<?\u{300}a?>", false),
                ("<?a\u{b7}?>", true),
                ("<?a🙂?>", false),
                ("<?一 data?>", true),
                ("<?xml-stylesheet?>", true),
            ] {
                fs::write(p, format!("{prefix}{body}"))?;
                let row = check();
                if !valid {
                    failure(&row, FailureKind::UnsupportedSyntax);
                } else if broken {
                    assert!(assertion(&row).contains("Bogus"), "{prefix}");
                } else {
                    assert_eq!(row.outcome, Outcome::Passed, "{prefix}");
                }
            }
        }
        fs::write(p, good)?;
        assert_eq!(check().outcome, Outcome::Passed);
    }
    Ok(())
}

#[test]
fn project_load_rejects_prefixed_resets_and_invalid_space_before_references() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    for (method, good) in METHODS[10..].iter().zip(reference_projects()) {
        let check = || method.execute(empty(p));
        let bad = good.replacen("Include=\"../../", "Include=\"Bogus/", 1);
        for body in [&good, &bad] {
            for child in [
                r#"<ItemGroup xmlns:q=""/>"#,
                r#"<ItemGroup xmlns:q=""><Compile q:Include="Blueprint"/></ItemGroup>"#,
                r#"<ItemGroup xmlns:q=""><q:Compile Include="Blueprint"/></ItemGroup>"#,
                r#"<ItemGroup xml:space="bad"/>"#,
                r#"<ItemGroup xml:space="&#xA0;preserve"/>"#,
                "<、/>",
                "<x a、='1'/>",
                "<x xmlns:q、='urn:p'/>",
            ] {
                fs::write(p, format!("<root>{body}{child}</root>"))?;
                failure(&check(), FailureKind::UnsupportedSyntax);
            }
        }
        fs::write(
            p,
            format!(
                r#"<root xmlns="" xml:space=" default "><!-- xmlns:q="" -->{good}<x xmlns:q="urn:p" q:space="bad"/><x xml:space="&#x9;preserve&#xA;"/></root>"#
            ),
        )?;
        assert_eq!(check().outcome, Outcome::Passed);
        fs::write(p, &bad)?;
        assert!(assertion(&check()).contains("Bogus"));
        fs::write(p, good)?;
        assert_eq!(check().outcome, Outcome::Passed);
    }
    Ok(())
}

#[test]
fn namespace_errors_precede_all_three_reference_checks() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    for (method, good) in METHODS[10..].iter().zip(reference_projects()) {
        let check = || method.execute(empty(p));
        let bad = good.replacen("Include=\"../../", "Include=\"Bogus/", 1);
        for body in [&good, &bad] {
            for child in [
                r#"<x xmlns="" xmlns=""/>"#,
                r#"<x xmlns:xml="http://www.w3.org/XML/1998/namespace" xmlns:xml="http://www.w3.org/XML/1998/namespace"/>"#,
                r#"<x xmlns:xmlns="urn:invalid"/>"#,
                r#"<x q:xmlns="urn:value"/>"#,
                r#"<x xmlns:q="urn:q" xmlns:p="urn:q" q:xmlns="a" p:xmlns="b"/>"#,
                r#"<x xmlns:xml="urn:invalid"/>"#,
                "<xml:1bad/>",
                "<xml:part></_xml_part>",
            ] {
                fs::write(p, format!("<root>{body}{child}</root>"))?;
                failure(&check(), FailureKind::UnsupportedSyntax);
            }
        }
        fs::write(p, good)?;
        assert_eq!(check().outcome, Outcome::Passed);
    }
    Ok(())
}

#[test]
fn implicit_xml_prefix_and_ordinary_qualified_xmlns_preserve_local_names() -> io::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    for (method, good) in METHODS[10..].iter().zip(reference_projects()) {
        let check = || method.execute(empty(p));
        let bad = good.replacen("Include=\"../../", "Include=\"Bogus/", 1);
        for body in [&good, &bad] {
            fs::write(p, body)?;
            let expected = check().outcome;
            for child in [
                "<xml:part/>",
                r#"<xml:part xmlns:xml="http://www.w3.org/XML/1998/namespace"><xml:part/></xml:part>"#,
                r#"<x q:xmlns="v" q:_xmlns="w" xmlns:q="urn:q" xmlns=""><x xmlns=""/></x>"#,
                r#"<x xmlns:q="urn:q"><y q:xmlns="" xml:xmlns="urn:value"/></x>"#,
                r#"<_xml_ProjectReference Include="ignored"/>"#,
                r#"<_x><!-- <xml:1bad/> --><![CDATA[<x q:xmlns="v"/>]]></_x>"#,
            ] {
                fs::write(p, format!("<root>{body}{child}</root>"))?;
                assert_eq!(check().outcome, expected, "{child}");
            }
            fs::write(
                p,
                body.replace("p:ProjectReference", "xml:ProjectReference"),
            )?;
            assert_eq!(check().outcome, expected);
        }
        fs::write(p, good)?;
        assert_eq!(check().outcome, Outcome::Passed);
    }
    Ok(())
}

#[test]
fn implicit_xmlns_elements_participate_by_local_name_without_allowing_rebinding() -> io::Result<()>
{
    let tmp = tempfile::NamedTempFile::new()?;
    let p = tmp.path();
    for (method, good) in METHODS[10..].iter().zip(reference_projects()) {
        let check = || method.execute(empty(p));
        for child in [
            "<xmlns:part/>",
            r#"<xmlns:part xmlns="urn:default"><xmlns:xmlns/></xmlns:part>"#,
            r#"<_xmlns_ProjectReference Include="ignored"/>"#,
            r#"<q:_xmlns_ProjectReference xmlns:q="urn:q" Include="ignored"/>"#,
        ] {
            fs::write(p, format!("<root>{good}{child}</root>"))?;
            assert_eq!(check().outcome, Outcome::Passed, "{child}");
        }
        fs::write(
            p,
            good.replace("p:ProjectReference", "xmlns:ProjectReference"),
        )?;
        assert_eq!(check().outcome, Outcome::Passed);
        for prefix in ["", "xmlns:"] {
            let added = format!(r#"<{prefix}ProjectReference Include="extra"/>"#);
            fs::write(p, format!("<root>{good}{added}</root>"))?;
            assert!(assertion(&check()).contains("extra"));
        }
        for invalid in [
            r#"<x xmlns:xmlns="urn:x"/>"#,
            "<xmlns:1invalid/>",
            "<xmlns:part></_xmlns_part>",
            "<xmlns:part></xml:part>",
            "<XMLNS:part/>",
        ] {
            fs::write(p, format!("<root>{good}{invalid}</root>"))?;
            failure(&check(), FailureKind::UnsupportedSyntax);
        }
        fs::write(p, good)?;
        assert_eq!(check().outcome, Outcome::Passed);
    }
    Ok(())
}

#[test]
fn read_paths_cancel_parent_components_before_following_directory_links() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("other/child")).unwrap();
    std::os::unix::fs::symlink("other/child", root.join("via")).unwrap();
    fs::write(root.join("subject.sln"), SLN).unwrap();
    fs::write(root.join("other/subject.sln"), "wrong file").unwrap();
    let method = METHODS
        .iter()
        .find(|m| m.method_name.starts_with("CanonicalSolution"))
        .unwrap();
    for prefix in ["via/..", "absent/.."] {
        let path = root.join(prefix).join("subject.sln");
        assert_eq!(method.execute(empty(&path)).outcome, Outcome::Passed);
    }
}

#[test]
fn only_xml_infers_byte_order_from_initial_markup() -> io::Result<()> {
    let temp = tempfile::NamedTempFile::new()?;
    let path = temp.path();
    let check = || METHODS[12].execute(empty(path));
    let project = project(&["Scribe"], &["Registration", ""]);
    for le in [true, false] {
        let utf16 = |text: &str| {
            text.encode_utf16()
                .flat_map(|c| if le { c.to_le_bytes() } else { c.to_be_bytes() })
                .collect::<Vec<_>>()
        };
        let utf32 = |text: &str| {
            text.chars()
                .map(u32::from)
                .flat_map(|c| if le { c.to_le_bytes() } else { c.to_be_bytes() })
                .collect::<Vec<_>>()
        };
        for prefix in ["", "<!-- λ -->", "<?p item?>", "<?xml version='1.0'?>"] {
            let text = format!("{prefix}{project}");
            for bytes in [utf16(&text), utf32(&text)] {
                fs::write(path, &bytes)?;
                assert_eq!(
                    architecture_policy::read(path).unwrap(),
                    String::from_utf8_lossy(&bytes)
                );
                assert_eq!(check().outcome, Outcome::Passed, "{prefix}, LE={le}");
            }
        }
        let marked = format!("\u{feff}{project}");
        for bytes in [utf16(&marked), utf32(&marked)] {
            fs::write(path, bytes)?;
            assert_eq!(architecture_policy::read(path).unwrap(), project);
            assert_eq!(check().outcome, Outcome::Passed);
        }
        for text in ["<项目/>", "<Ā/>"] {
            fs::write(path, utf16(text))?;
            architecture_policy::document(path, |doc| {
                assert_eq!(
                    doc.root_element().tag_name().name(),
                    &text[1..text.len() - 2]
                );
                Ok(())
            })
            .unwrap();
        }
        let mut malformed = utf16("<!--");
        malformed.extend(if le {
            0xd800u16.to_le_bytes()
        } else {
            0xd800u16.to_be_bytes()
        });
        malformed.extend(utf16(&format!("-->{project}")));
        let mut odd_tail = utf16(&marked);
        odd_tail.push(0x78);
        let mut short = utf16(&project);
        short.pop();
        let mut invalid = utf32("<!--");
        invalid.extend(if le {
            0x110000u32.to_le_bytes()
        } else {
            0x110000u32.to_be_bytes()
        });
        invalid.extend(utf32(&format!("-->{project}")));
        for bytes in [
            short,
            odd_tail,
            utf16(&format!("{marked}\0")),
            malformed,
            invalid,
            utf16(&format!(" {project}")),
            utf16(&format!("<?xml version='1.0' encoding='utf-8'?>{project}")),
        ] {
            fs::write(path, bytes)?;
            failure(&check(), FailureKind::UnsupportedSyntax);
            fs::write(path, &project)?;
            assert_eq!(check().outcome, Outcome::Passed);
        }
    }
    Ok(())
}
