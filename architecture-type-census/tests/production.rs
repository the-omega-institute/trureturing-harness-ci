//! Typed symbol fixtures exercise the policy independently of semantic binding.
use architecture_type_census::*;
use std::fs;

const ENGINE: &str = "tools/StrataLint.Engine/A.cs";
const CLI: &str = "tools/StrataLint.Cli/C.cs";
const SCRIBE: &str = "tools/StrataLint.Scribe/Writer.cs";
const TEST: &str = "tools/tests/A.cs";
const BLUEPRINT: &str = "Blueprint/D5/T.scribe.cs";

fn ty(id: u64, name: &str) -> Declaration {
    Declaration {
        id,
        kind: DeclarationKind::BaseType,
        qualified_name: name.into(),
        type_name: name.rsplit('.').next().unwrap().into(),
        main_members: vec![],
    }
}

fn row(path: &str) -> BoundFile {
    BoundFile {
        path: path.into(),
        declarations: vec![],
        names: vec![],
        invocations: vec![],
    }
}

fn run(facts: Vec<BoundFile>) -> Observation {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("payload");
    fs::write(&path, "// policy fixture").unwrap();
    let paths: Vec<_> = facts.iter().map(|file| file.path.clone()).collect();
    let files: Vec<_> = paths
        .iter()
        .map(|name| File {
            relative_path: name,
            full_path: &path,
        })
        .collect();
    METHOD.execute(&files, |sources, _| {
        assert_eq!(sources.len(), facts.len());
        Ok(facts)
    })
}

#[test]
fn exact_identity_and_all_witnesses_in_the_original_message() {
    let mut first = row("tools/StrataLint.Engine/Z.cs");
    first.declarations = vec![ty(1, "X.Widget"), ty(2, "A.Cold")];
    let mut second = row(ENGINE);
    second.declarations = vec![ty(1, "X.Widget"), ty(1, "X.Widget")];
    let mut allowed = row(SCRIBE);
    allowed
        .declarations
        .push(ty(3, "StrataLint.Scribe.QuestPdfWriter"));
    let mut a = row(TEST);
    a.names = vec![Name::AliasToType(1), Name::NamedType(1), Name::Other];
    let mut z = row("tools/tests/Z.cs");
    z.names = vec![Name::NamedType(1)];
    let obs = run(vec![z, first, second, a, allowed]);
    assert_eq!(obs.test_id, "3eea5fe0-b031-9efc-09d3-4b5b23b71344");
    assert_eq!(obs.assembly, "StrataLint.ArchitectureTests");
    assert_eq!(
        obs.class_name,
        "StrataLint.ArchitectureTests.ProductionTypesReferencedOnlyByTestsTests"
    );
    assert_eq!(
        obs.method_name,
        "ProductionTypesAreNotReferencedOnlyByTests"
    );
    assert_eq!(
        obs.display_name,
        "StrataLint.ArchitectureTests.ProductionTypesReferencedOnlyByTestsTests.ProductionTypesAreNotReferencedOnlyByTests"
    );
    assert_eq!(obs.census.len(), 3);
    assert_eq!(obs.census[2].type_name, "Widget");
    let message = [
        "Production types whose non-declaration references all occur under tools/tests/ (allowlisted census entries are retained below):",
        "A.Cold; declared: tools/StrataLint.Engine/Z.cs; referenced: no non-declaration references",
        "StrataLint.Scribe.QuestPdfWriter [allowlisted: spec A17 declares the producer active with an annual review obligation]; declared: tools/StrataLint.Scribe/Writer.cs; referenced: no non-declaration references",
        "X.Widget; declared: tools/StrataLint.Engine/A.cs, tools/StrataLint.Engine/Z.cs; referenced: tools/tests/A.cs, tools/tests/Z.cs",
    ].join(if cfg!(windows) {"\r\n"} else {"\n"});
    assert_eq!(
        obs.outcome,
        Outcome::Failed {
            kind: FailureKind::Assertion,
            message
        }
    );
}

#[test]
fn allowance_is_ordinal_and_retained_even_on_success() {
    let mut file = row(SCRIBE);
    file.declarations
        .push(ty(1, "StrataLint.Scribe.QuestPdfWriter"));
    let obs = run(vec![file]);
    assert_eq!(obs.outcome, Outcome::Passed);
    assert!(obs.census[0].allowlist_reason.is_some());
    for name in [
        "StrataLint.Scribe.QuestPDFWriter",
        "QuestPdfWriter",
        "StrataLint.Scribe.QuestPdfWriter<T>",
    ] {
        let mut file = row(SCRIBE);
        file.declarations.push(ty(1, name));
        assert!(matches!(run(vec![file]).outcome, Outcome::Failed { .. }));
    }
}

