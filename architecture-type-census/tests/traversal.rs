//! Callback tests use typed site fixtures. Graph tests use the native
//! resolver with a bounded reference catalog and real selected files.
use architecture_source_graph::binding::{Argument, Target};
use architecture_type_census::{Bindings, Call, FailureKind, File, METHOD, Name, Outcome, Visit};
use std::fs;

const REFS: &[&str] = &[
    "System.String",
    "System.Int32",
    "System.Void",
    "System.Collections.Generic.List`1",
    "System.IO.File",
    "System.Linq.Enumerable",
    "System.Net.Http.HttpClient",
    "System.Threading.Thread",
    "System.Threading.Tasks.Task",
];
const PROD: &str = "tools/StrataLint.Engine/Owner.cs";
const USE: &str = "Blueprint/C.scribe.cs";

fn run(
    rows: &[(&str, &str)],
    resolver: &mut impl Bindings,
) -> architecture_type_census::Observation {
    run_sites(rows, resolver, false)
}

fn imported(
    rows: &[(&str, &str)],
    resolver: &mut impl Bindings,
) -> architecture_type_census::Observation {
    run_sites(rows, resolver, true)
}

fn run_sites(
    rows: &[(&str, &str)],
    resolver: &mut impl Bindings,
    imports: bool,
) -> architecture_type_census::Observation {
    with_files(rows, |paths| {
        if imports {
            METHOD.execute_with_imports(paths, REFS, resolver)
        } else {
            METHOD.execute_bound(paths, REFS, resolver)
        }
    })
}

