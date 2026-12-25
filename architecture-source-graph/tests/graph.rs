use architecture_source_graph::{FailureKind, Graph, METHODS, Outcome, ReferenceKind, Source};

#[test]
fn each_original_invocation_preserves_identity_and_evaluates_its_own_sources() {
    let cases = [
        (
            "ProductionReferencePathsIncludesMethodGroupReference",
            "462b62f6-99e8-1f62-4a98-61ba2d42b882",
            Some(ReferenceKind::MethodGroup),
        ),
        (
            "ProductionReferencePathsIgnoresCommentsAndStrings",
            "5f3a94b8-35d2-65dd-940a-f75568128e95",
            None,
        ),
        (
            "ProductionReferencePathsIncludesInvocation",
            "39502b34-d85a-0bd9-2573-a6d08fba48b3",
            Some(ReferenceKind::Invocation),
        ),
    ];
    assert_eq!(METHODS.len(), cases.len());
    for (method, (name, id, kind)) in METHODS.iter().zip(cases) {
        assert_eq!(method.test_id(), id);
        let row = method.execute();
        assert_eq!(row.assembly, "StrataLint.ArchitectureTests");
        assert_eq!(
            row.class_name,
            "StrataLint.ArchitectureTests.ProductionSourceGraphTests"
        );
        assert_eq!(row.method_name, name);
        assert_eq!(row.test_id, id);
        assert_eq!(
            row.display_name,
            format!("StrataLint.ArchitectureTests.ProductionSourceGraphTests.{name}")
        );
        assert_eq!(row.outcome, Outcome::Passed);
        let sources = method.sources();
        let graph = Graph::from_sources(&sources).unwrap();
        let target = graph.single_method("Target").unwrap();
        assert_eq!(target.display(), "Synthetic.TargetType.Target(int)");
        let sites = graph.references().unwrap();
        assert_eq!(sites.len(), usize::from(kind.is_some()));
        if let Some(expected) = kind {
            assert_eq!(sites[0].kind, expected);
            assert_eq!(sites[0].path, sources[1].relative_path);
            assert_eq!(sites[0].method, target);
            assert_eq!(sites[0].caller.name, "Resolve");
            assert_eq!(sites[0].receiver_type, Some("Synthetic.TargetType"));
        }
    }
}

fn file<'a>(relative_path: &'a str, text: &'a str) -> Source<'a> {
    Source {
        relative_path,
        text,
    }
}

#[test]
fn both_missing_positive_references_and_a_real_negative_hit_fail_then_recover() {
    for (method, path) in [
        (METHODS[0], "tools/Synthetic/MethodGroupConsumer.cs"),
        (METHODS[2], "tools/Synthetic/InvocationConsumer.cs"),
    ] {
        let [target, consumer] = method.sources();
        assert_eq!(consumer.relative_path, path);
        let missing = file(path, METHODS[1].sources()[1].text);
        let err = method.check(&[target, missing]).unwrap_err();
        assert_eq!(err.kind, FailureKind::Assertion);
        assert_eq!(
            err.message,
            format!(
                "Assert.Contains() Failure: Item not found in collection\nCollection: []\nNot found:  \"{path}\""
            )
        );
        assert_eq!(method.execute().outcome, Outcome::Passed);
    }
    let [target, consumer] = METHODS[1].sources();
    let hit = file(consumer.relative_path, METHODS[2].sources()[1].text);
    let err = METHODS[1].check(&[target, hit]).unwrap_err();
    assert_eq!(err.kind, FailureKind::Assertion);
    assert_eq!(
        err.message,
        concat!(
            "Assert.DoesNotContain() Failure: Item found in collection\n             ↓ (pos 0)\n",
            "Collection: [\"tools/Synthetic/LexicalOnlyConsumer.cs\"]\nFound:      \"tools/Synthetic/LexicalOnlyConsumer.cs\""
        )
    );
    assert_eq!(METHODS[1].execute().outcome, Outcome::Passed);
}