#[test]
fn blueprint_alias_partial_and_distinct_symbols_with_equal_names() {
    let mut user = row(BLUEPRINT);
    user.names = vec![
        Name::AliasToType(1),
        Name::NamedType(2),
        Name::Other,
        Name::NamedType(82),
    ];
    user.declarations.push(ty(82, "NonCandidate"));
    let mut lib = row(SCRIBE);
    lib.declarations = vec![ty(1, "N.A"), ty(2, "N.B"), ty(3, "N.A"), ty(4, "N.A")];
    let mut part = row(ENGINE);
    part.declarations.push(ty(3, "N.A"));
    let mut test = row(TEST);
    test.names.push(Name::NamedType(4));
    let obs = run(vec![user, lib, part, test]);
    assert_eq!(obs.census.len(), 2);
    assert_eq!(obs.census[0].declaration_paths, [ENGINE, SCRIBE]);
    assert!(obs.census[0].reference_paths.is_empty());
    assert_eq!(obs.census[1].reference_paths, [TEST]);
}

#[test]
fn only_exact_roots_and_user_declarations_count() {
    let mut files = Vec::new();
    for path in [
        TEST,
        BLUEPRINT,
        "tools/StrataLint.Cli2/V.cs",
        "tools/stratalint.Engine/G.cs",
        "tools/StrataLint.FileMap/N.cs",
    ] {
        let mut file = row(path);
        file.declarations.push(ty(1, "N.Ignore"));
        files.push(file);
    }
    let mut file = row(CLI);
    let mut group = ty(2, "N.Implicit");
    group.kind = DeclarationKind::ExtensionGrouping;
    let mut delegate = ty(3, "N.Delegate");
    delegate.kind = DeclarationKind::Delegate;
    file.declarations = vec![group, delegate];
    files.push(file);
    let obs = run(files);
    assert_eq!(obs.census.len(), 1);
    assert_eq!(obs.census[0].qualified_name, "N.Delegate");
}

#[test]
fn extensions_credit_reduced_and_direct_targets_and_only_external_group_calls() {
    let mut file = row(ENGINE);
    file.declarations = (1..=5).map(|i| ty(i, &format!("N.C{i}"))).collect();
    let mut bp = row(BLUEPRINT);
    bp.invocations = vec![
        Invocation {
            reduced_from_owner: Some(1),
            is_extension_method: true,
            owner: Some(5),
            ..Default::default()
        },
        Invocation {
            is_extension_method: true,
            owner: Some(2),
            ..Default::default()
        },
        Invocation {
            owner: Some(80),
            extension_outer: Some(3),
            enclosing_types: vec![20, 99],
            ..Default::default()
        },
        Invocation {
            owner: Some(81),
            extension_outer: Some(4),
            enclosing_types: vec![81, 31, 4],
            ..Default::default()
        },
        Invocation {
            owner: Some(5),
            ..Default::default()
        },
    ];
    let mut test = row(TEST);
    test.invocations.push(Invocation {
        extension_outer: Some(4),
        ..Default::default()
    });
    let obs = run(vec![bp, test, file]);
    assert_eq!(obs.census.len(), 2);
    assert_eq!(obs.census[0].type_name, "C4");
    assert_eq!(obs.census[0].reference_paths, [TEST]);
    assert_eq!(obs.census[1].type_name, "C5");
    assert!(obs.census[1].reference_paths.is_empty());
}