fn with_files<T>(rows: &[(&str, &str)], run: impl FnOnce(&[File<'_>]) -> T) -> T {
    let root = tempfile::tempdir().unwrap();
    let files: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(i, (_, text))| {
            let path = root.path().join(i.to_string());
            fs::write(&path, text).unwrap();
            path
        })
        .collect();
    let paths: Vec<_> = rows
        .iter()
        .zip(&files)
        .map(|((path, _), full_path)| File {
            relative_path: path,
            full_path,
        })
        .collect();
    run(&paths)
}

#[derive(Default)]
struct Probe {
    names: Vec<String>,
    calls: Vec<(String, Vec<String>)>,
    bind_static: bool,
    unknown: Option<&'static str>,
}
fn id(v: Visit<'_>, name: &str) -> u64 {
    v.declarations
        .types
        .iter()
        .find(|t| t.name == name)
        .unwrap()
        .id
}
impl Bindings for Probe {
    fn name(&mut self, v: Visit<'_>) -> Result<Name, String> {
        let text = v.text();
        self.names.push(text.to_owned());
        if self.unknown == Some(text) {
            return Err("unbound name".into());
        }
        match (v.path, text) {
            (USE, "Alias") if v.node.parent().unwrap().kind() == "variable_declaration" => {
                Ok(Name::AliasToType(id(v, "Live")))
            }
            ("tools/tests/Alias.cs", "Live") => Ok(Name::NamedType(id(v, "Live"))),
            (USE, "Box<string>") => Ok(Name::NamedType(id(v, "Box"))),
            (_, "InvalidType") => Ok(Name::NamedType(u64::MAX)),
            _ => Ok(Name::Other),
        }
    }
    fn invocation(&mut self, v: Visit<'_>) -> Result<Call, String> {
        let chain = v
            .enclosing
            .iter()
            .map(|&id| {
                v.declarations
                    .types
                    .get(id as usize)
                    .map_or("<group>".to_owned(), |t| t.name.clone())
            })
            .collect();
        self.calls.push((v.text().to_owned(), chain));
        if self.unknown == Some(v.text()) {
            return Err("missing conversion".into());
        }
        match v.text() {
            "BadGroup()" => Ok(Call::Group(0)),
            "BadOwner()" => Ok(Call::Extension(u64::MAX)),
            "x.GoFirst()" => Ok(Call::Reduced(id(v, "G"))),
            "H.Go(x)" => Ok(Call::Extension(id(v, "H"))),
            _ if self.bind_static => v.static_extension(
                &[id(v, "E")],
                &Target::Source(id(v, "R")),
                &[Argument::Value {
                    ty: &Target::Metadata("System.Int32".into()),
                    interfaces: &[],
                }],
            ),
            _ => Ok(Call::Other),
        }
    }
}
#[test]
fn candidates_come_from_actual_parts_and_calls_use_the_lexical_chain() {
    let owner = "static class E {extension(R){public static int F(int i)=>R.F(1);} class Inner { int G()=>R.F(2); } }";
    let mut probe = Probe {
        bind_static: true,
        ..Default::default()
    };
    let rows = [(PROD, owner), (USE, "class R {}")];
    let result = run(&rows, &mut probe);
    assert!(matches!(
        result.outcome,
        Outcome::Failed {
            kind: FailureKind::Assertion,
            ..
        }
    ));
    assert_eq!(result.census[0].qualified_name, "E");
    assert!(result.census[0].reference_paths.is_empty());
    assert_eq!(probe.calls[0].1, ["<group>", "E"]);
    assert_eq!(probe.calls[1].1, ["Inner", "E"]);
    let result = run(
        &[(PROD, owner), (USE, "class R { int G()=>R.F(2); }")],
        &mut probe,
    );
    assert_eq!(result.census.len(), 1);
    assert_eq!(result.census[0].qualified_name, "E.Inner");
    assert_eq!(probe.calls.last().unwrap().1, ["R"]);
}

#[test]
fn main_and_candidates_are_compilation_wide_but_declaration_paths_are_not() {
    const CLI: &str = "tools/StrataLint.Cli/Part.cs";
    let production = (
        PROD,
        "partial class Start {} partial class Dead {} delegate void D(); enum State { X } record Job(); interface I {} struct S {}",
    );
    let other = (
        USE,
        "partial class Start { public static int Main(string[] args)=>0; } partial class Dead {}",
    );
    let part = (CLI, "partial class Dead {}");
    for rows in [[production, other, part], [other, part, production]] {
        let result = run(&rows, &mut Probe::default());
        assert!(matches!(
            result.outcome,
            Outcome::Failed {
                kind: FailureKind::Assertion,
                ..
            }
        ));
        let names: Vec<_> = result
            .census
            .iter()
            .map(|c| c.qualified_name.as_str())
            .collect();
        assert_eq!(names, ["D", "Dead", "I", "Job", "S", "State"]);
        assert_eq!(result.census[1].declaration_paths, [CLI, PROD]);
    }
}

#[test]
fn partial_binding_fails_even_when_a_later_call_would_keep_the_only_candidate_live() {
    let prod = (
        PROD,
        "static class E {extension(R){public static int F(int i)=>i;}}",
    );
    let other = (USE, "class R { int G()=>R.F(1)+R.F(2); }");
    let mut probe = Probe {
        bind_static: true,
        ..Default::default()
    };
    for (name, error) in [("G", "unbound name"), ("R.F(1)", "missing conversion")] {
        probe.unknown = Some(name);
        let failed = run(&[prod, other], &mut probe);
        assert_eq!(
            failed.outcome,
            Outcome::Error {
                message: format!("{USE}: byte {}: {error}", other.1.find(name).unwrap())
            }
        );
        assert_eq!(failed.test_id, METHOD.test_id);
        assert!(failed.census.is_empty());
        assert_eq!(probe.calls.last().unwrap().0, "R.F(2)");
        probe.unknown = None;
        assert_eq!(run(&[prod, other], &mut probe).outcome, Outcome::Passed);
    }
}

#[test]
fn aliases_and_generic_uses_before_their_declarations_keep_original_ids() {
    let prod = (PROD, "class Box<T> {} class Live {}");
    let mut probe = Probe::default();
    let source = "class U { Box<string> a; Alias b; }";
    let result = run(
        &[
            (USE, source),
            ("tools/tests/Alias.cs", "global using Alias=Live;"),
            prod,
        ],
        &mut probe,
    );
    assert_eq!(result.outcome, Outcome::Passed);
    assert_eq!(
        probe
            .names
            .iter()
            .filter(|n| n.as_str() == "Box<string>")
            .count(),
        1
    );
    assert_eq!(
        probe.names.iter().filter(|n| n.as_str() == "Box").count(),
        1
    );
    assert_eq!(
        probe.names.iter().filter(|n| n.as_str() == "Live").count(),
        2
    );
    assert!(!probe.names.iter().any(|n| n == "System"));
    let result = run(&[prod, (USE, "class U {}")], &mut probe);
    assert_eq!(result.census.len(), 2);
}

#[test]
fn reduced_and_direct_extensions_are_independent_of_the_callers_type() {
    let prod = (
        PROD,
        "static class G { public static void GoFirst(this int x) {} } static class H {public static void Go(this int x) {}}",
    );
    let usage = "class Consumer { void Run(int x){ x.GoFirst(); H.Go(x); } }";
    let mut probe = Probe::default();
    let result = run(&[prod, (USE, usage)], &mut probe);
    assert_eq!(result.outcome, Outcome::Passed);
    let test = "tools/tests/S.cs";
    let result = run(&[prod, (test, usage)], &mut probe);
    assert_eq!(result.census.len(), 2);
    for entry in result.census {
        assert_eq!(entry.reference_paths, [test]);
    }
}

#[test]
fn syntax_is_visited_in_preorder_with_comments_and_literals_excluded() {
    let mut probe = Probe::default();
    let body = r#"class Outer { class Inner { void Run(){ Use(F(G()),"Fake()"); /* X(); */ } } int P=>H(); }"#;
    let result = run(&[(USE, body)], &mut probe);
    assert_eq!(result.outcome, Outcome::Passed);
    assert_eq!(
        probe.calls.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
        [r#"Use(F(G()),"Fake()")"#, "F(G())", "G()", "H()"]
    );
    assert!(probe.calls[..3].iter().all(|c| c.1 == ["Inner", "Outer"]));
    assert_eq!(probe.calls[3].1, ["Outer"]);
}

#[test]
fn invalid_binding_ids_syntax_and_read_errors_remain_distinct() {
    for (text, diagnostic) in [
        ("InvalidType x;", "unknown source type"),
        ("void M()=>BadGroup();", "unknown extension grouping"),
        ("void M()=>BadOwner();", "unknown source type"),
        (
            "void M(){\n#if UNKNOWN\nF();\n#endif\n}",
            "conditional reference scope",
        ),
    ] {
        let source = format!("class C {{ {text} }}");
        let failed = run(&[(PROD, &source)], &mut Probe::default());
        assert!(
            matches!(&failed.outcome,Outcome::Error{message} if message.contains(diagnostic)),
            "{:?}",
            failed.outcome
        );
    }
    let mut probe = Probe::default();
    let result = run(&[(PROD, "class Broken {")], &mut probe);
    assert!(matches!(result.outcome, Outcome::Error { .. }));
    let dir = tempfile::tempdir().unwrap();
    let result = METHOD.execute_bound(
        &[File {
            relative_path: PROD,
            full_path: dir.path(),
        }],
        REFS,
        &mut probe,
    );
    assert!(matches!(
        result.outcome,
        Outcome::Failed {
            kind: FailureKind::InvalidOperation,
            ..
        }
    ));
    assert!(probe.names.is_empty() && probe.calls.is_empty());
}

#[test]
fn static_query_reads_actual_name_count_and_mode_and_preserves_ambiguity() {
    let prod = (
        PROD,
        "static class E {extension(R){public static int F(int i)=>1;}}",
    );
    let mut probe = Probe {
        bind_static: true,
        ..Default::default()
    };
    for call in [
        "R.M(1)",
        "R.F()",
        "R.F(1,2)",
        "R.F(ref x)",
        "R.F(in x)",
        "R.F(out x)",
        "R.F(i: 1)",
        "R.F<int>(1)",
    ] {
        let source = format!("class R {{ int x; int G()=>{call}; }}");
        let r = run(&[prod, (USE, &source)], &mut probe);
        assert!(
            matches!(&r.outcome, Outcome::Error { .. }),
            "{call} {:?}",
            r.outcome
        );
    }
    let use_site = (USE, "class R { int G()=>R.@F(/*x*/ 1); }");
    assert_eq!(run(&[prod, use_site], &mut probe).outcome, Outcome::Passed);
    let duplicate = (
        PROD,
        "static class E {extension(R){public static int F(int i)=>1; public static int F(int i)=>2;}}",
    );
    let r = run(&[duplicate, use_site], &mut probe);
    assert!(matches!(
        r.outcome,
        Outcome::Failed {
            kind: FailureKind::Assertion,
            ..
        }
    ));
    assert_eq!(r.census[0].qualified_name, "E");
}

#[test]
fn a_ref_struct_needs_identity_in_the_selected_tier() {
    struct Tier {
        outer: bool,
    }
    impl Bindings for Tier {
        fn name(&mut self, v: Visit<'_>) -> Result<Name, String> {
            // The only candidate E has no explicit named references here.
            match v.text() {
                n @ ("S" | "R" | "I")
                    if !matches!(
                        v.node.parent().unwrap().kind(),
                        "struct_declaration" | "class_declaration" | "interface_declaration"
                    ) =>
                {
                    Ok(Name::NamedType(id(v, n)))
                }
                _ => Ok(Name::Other),
            }
        }
        fn invocation(&mut self, v: Visit<'_>) -> Result<Call, String> {
            let s = Target::Source(id(v, "S"));
            let interfaces = [Target::Source(id(v, "I"))];
            v.static_extension(
                &[id(v, if self.outer { "A" } else { "E" })],
                &Target::Source(id(v, "R")),
                &[Argument::Value {
                    ty: &s,
                    interfaces: &interfaces,
                }],
            )
        }
    }
    let inner = (
        PROD,
        "namespace N { public static class E { extension(R) { public static int F(I x)=>1; } } }",
    );
    let body = "namespace N { public interface I {} public ref struct S : I {} public class R {} public class C { public static int Run(S x)=>R.F(x); } } public static class A { extension(N.R) { public static int F(N.S x)=>2; } }";
    for outer in [false, true, false] {
        let observed = run(&[inner, (USE, body)], &mut Tier { outer });
        if outer {
            assert!(matches!(
                observed.outcome,
                Outcome::Failed {
                    kind: FailureKind::Assertion,
                    ..
                }
            ));
            assert_eq!(observed.census.len(), 1);
            assert_eq!(observed.census[0].qualified_name, "N.E");
        } else {
            assert!(matches!(observed.outcome, Outcome::Error { .. }));
            assert!(observed.census.is_empty());
        }
    }
    for keyword in ["struct", "class"] {
        let owner = body.replace("ref struct", keyword);
        assert_eq!(
            run(&[inner, (USE, &owner)], &mut Tier { outer: false }).outcome,
            Outcome::Passed
        );
    }
}

#[test]
fn contextual_names_are_visited_even_when_the_grammar_classifies_them_as_keywords() {
    let source = "class T<K,V> where K: unmanaged where V:notnull {
        nint x; nuint y; void M(){ if (x is _) {} var z=typeof(nint); }
    }";
    let mut probe = Probe::default();
    let result = run(&[(USE, source)], &mut probe);
    assert_eq!(result.outcome, Outcome::Passed);
    let visits: Vec<_> = probe
        .names
        .iter()
        .map(String::as_str)
        .filter(|s| matches!(*s, "unmanaged" | "notnull" | "nint" | "nuint" | "_" | "var"))
        .collect();
    assert_eq!(
        visits,
        ["unmanaged", "notnull", "nint", "nuint", "_", "var", "nint"]
    );
    probe.unknown = Some("nint");
    let result = run(&[(USE, source)], &mut probe);
    assert!(matches!(result.outcome, Outcome::Error { .. }));
}

#[test]
fn positional_pattern_keeps_the_named_type_and_the_first_missing_call() {
    struct Exact {
        missing: bool,
        calls: Vec<usize>,
        types: Vec<usize>,
    }
    impl Bindings for Exact {
        fn name(&mut self, v: Visit<'_>) -> Result<Name, String> {
            if v.path == USE && v.text() == "P" {
                self.types.push(v.node.start_byte());
                return Ok(Name::NamedType(id(v, "P")));
            }
            Ok(Name::Other)
        }
        fn invocation(&mut self, v: Visit<'_>) -> Result<Call, String> {
            self.calls.push(v.node.start_byte());
            if v.text() != "Real(input)" {
                Err("no invocation at this offset".into())
            } else if self.missing {
                Err("real call missing".into())
            } else {
                Ok(Call::Other)
            }
        }
    }
    let prod = (PROD, "public sealed record P(int Value);\n");
    let consumer = "public static class Consumer {
    public static bool Match(object input) => input is P(1) && Real(input);
    private static bool Real(object input) => true;
}
";
    for (pattern, call) in [("P(1)", 94), ("P { Value: 1 }", 104)] {
        let source = consumer.replace("P(1)", pattern);
        for missing in [false, true, false] {
            let mut bindings = Exact {
                missing,
                calls: vec![],
                types: vec![],
            };
            let result = run(&[prod, (USE, &source)], &mut bindings);
            assert_eq!(bindings.calls, [call]);
            assert_eq!(bindings.types, [86]);
            assert!(result.census.is_empty());
            if missing {
                assert_eq!(
                    result.outcome,
                    Outcome::Error {
                        message: format!("{USE}: byte {call}: real call missing")
                    }
                );
            } else {
                assert_eq!(result.outcome, Outcome::Passed);
            }
        }
    }
}