#[test]
fn single_runs_before_binding_and_retains_sorted_displays() {
    let [target, consumer] = METHODS[2].sources();
    let missing = METHODS[2].check(&[consumer]).unwrap_err();
    assert_eq!(missing.kind, FailureKind::Assertion);
    assert_eq!(
        missing.message,
        "Assert.Single() Failure: The collection was empty"
    );
    let second = file(
        "a.cs",
        "namespace A; static class C { public static bool Target(bool b) => b; }",
    );
    let unresolved = file(
        consumer.relative_path,
        "static class U { static bool M()=>Missing.Target(1); }",
    );
    let err = METHODS[2].check(&[target, unresolved, second]).unwrap_err();
    assert_eq!(err.kind, FailureKind::Assertion);
    assert_eq!(
        err.message,
        concat!(
            "Assert.Single() Failure: The collection contained 2 items\n",
            "Collection: [\"A.C.Target(bool)\", \"Synthetic.TargetType.Target(int)\"]"
        )
    );
}

#[test]
fn same_spelling_and_different_owner_is_a_distinct_symbol_even_in_scribe() {
    let [target, consumer] = METHODS[2].sources();
    let decoy = file(
        "Blueprint/x.scribe.cs",
        "namespace Other; static class TargetType { internal static bool Target(int x)=>false; }",
    );
    let shadow = file(
        consumer.relative_path,
        "namespace Other; static class C { static bool Resolve()=>TargetType.Target(1); }",
    );
    let sources = [target, shadow, decoy];
    let graph = Graph::from_sources(&sources).unwrap();
    let refs = graph.references().unwrap();
    assert_eq!(refs[0].method.display(), "Other.TargetType.Target(int)");
    assert!(
        graph
            .production_reference_paths("Target")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        METHODS[2].check(&sources).unwrap_err().kind,
        FailureKind::Assertion
    );
    let case = file("Blueprint/x.Scribe.cs", decoy.text);
    assert_eq!(
        METHODS[2]
            .check(&[target, consumer, case])
            .unwrap_err()
            .kind,
        FailureKind::Assertion
    );
}

#[test]
fn path_results_are_ordinal_distinct_and_include_scribe_uses() {
    let [target, consumer] = METHODS[2].sources();
    let duplicate = "namespace Synthetic { static class A {
        static bool One()=>TargetType.Target(1);
        static bool Two(){ return TargetType.Target(2); }
    }}";
    let next = "namespace Synthetic; static class B { static bool Call()=>TargetType.Target(3); }";
    let graph = Graph::from_sources(&[
        file("\u{e000}.cs", duplicate),
        target,
        consumer,
        file("😀.scribe.cs", next),
    ])
    .unwrap();
    assert_eq!(graph.references().unwrap().len(), 4);
    assert_eq!(
        graph.production_reference_paths("Target").unwrap(),
        [
            "tools/Synthetic/InvocationConsumer.cs",
            "😀.scribe.cs",
            "\u{e000}.cs"
        ]
    );
}

#[test]
fn escaped_names_and_trivia_resolve_to_the_same_declarations() {
    let target = file(
        "T.cs",
        r"namespace @Synthetic; static class T\u0061rgetType {
        internal static bool @Target(int @value) => v\U00000061lue > 0;
    }",
    );
    for m in [METHODS[0], METHODS[2]] {
        let consumer = m.sources()[1];
        let text = consumer
            .text
            .replace("TargetType.Target", r"@TargetType /*a*/ . T\u0061rget")
            .replace("SomeDelegate", r"@SomeDeleg\u0061te");
        m.check(&[target, file(consumer.relative_path, &text)])
            .unwrap();
    }
}

#[test]
fn overload_resolution_uses_types_and_method_groups_use_the_delegate_signature() {
    let [target, consumer] = METHODS[0].sources();
    let source = target
        .text
        .replace("}", "internal static bool Target(bool b) => b; }");
    let overload = file(target.relative_path, &source);
    let graph = Graph::from_sources(&[overload, consumer]).unwrap();
    assert_eq!(graph.references().unwrap()[0].method.parameter, Some("int"));
    assert_eq!(
        graph.single_method("Target").unwrap_err().kind,
        FailureKind::Assertion
    );
    let changed = consumer.text.replace("int value", "bool flag");
    let graph = Graph::from_sources(&[overload, file(consumer.relative_path, &changed)]).unwrap();
    assert_eq!(
        graph.references().unwrap()[0].method.parameter,
        Some("bool")
    );
    let err = METHODS[0]
        .check(&[target, file(consumer.relative_path, &changed)])
        .unwrap_err();
    assert_eq!(err.kind, FailureKind::UnsupportedSyntax);
    assert!(err.message.contains("TargetType.Target(bool), found 0"));
}