#[test]
fn main_is_a_member_test_not_an_executable_discovery_heuristic() {
    let mut file = row(CLI);
    let mut expected = Vec::new();
    for bits in 0..32u64 {
        for count in 0..=2 {
            for (ret, name) in ["Task", "task", "TaskResult", "String"]
                .into_iter()
                .enumerate()
            {
                let id = bits * 16 + count * 4 + ret as u64;
                let mut decl = ty(id, &format!("X.C{id:03}"));
                let method = Main {
                    is_static: bits & 1 != 0,
                    is_public: bits & 2 != 0,
                    returns_void: bits & 4 != 0,
                    returns_int32: bits & 8 != 0,
                    parameter_count: count as usize,
                    first_is_string_array: bits & 16 != 0,
                };
                if bits & 3 != 3
                    || (bits & 12 == 0 && ret != 0)
                    || count == 2
                    || (count == 1 && bits & 16 == 0)
                {
                    expected.push(decl.qualified_name.clone());
                }
                decl.main_members.push((method, name.into()));
                file.declarations.push(decl);
            }
        }
    }
    let obs = run(vec![file]);
    assert_eq!(
        obs.census
            .into_iter()
            .map(|f| f.qualified_name)
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn utf16_ordinal_names_paths_and_test_prefix() {
    let mut file = row(ENGINE);
    file.declarations = vec![
        ty(1, "N.\u{e000}"),
        ty(2, "N.\u{10000}"),
        ty(3, "N.Outside"),
    ];
    let mut user = row("tools/Tests/Q.cs");
    user.names.push(Name::NamedType(3));
    let mut a = row("tools/tests/\u{e000}.cs");
    let mut b = row("tools/tests/\u{10000}.cs");
    a.names.push(Name::NamedType(1));
    b.names.push(Name::NamedType(1));
    let obs = run(vec![a, b, user, file]);
    assert_eq!(obs.census.len(), 2);
    assert_eq!(obs.census[0].qualified_name, "N.\u{10000}");
    assert_eq!(
        obs.census[1].reference_paths,
        ["tools/tests/\u{10000}.cs", "tools/tests/\u{e000}.cs"]
    );
}

#[test]
fn selection_reads_actual_paths_and_retries_inside_each_call() {
    let dir = tempfile::tempdir().unwrap();
    let payload = dir.path().join("sha");
    let ignored = dir.path().join("missing");
    let files = [
        File {
            relative_path: "x.CS",
            full_path: &ignored,
        },
        File {
            relative_path: "file.csproj",
            full_path: &ignored,
        },
        File {
            relative_path: "cs",
            full_path: &ignored,
        },
        File {
            relative_path: BLUEPRINT,
            full_path: &payload,
        },
    ];
    let obs = METHOD.execute(&files, |_, _| panic!("binding after a read error"));
    let Outcome::Failed {
        kind: FailureKind::InvalidOperation,
        message,
    } = obs.outcome
    else {
        panic!("read failure lost")
    };
    assert!(message.contains(BLUEPRINT));
    for (bytes, text) in [
        (&b"\xef\xbb\xbfclass A {}"[..], "class A {}"),
        (&b"\xff\xfeB\0"[..], "B"),
        (&b"\xfe\xff\0C"[..], "C"),
        (&b"\xff\xfe\0\0D\0\0\0"[..], "D"),
        (&b"\0\0\xfe\xff\0\0\0E"[..], "E"),
        (&b"\xff"[..], "\u{fffd}"),
    ] {
        fs::write(&payload, bytes).unwrap();
        let obs = METHOD.execute(&files, |sources, globals| {
            assert_eq!(sources.len(), 1);
            assert_eq!(sources[0].path, BLUEPRINT);
            assert!(!sources[0].is_production());
            assert_eq!(sources[0].text, text);
            assert_eq!(globals.lines().count(), 7);
            assert_eq!(globals, IMPLICIT_USINGS);
            Err("unsupported binding: test".into())
        });
        assert_eq!(
            obs.outcome,
            Outcome::Error {
                message: "unsupported binding: test".into()
            }
        );
        assert_eq!(fs::read(&payload).unwrap(), bytes);
    }
}

#[test]
fn no_missing_extra_reordered_or_conflicting_binding_can_pass() {
    let dir = tempfile::tempdir().unwrap();
    let payload = dir.path().join("blob");
    fs::write(&payload, "// fixture").unwrap();
    let files = [ENGINE, BLUEPRINT].map(|relative_path| File {
        relative_path,
        full_path: &payload,
    });
    for facts in [
        vec![],
        vec![row(ENGINE)],
        vec![row(ENGINE), row(ENGINE)],
        vec![row(BLUEPRINT), row(ENGINE)],
        vec![row(ENGINE), row(BLUEPRINT), row(TEST)],
    ] {
        let obs = METHOD.execute(&files, |_, _| Ok(facts));
        assert!(matches!(obs.outcome, Outcome::Error { .. }));
    }
    let obs = METHOD.execute(&[files[0], files[0]], |_, _| panic!("duplicate path"));
    assert!(matches!(
        obs.outcome,
        Outcome::Failed {
            kind: FailureKind::InvalidOperation,
            ..
        }
    ));
    let mut file = row(ENGINE);
    file.declarations = vec![ty(1, "A"), ty(1, "B")];
    assert!(matches!(run(vec![file]).outcome, Outcome::Error { .. }));
}