#[test]
fn pattern_heads_are_not_calls_but_nested_expressions_and_guards_are() {
    let source = r#"namespace N {
        record P(int Value);
        record Pair(P Left, P Right);
        record Box<T>(T Value);
        record @nameof(int Value);
        class C {
            bool Test(object x) => x switch {
                Pair(P(1), P(2)) when Real(x) => true,
                global::N.P(Value: 3) => true,
                N.P(4) or @nameof(5) => true,
                Box<int>(6) => true,
                Box<string>(nameof(P) + nameof(Box<int>.Value)) => true,
                nameof(C) => true,
                _ => x is not P(7) && Real(P(1))
            };
            bool Real(object x) => true;
            P P(int n) => new(n);
        }
    }"#;
    for unknown in [None, Some("nameof(P)"), None] {
        let mut probe = Probe {
            unknown,
            ..Default::default()
        };
        let result = run(&[(USE, source)], &mut probe);
        assert_eq!(
            probe.calls.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
            [
                "Real(x)",
                "nameof(P)",
                "nameof(Box<int>.Value)",
                "nameof(C)",
                "Real(P(1))",
                "P(1)"
            ],
        );
        if let Some(missing) = unknown {
            assert_eq!(
                result.outcome,
                Outcome::Error {
                    message: format!(
                        "{USE}: byte {}: missing conversion",
                        source.find(missing).unwrap()
                    )
                }
            );
        } else {
            assert_eq!(result.outcome, Outcome::Passed);
        }
    }
}