#[test]
fn unqualified_calls_bind_in_their_own_class_only() {
    let text = "namespace N; static class T {
        private static bool Value(int x)=>x>0;
        static bool Call(int arg)=>Value(arg);
    }";
    let graph = Graph::from_sources(&[file("private.cs", text)]).unwrap();
    assert_eq!(
        graph.production_reference_paths("Value").unwrap(),
        ["private.cs"]
    );
    let refs = graph.references().unwrap();
    assert_eq!(refs[0].receiver_type, None);
    assert_eq!(refs[0].caller.owner, refs[0].method.owner);
    let outside = file(
        "o.cs",
        "namespace N; static class O { static bool Test()=>T.Value(1); }",
    );
    let graph = Graph::from_sources(&[file("private.cs", text), outside]).unwrap();
    assert_eq!(
        graph.references().unwrap_err().kind,
        FailureKind::UnsupportedSyntax
    );
}

#[test]
fn ambiguous_and_unsupported_inputs_never_become_absent_references() {
    let [target, consumer] = METHODS[1].sources();
    for body in [
        "static class T { static bool M() => Unknown.Target(1); }",
        "static class T { static bool M(int TargetType) => TargetType.Target(1); }",
        "static class T { const string TargetType = \"name\"; static bool M() => TargetType.Target(1); }",
        "static class T { static bool M() => TargetType.Target(false); }",
        "static class T { static bool M() => TargetType.Target(1,2); }",
        "static class T { static bool M() => TargetType.Target(1) && true; }",
        "static class T { static bool M() => nameof(TargetType.Target); }",
        "static class T { static bool M() => TargetType.Target(; }",
        "static class T { const string S = $\"{TargetType.Target(1)}\"; }",
        "static class T { static bool M() => Missing(); }",
        "static class TargetType { }",
        "using T = Synthetic.TargetType; static class U { static bool M()=>T.Target(1); }",
        "static class C { static bool M()=>true; static bool M()=>false; static bool X()=>M(); }",
        "#if NEVER\nstatic class T { }\n#endif\n",
    ] {
        let text = format!("namespace Synthetic; {body}");
        let err = METHODS[1]
            .check(&[target, file(consumer.relative_path, &text)])
            .expect_err(body);
        assert_eq!(err.kind, FailureKind::UnsupportedSyntax, "{body}: {err}");
        assert!(err.message.starts_with(consumer.relative_path));
    }
    assert_eq!(METHODS[1].execute().outcome, Outcome::Passed);
}

#[test]
fn parallel_invocations_do_not_share_state() {
    std::thread::scope(|scope| {
        for method in METHODS {
            scope.spawn(move || {
                for _ in 0..10 {
                    assert_eq!(method.check(&[]).unwrap_err().kind, FailureKind::Assertion);
                    assert_eq!(method.execute().outcome, Outcome::Passed);
                }
            });
        }
    });
}

#[test]
fn a_pointer_member_access_cannot_resolve_as_a_static_dot_access() {
    let [target, consumer] = METHODS[2].sources();
    let pointer = consumer
        .text
        .replace("TargetType.Target", "TargetType->Target");
    let error = METHODS[2]
        .check(&[target, file(consumer.relative_path, &pointer)])
        .unwrap_err();
    assert_eq!(error.kind, FailureKind::UnsupportedSyntax);
}

#[test]
fn return_type_cannot_break_a_tie_between_same_parameter_signatures() {
    let [target, consumer] = METHODS[1].sources();
    let ambiguous = file(
        consumer.relative_path,
        "namespace Synthetic; static class C {
        static int Other(int x)=>x; static bool Other(int y)=>true;
        static bool Call()=>Other(1);
    }",
    );
    let error = METHODS[1].check(&[target, ambiguous]).unwrap_err();
    assert_eq!(error.kind, FailureKind::UnsupportedSyntax);
}