#[test]
fn nested_patterns_and_identical_method_calls_keep_separate_roles() {
    struct Sites {
        missing: Option<usize>,
        names: Vec<usize>,
        calls: Vec<usize>,
    }
    impl Bindings for Sites {
        fn name(&mut self, v: Visit<'_>) -> Result<Name, String> {
            let pos = v.node.start_byte();
            if v.path == USE && matches!(pos, 86 | 88 | 157) {
                self.names.push(pos);
                return Ok(Name::NamedType(id(v, v.text())));
            }
            if v.path == PROD && pos == 58 {
                return Ok(Name::NamedType(id(v, "P")));
            }
            Ok(Name::Other)
        }

        fn invocation(&mut self, v: Visit<'_>) -> Result<Call, String> {
            let pos = v.node.start_byte();
            self.calls.push(pos);
            if !matches!(pos, 97 | 102) {
                Err("no invocation at this offset".into())
            } else if self.missing == Some(pos) {
                Err("real missing".into())
            } else {
                Ok(Call::Other)
            }
        }
    }

    let prod = (
        PROD,
        "public sealed record P(int Value);\npublic sealed record B(P Inner);\n",
    );
    let twin = "public static class Consumer {
    public static bool Match(object input) => input is B(P(_)) && Real(P(_));
    private const int _ = 1;
    private static P P(int k) => new(k);
    private static bool Real(object input) => true;
}
";
    for source in [twin.to_owned(), twin.replace("B(P(_))", "B(P(1))")] {
        for missing in [None, Some(97), Some(102), None] {
            let mut sites = Sites {
                missing,
                names: vec![],
                calls: vec![],
            };
            let result = run(&[prod, (USE, &source)], &mut sites);
            assert_eq!(sites.names, [86, 88, 157]);
            assert_eq!(sites.calls, [97, 102]);
            assert!(result.census.is_empty());
            if let Some(pos) = missing {
                assert_eq!(
                    result.outcome,
                    Outcome::Error {
                        message: format!("{USE}: byte {pos}: real missing")
                    }
                );
            } else {
                assert_eq!(result.outcome, Outcome::Passed);
            }
        }
    }
}

#[test]
fn patterns_propagate_through_wrappers_and_stop_at_expression_boundaries() {
    let source = r#"namespace N {
        record P(int V);
        record G<T>(T V);
        class C {
            const int _ = 1;
            bool F(object x) => x is G<G<P>>(N.G<N.P>(N.P(_)))
                || x is G<P>(V: ((P(_))))
                || x is G<(P,P)>((P(_), P(_)))
                || x is G<P[]>([.. [P(_)]])
                || x is G<string>(nameof(_))
                || x is nameof(_)
                || Real([P(_), P(1)]);
            P P(int k) => new(k);
            bool Real(P[] ps) => true;
        }
    }"#;
    let mut probe = Probe::default();
    let result = run(&[(USE, source)], &mut probe);
    assert_eq!(result.outcome, Outcome::Passed);
    assert_eq!(
        probe.calls.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
        [
            "nameof(_)",
            "nameof(_)",
            "Real([P(_), P(1)])",
            "P(_)",
            "P(1)"
        ]
    );
}

#[test]
fn selected_imports_credit_original_types_by_scope_and_preserve_other_visits() {
    let use_site = "/* λ */ global using A = global::Left.Item /* end */;
        using static Right.Item;
        using B = Left.Box<Right.Arg>;
        class Consumer { A Get(A x) => Echo(x); A Echo(A x) => x; }";
    let decl = "namespace Left { public partial class Item {} public class Box<T> {} }
                namespace Right { public class Item {} }";
    let rows = [
        (USE, use_site),
        (PROD, decl),
        (
            "tools/StrataLint.Cli/X.cs",
            "namespace Left { public partial class Item {} }",
        ),
        ("Arg.cs", "namespace Right { public class Arg {} }"),
    ];
    let mut probe = Probe::default();
    let result = imported(&rows, &mut probe);
    assert_eq!(result.outcome, Outcome::Passed);
    assert_eq!(probe.names.iter().filter(|s| *s == "Item").count(), 3);
    assert!(!probe.names.iter().any(|s| s == "Box<Right.Arg>"));
    assert_eq!(probe.names.iter().filter(|s| *s == "Arg").count(), 2);
    assert_eq!(probe.names.iter().filter(|s| *s == "A").count(), 5);
    assert_eq!(probe.calls[0].0, "Echo(x)");
    let mut old = Probe::default();
    let result = run(&rows, &mut old);
    assert_eq!(result.census.len(), 3);
    assert_eq!(old.names.iter().filter(|s| *s == "Item").count(), 5);
    assert!(old.names.iter().any(|s| s == "Box<Right.Arg>"));
}

#[test]
fn repeated_and_test_only_imports_use_their_actual_paths() {
    let decl = (
        PROD,
        "namespace L { public class C {} } namespace R { public class C {} }",
    );
    let tests = ("tools/tests/C.cs", "using P = L.C; using static L.C;");
    let consumer = (USE, "using P = R.C;");
    for rows in [[consumer, tests, decl], [decl, tests, consumer]] {
        let result = imported(&rows, &mut Probe::default());
        assert!(matches!(
            result.outcome,
            Outcome::Failed {
                kind: FailureKind::Assertion,
                ..
            }
        ));
        assert_eq!(result.census.len(), 1);
        assert_eq!(result.census[0].qualified_name, "L.C");
        assert_eq!(result.census[0].reference_paths, [tests.0]);
    }
}

#[test]
fn file_local_import_does_not_credit_an_ordinary_namesake() {
    let prod = (PROD, "class Kind {}");
    let local = (USE, "using static Kind; file class Kind {}");
    let other = ("tools/tests/Kind.cs", "using static Kind;");
    for rows in [[local, prod, other], [prod, other, local]] {
        let result = imported(&rows, &mut Probe::default());
        assert_eq!(result.census.len(), 1, "{:?}", result.outcome);
        assert_eq!(result.census[0].reference_paths, [other.0]);
    }
}

#[test]
fn alias_qualified_and_nested_generic_targets_leave_qualifiers_to_the_provider() {
    let mut probe = Probe::default();
    let outer = "namespace N { public class Box<T> { public class Inner<U> {} } }";
    let source = "using Alias = N; namespace Scope {
        using A = Alias::Box<int>.Inner<string>;
        using B = Alias::Box<int>;
    }";
    let result = imported(&[(PROD, outer), (USE, source)], &mut probe);
    assert_eq!(result.outcome, Outcome::Passed);
    assert_eq!(probe.names.iter().filter(|s| *s == "Box<int>").count(), 1);
    assert!(!probe.names.iter().any(|s| s == "Inner<string>"));
    assert_eq!(probe.names.iter().filter(|s| *s == "Alias").count(), 3);
}

#[test]
fn unresolved_import_or_remaining_site_never_becomes_an_empty_success() {
    let decl = (PROD, "namespace N { public class Box<T> {} }");
    let good = "using A = N.Box<Arg>; using NS = N; using M = System.IO.File;
          class Arg { A Get(A x) => Send(x); A Send(A x) => x; }";
    let rows = [decl, (USE, good)];
    for key in ["N", "A", "Arg", "File", "Send(x)"] {
        let mut probe = Probe {
            unknown: Some(key),
            ..Default::default()
        };
        let fault = imported(&rows, &mut probe);
        assert!(matches!(fault.outcome, Outcome::Error { .. }), "{key}");
        assert_eq!(probe.calls.len(), 1);
        assert!(fault.census.is_empty());
        let restored = imported(&rows, &mut Probe::default());
        assert_eq!(restored.outcome, Outcome::Passed);
        assert_eq!(fault.test_id, restored.test_id);
    }
    let mut probe = Probe::default();
    let fault = imported(
        &[decl, (USE, "using A = Missing.Box<Arg>; class Arg {}")],
        &mut probe,
    );
    assert!(matches!(fault.outcome, Outcome::Error { .. }));
    assert!(fault.census.is_empty() && probe.names.is_empty());
    assert_eq!(imported(&rows, &mut probe).outcome, Outcome::Passed);
}

#[test]
fn a_misplaced_directive_cannot_create_a_reference() {
    for misplaced in [
        "class A {} using static A;",
        "namespace N { class A {} /* x */ using T = A; }",
    ] {
        let result = imported(&[(PROD, misplaced)], &mut Probe::default());
        assert!(
            matches!(result.outcome, Outcome::Error { message } if message.contains("misplaced using directive"))
        );
        assert!(result.census.is_empty());
    }
    let valid = "namespace N;
#nullable enable
/* before */ using static A; class A {}";
    assert_eq!(
        imported(&[(PROD, valid)], &mut Probe::default()).outcome,
        Outcome::Passed
    );
}

#[test]
fn same_spelling_keeps_the_alias_identifier_and_its_use_distinct() {
    #[derive(Default)]
    struct Sites {
        missing: Option<usize>,
        seen: Vec<usize>,
    }
    impl Bindings for Sites {
        fn name(&mut self, v: Visit<'_>) -> Result<Name, String> {
            if v.path == USE && v.text() == "C" {
                let pos = v.node.start_byte();
                self.seen.push(pos);
                if self.missing == Some(pos) {
                    return Err("unbound site".into());
                }
                if v.node.parent().unwrap().kind() == "variable_declaration" {
                    return Ok(Name::AliasToType(id(v, "C")));
                }
            }
            Ok(Name::Other)
        }
        fn invocation(&mut self, _: Visit<'_>) -> Result<Call, String> {
            Err("unbound call".into())
        }
    }
    let code = "using C = N.C; class D { C field; }";
    let rows = [(USE, code), (PROD, "namespace N { public class C {} }")];
    for missing in [None, Some(6), Some(25), None] {
        let mut probe = Sites {
            missing,
            ..Sites::default()
        };
        let result = imported(&rows, &mut probe);
        assert_eq!(probe.seen, [6, 25]);
        assert!(result.census.is_empty());
        if let Some(pos) = missing {
            assert_eq!(
                result.outcome,
                Outcome::Error {
                    message: format!("{USE}: byte {pos}: unbound site")
                }
            );
        } else {
            assert_eq!(result.outcome, Outcome::Passed);
        }
    }
}

// The unit compilation has only the public System types in REFS and the
// explicitly named occupied roots. The graph still resolves every site.
struct Catalog {
    public: Vec<String>,
    roots: std::collections::BTreeSet<String>,
}

impl architecture_source_graph::binding::CensusReferences for Catalog {
    fn public_types(&self) -> &[String] {
        &self.public
    }
    fn occupied_roots(&self) -> &std::collections::BTreeSet<String> {
        &self.roots
    }
}

fn catalog() -> Catalog {
    Catalog {
        public: REFS.iter().map(|s| s.to_string()).collect(),
        roots: ["System".into(), "Hidden".into()].into(),
    }
}

fn graph(rows: &[(&str, &str)]) -> architecture_type_census::Observation {
    selected(rows, &catalog())
}

fn selected(rows: &[(&str, &str)], catalog: &Catalog) -> architecture_type_census::Observation {
    with_files(rows, |files| METHOD.execute_graph(files, catalog))
}

#[test]
fn graph_uses_original_source_ids_for_qualifiers_and_arguments() {
    let types = "namespace N { public class K {} public class Box<T> {} } namespace M { public class K {} }";
    let uses = "using A = N.K; using System.IO; class App { N.Box<A> f; File g; }";
    let result = graph(&[(USE, uses), (PROD, types)]);
    assert!(
        matches!(
            result.outcome,
            Outcome::Failed {
                kind: FailureKind::Assertion,
                ..
            }
        ),
        "{result:?}"
    );
    assert_eq!(result.census.len(), 1);
    assert_eq!(result.census[0].qualified_name, "M.K");
    assert!(result.census[0].reference_paths.is_empty());
    let recovered = graph(&[(USE, "class App { N.Box<N.K> f; M.K g; }"), (PROD, types)]);
    assert_eq!(recovered.outcome, Outcome::Passed);
}

#[test]
fn graph_does_not_infer_an_import_argument_from_its_resolved_outer_type() {
    let types = "namespace N { public class K {} public class Box<T> {} }";
    let uses = "using A = N.Box<N.K>; class App { A f; }";
    let result = graph(&[(USE, uses), (PROD, types)]);
    assert!(
        matches!(result.outcome, Outcome::Error { message } if message.starts_with(&format!("{USE}: byte 16:")))
    );
    assert!(result.census.is_empty());
}

#[test]
fn graph_queries_static_calls_and_receivers_even_on_exact_collisions() {
    let owner = "namespace N { public static class C { public static int F(int n) => 1; } }";
    let call = "class Use { int Run() => N.C.F(1); }";
    for duplicate in ["", owner] {
        let result = graph(&[(USE, call), (PROD, owner), ("other.cs", duplicate)]);
        assert_eq!(result.outcome, Outcome::Passed);
        let test = graph(&[
            ("tools/tests/T.cs", call),
            (PROD, owner),
            ("other.cs", duplicate),
        ]);
        assert_eq!(test.census.len(), 1, "{test:?}");
        assert_eq!(test.census[0].reference_paths, ["tools/tests/T.cs"]);
    }
}

#[test]
fn graph_propagates_unknown_invocations_without_inventing_an_ordinary_call() {
    let owner = "public static class C { public static int F(int n) => 1; }";
    let bad = "class D { int Run(int x) => C.F(x); Missing late; }";
    let result = graph(&[(PROD, owner), (USE, bad)]);
    let first = format!("{USE}: byte {}:", bad.find("C.F").unwrap());
    assert!(
        matches!(&result.outcome,Outcome::Error{message} if message.starts_with(&first) && message.contains("argument")),
        "{result:?}"
    );
    assert!(result.census.is_empty());
    let retry = graph(&[
        (PROD, owner),
        (USE, "class D { int Run(int x) => C.F(1); }"),
    ]);
    assert_eq!(retry.test_id, result.test_id);
    assert_eq!(retry.outcome, Outcome::Passed);
}

#[test]
fn graph_merges_unbound_segments_and_bound_imports_in_file_order() {
    let decl = (
        PROD,
        "namespace N { public class K {} public static class Lib {} }",
    );
    let source = "/* α */ using Lost.Δ.One; using A = N.K; using Lost.Δ.One;
        using static N.Lib; using File = System.IO.File; using Lost.End;
        class App { A f; File g; }";
    let another = (
        "A.cs",
        "/* α */ using Lost.Δ.One; using System.IO; class Later { File f; }",
    );
    for rows in [
        [(USE, source), another, decl],
        [another, decl, (USE, source)],
    ] {
        let obs = graph(&rows);
        assert_eq!(obs.outcome, Outcome::Passed);
        let strict = imported(&rows, &mut Probe::default());
        assert!(matches!(strict.outcome,Outcome::Error{ref message} if message.contains("Lost")));
        assert_eq!(obs.test_id, strict.test_id);
        assert_eq!(obs.display_name, strict.display_name);
    }
}

#[test]
fn graph_does_not_drop_the_file_or_a_later_use_with_the_same_spelling() {
    let dead = (PROD, "public class K {}");
    let test = (
        "tools/tests/T.cs",
        "using Absent.K; class Test { K field; }",
    );
    let obs = graph(&[test, dead]);
    assert!(
        matches!(
            obs.outcome,
            Outcome::Failed {
                kind: FailureKind::Assertion,
                ..
            }
        ),
        "{obs:?}"
    );
    assert_eq!(obs.census[0].reference_paths, [test.0]);
    let unused = graph(&[(USE, "using Absent.K; class D {}"), dead]);
    assert!(unused.census[0].reference_paths.is_empty());
    assert_eq!(graph(&[(USE, test.1), dead]).outcome, Outcome::Passed);

    let bad = "using Absent.K; class D { Absent.K first; Other second; }";
    let failure = graph(&[(USE, bad), dead]);
    let first = format!("{USE}: byte {}:", bad.rfind("Absent").unwrap());
    assert!(
        matches!(&failure.outcome,Outcome::Error{message} if message.starts_with(&first)),
        "{failure:?}"
    );
    assert!(failure.census.is_empty());
    assert_eq!(graph(&[(USE, test.1), dead]).outcome, Outcome::Passed);
}

#[test]
fn graph_requires_complete_evidence_and_excludes_uncertain_imports() {
    let rows = [(USE, "using Missing.Root; class D {}")];
    let incomplete = Catalog {
        public: REFS.iter().map(|s| s.to_string()).collect(),
        roots: ["Elsewhere".into()].into(),
    };
    let obs = selected(&rows, &incomplete);
    assert!(matches!(obs.outcome,Outcome::Error{message} if message.contains("<references>")));
    assert!(obs.census.is_empty());
    for input in [
        "using Hidden.Type;",
        "using System.Unknown;",
        "using A = Lost.Name;",
        "using static Lost.Name;",
        "global using Lost.Name;",
        "namespace NS { using Lost.Name; }",
        "using Q.Child; class Q<T> {}",
        "using Absent.Root; class D { int P => Missing.F(); }",
        "using Absent.Root; class D { int P => Unknown(); }",
    ] {
        let obs = graph(&[(USE, input)]);
        assert!(
            matches!(obs.outcome, Outcome::Error { .. }),
            "{input}: {obs:?}"
        );
        assert!(obs.census.is_empty());
    }
    assert_eq!(graph(&rows).outcome, Outcome::Passed);
}

#[test]
fn graph_keeps_primary_parameter_and_field_lookup_in_their_own_scopes() {
    let owner = (
        PROD,
        "public class K {} public static class field { public static int Read(int n) => 1; }",
    );
    let body = "class D(K p) { class K {} int P => field.Read(1); }";
    let failure = graph(&[owner, (USE, body)]);
    assert!(matches!(failure.outcome, Outcome::Error { .. }));
    assert!(failure.census.is_empty());
    let fixed = body.replace("field.Read", "@field.Read");
    let obs = graph(&[owner, (USE, &fixed)]);
    assert_eq!(obs.outcome, Outcome::Passed);
}

#[test]
fn graph_uncertain_identifier_boundaries_cannot_support_a_zero_reference_finding() {
    let owner = "public class Kept {}";
    for (use_site, declaration) in [
        ("using Kept𝐀bc.T;", owner),
        (r"using Kept\U0001D400bc.T;", owner),
        ("using Kept.T;", "public class Kept𝐀bc {}"),
        ("using Kept.T;", r"public class Kept\U0001D400bc {}"),
    ] {
        let result = graph(&[(USE, use_site), (PROD, declaration)]);
        assert!(
            matches!(result.outcome, Outcome::Error { .. }),
            "{use_site} {declaration}: {result:?}"
        );
        assert!(result.census.is_empty());
        let restored = graph(&[
            (USE, "using Missing.Δ; class Use { Kept f; }"),
            (PROD, owner),
        ]);
        assert_eq!(restored.outcome, Outcome::Passed);
    }
}

#[test]
fn graph_requires_segment_evidence_for_intrinsic_keywords() {
    let owner = (PROD, "public class Kept {}");
    for word in ["__arglist", "__makeref", "__reftype", "__refvalue"] {
        for prefix in ["", "Missing."] {
            let use_site = format!("using {prefix}{word}.T; class Use {{ Kept f; }}");
            let result = graph(&[(USE, &use_site), owner]);
            assert!(
                matches!(result.outcome, Outcome::Error { .. }),
                "{use_site}: {result:?}"
            );
            assert!(result.census.is_empty());
            let escaped = format!("using {prefix}@{word}.T; class Use {{ Kept f; }}");
            assert_eq!(graph(&[(USE, &escaped), owner]).outcome, Outcome::Passed);
        }
    }
}

#[test]
fn selected_fifo_never_waits_for_a_writer_or_supplies_an_empty_source() {
    use rustix::fs::{CWD, Mode, mkfifoat};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input");
    let alias = dir.path().join("alias");
    mkfifoat(CWD, &path, Mode::RUSR | Mode::WUSR).unwrap();
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    for p in [&path, &alias] {
        let files = [File {
            relative_path: USE,
            full_path: p,
        }];
        let result = METHOD.execute(&files, |_, _| panic!("binding a pipe"));
        assert!(matches!(
            result.outcome,
            Outcome::Failed {
                kind: FailureKind::InvalidOperation,
                ..
            }
        ));
        assert!(result.census.is_empty());
    }
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"class C {}").unwrap();
    let files = [File {
        relative_path: USE,
        full_path: &alias,
    }];
    assert_eq!(
        METHOD.execute_graph(&files, &catalog()).outcome,
        Outcome::Passed
    );
}

#[test]
fn acquire_the_complete_catalog_once_after_the_last_source_and_retry_fresh() {
    let calls = std::cell::Cell::new(0);
    let acquire = || -> Result<Catalog, String> {
        calls.set(calls.get() + 1);
        Err("bad catalog".into())
    };
    with_files(
        &[
            (PROD, "public class Kept {}"),
            (USE, "class Use { Kept x; }"),
        ],
        |files| {
            let path = files[1].full_path;
            let before = METHOD.execute_graph(files, &catalog());
            assert_eq!(before.outcome, Outcome::Passed);
            fs::remove_file(path).unwrap();
            let read = METHOD.execute_graph_with(files, acquire);
            assert_eq!(calls.get(), 0);
            assert!(
                matches!(read.outcome,Outcome::Failed{kind: FailureKind::InvalidOperation,ref message} if message.contains(USE))
            );
            fs::write(path, "class Use { Kept x; }").unwrap();
            let bad = METHOD.execute_graph_with(files, acquire);
            assert_eq!(calls.get(), 1);
            assert_eq!(
                bad.outcome,
                Outcome::Error {
                    message: "bad catalog".into()
                }
            );
            assert!(bad.census.is_empty());
            for text in ["class Use {}", "class Use { Kept x; }"] {
                fs::write(path, text).unwrap();
                let direct = METHOD.execute_graph(files, &catalog());
                let lazy = METHOD.execute_graph_with(files, || Ok(catalog()));
                assert_eq!(lazy.outcome, direct.outcome);
                assert_eq!(lazy.census, direct.census);
                assert_eq!(lazy.test_id, METHOD.test_id);
                assert_eq!(lazy.outcome == Outcome::Passed, text.contains("Kept"));
            }
        },
    );
}

#[test]
fn resolve_parents_before_following_aliases_when_reading_selected_sources() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("host");
    let other = temp.path().join("other");
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(other.join("sub")).unwrap();
    std::os::unix::fs::symlink(other.join("sub"), root.join("via")).unwrap();
    fs::write(root.join("owner"), "public class Kept {}").unwrap();
    for (host, alternate, passed) in [
        ("class D {}", "class D { Kept f; }", false),
        ("class D { Kept f; }", "class D {}", true),
    ] {
        fs::write(root.join("input"), host).unwrap();
        fs::write(other.join("input"), alternate).unwrap();
        for path in ["via/../input", "absent/../input", "input"] {
            let files = [
                File {
                    relative_path: PROD,
                    full_path: &root.join("owner"),
                },
                File {
                    relative_path: USE,
                    full_path: &root.join(path),
                },
            ];
            let result = METHOD.execute_graph(&files, &catalog());
            if passed {
                assert_eq!(result.outcome, Outcome::Passed, "{path}");
            } else {
                assert!(
                    matches!(
                        result.outcome,
                        Outcome::Failed {
                            kind: FailureKind::Assertion,
                            ..
                        }
                    ),
                    "{path}: {result:?}"
                );
            }
        }
    }
}

fn decision(rows: &[(&str, &str)]) -> Outcome {
    with_files(rows, |files| {
        METHOD.decide_graph_with(files, || Ok(catalog()))
    })
}

#[test]
fn assertion_can_finish_with_positive_evidence_while_the_full_list_is_unknown() {
    let owner = (PROD, "public class Kept {}");
    let use_site = (USE, "class D { Kept k; }");
    let unknown = (
        "Blueprint/Else.cs",
        "class Other { void Run() { Unknown(); } }",
    );
    let test = ("tools/tests/Test.cs", use_site.1);
    for rows in [[owner, unknown, use_site], [use_site, owner, unknown]] {
        let strict = graph(&rows);
        assert!(matches!(strict.outcome, Outcome::Error { .. }));
        assert!(strict.census.is_empty());
        assert_eq!(decision(&rows), Outcome::Passed);
    }
    for rows in [
        vec![owner, unknown],
        vec![test, owner, unknown],
        vec![unknown, owner, (USE, "class D<Kept> { Kept k; }")],
        vec![
            unknown,
            owner,
            use_site,
            ("tools/StrataLint.Engine/After.cs", "class After {}"),
        ],
    ] {
        let result = decision(&rows);
        assert!(
            matches!(result, Outcome::Error { .. }),
            "{rows:?} {result:?}"
        );
    }
    for rows in [vec![owner], vec![test, owner]] {
        let result = decision(&rows);
        assert_eq!(result, graph(&rows).outcome);
        assert!(matches!(
            result,
            Outcome::Failed {
                kind: FailureKind::Assertion,
                ..
            }
        ));
    }
    assert_eq!(decision(&[test, owner, use_site, unknown]), Outcome::Passed);
}

#[test]
fn allowance_and_runtime_only_discharge_their_own_declarations() {
    let allowed = (
        PROD,
        "namespace StrataLint.Scribe { public class QuestPdfWriter {} }",
    );
    let runtime = (
        "tools/StrataLint.Cli/P.cs",
        "class P { public static void Main() {} }",
    );
    let unknown = (USE, "class D { int M() => Unknown(); }");
    let other = ("tools/StrataLint.Scribe/Q.cs", "class QuestPdfWriter {}");
    assert_eq!(decision(&[runtime, allowed, unknown]), Outcome::Passed);
    assert!(matches!(
        decision(&[other, runtime, allowed, unknown]),
        Outcome::Error { .. }
    ));
    let result = decision(&[other, runtime, allowed]);
    assert_eq!(result, graph(&[other, runtime, allowed]).outcome);
    assert!(
        matches!(result, Outcome::Failed {kind: FailureKind::Assertion, message}
        if message.contains("allowlisted:") && message.contains(other.0))
    );
    let private = (runtime.0, "class P { private static void Main() {} }");
    assert!(matches!(
        decision(&[private, allowed, unknown]),
        Outcome::Error { .. }
    ));
}

#[test]
fn covered_types_cannot_hide_invalid_structure_or_missing_inputs() {
    let owner = (PROD, "public class Kept {}");
    let positive = (USE, "class D { Kept f; }");
    for unexpected in [
        "class Broken {",
        "class C {} using Absent.Name;",
        "#if false\nclass Bad {}\n#endif",
        "using static Missing.Lib; class App {}",
    ] {
        let failure = decision(&[owner, positive, ("Blueprint/Other.cs", unexpected)]);
        assert!(
            matches!(failure, Outcome::Error { .. }),
            "{unexpected}: {failure:?}"
        );
    }
    with_files(&[owner, positive], |files| {
        let issue = || Err::<Catalog, _>("invalid reference pin".to_owned());
        assert_eq!(
            METHOD.decide_graph_with(files, issue),
            Outcome::Error {
                message: "invalid reference pin".into()
            }
        );
        fs::remove_file(files[0].full_path).unwrap();
        let failure = METHOD.decide_graph_with::<Catalog>(files, || panic!("acquired before read"));
        assert!(matches!(
            failure,
            Outcome::Failed {
                kind: FailureKind::InvalidOperation,
                ..
            }
        ));
        fs::write(files[0].full_path, owner.1).unwrap();
        assert_eq!(
            METHOD.decide_graph_with(files, || Ok(catalog())),
            Outcome::Passed
        );
    });
}

#[test]
fn record_structs_are_candidates_in_both_queries() {
    let owner = (PROD, "public readonly record struct Ticket(int Key);");
    let used = [owner, (USE, "class C { Ticket f; }")];
    assert_eq!(decision(&used), Outcome::Passed);
    assert_eq!(graph(&used).outcome, Outcome::Passed);
    assert!(matches!(decision(&[owner]), Outcome::Failed {
        kind: FailureKind::Assertion, message
    } if message.contains("Ticket")));
}

#[test]
fn a_conditional_reference_cannot_complete_the_production_set() {
    let owner = (
        PROD,
        "class Host { private class Detail {} void M() {\n#if false\nDetail x;\n#endif\n} }",
    );
    let caller = (USE, "class Use { private Host Read()=>null; }");
    assert!(matches!(decision(&[owner, caller]), Outcome::Error { .. }));
}

#[test]
fn extension_group_credits_only_external_non_test_calls() {
    let receiver = ("R.cs", "class R {}");
    let group = (
        PROD,
        "static class E { extension(R) { public static int F() => 1; } }",
    );
    let caller = (USE, "class C { static int Run() => R.F(); }");
    let observed = decision(&[receiver, group, caller]);
    assert_eq!(observed, Outcome::Passed);
    let inside = (
        PROD,
        "static class E { extension(R) { public static int F() => 1; }
        class C { static int Run() => R.F(); } }",
    );
    for rows in [
        vec![receiver, inside],
        vec![receiver, group, ("tools/tests/Use.cs", caller.1)],
        vec![
            ("R.cs", "class R { public static int F() => 1; }"),
            group,
            caller,
        ],
    ] {
        assert_ne!(decision(&rows), Outcome::Passed, "{rows:?}");
    }
    assert_eq!(decision(&[receiver, group, caller]), Outcome::Passed);
}

#[test]
fn a_string_extension_needs_a_proven_overload_and_the_original_receiver() {
    use architecture_source_graph::binding::{CensusReferences, ExtensionFacts};
    struct RefSet(Catalog, bool);
    impl CensusReferences for RefSet {
        fn public_types(&self) -> &[String] {
            &self.0.public
        }
        fn occupied_roots(&self) -> &std::collections::BTreeSet<String> {
            &self.0.roots
        }
        fn extension_facts(&self) -> Option<ExtensionFacts> {
            self.1.then_some(ExtensionFacts {
                string_comparison_ordinal: true,
                string_starts_with: true,
                ..ExtensionFacts::default()
            })
        }
    }
    let owner = (PROD, "namespace N; static class E {
        public static bool StartsWith(this string s, IEnumerable<string> xs, StringComparison c) => false;
    }");
    let check = |arg: &str, verified: bool| {
        let caller = format!(
            "namespace N; class C {{ bool Use(string x) => x.StartsWith({arg}, StringComparison.Ordinal); }}"
        );
        let mut refs = catalog();
        refs.public.extend(
            [
                "System.StringComparison",
                "System.Boolean",
                "System.Collections.Generic.IEnumerable`1",
            ]
            .map(String::from),
        );
        with_files(&[owner, (USE, &caller)], |files| {
            METHOD.decide_graph_with(files, || Ok(RefSet(refs, verified)))
        })
    };
    let array = r#"new[] {"a","b"}"#;
    assert_eq!(check(array, true), Outcome::Passed);
    assert_ne!(check(array, false), Outcome::Passed);
    assert_ne!(check(r#""a""#, true), Outcome::Passed);
    assert_eq!(check(array, true), Outcome::Passed);
}
