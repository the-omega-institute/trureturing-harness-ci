use architecture_source_graph::{
    Failure, FailureKind, Source,
    binding::{Target, declarations},
};

const REFS: &[&str] = &[
    "System.String",
    "System.Int32",
    "System.Void",
    "System.Threading.Tasks.Task`1",
];
fn file<'a>(relative_path: &'a str, text: &'a str) -> Source<'a> {
    Source {
        relative_path,
        text,
    }
}

#[test]
fn same_entry_bytes_different_sibling() {
    let entry = file(
        "Program.cs",
        "namespace StrataLint.Cli; static class Program { public static int Main(System.String[] args) => 0; }",
    );
    let shadow = file(
        "AssemblyInfo.cs",
        "namespace StrataLint.Cli { internal static class System { public sealed class String {} } }",
    );
    for (files, wanted, special) in [
        (vec![entry], "string", true),
        (vec![entry, shadow], "StrataLint.Cli.System.String", false),
        (vec![entry], "string", true),
    ] {
        let d = declarations(&files, "global using System;", REFS).unwrap();
        let m = &d.mains[0];
        assert_eq!(
            m.display,
            format!("StrataLint.Cli.Program.Main({wanted}[])")
        );
        assert_eq!(m.first_is_string_array, special);
        assert_eq!(m.site.byte, entry.text.find("public").unwrap());
        assert!(m.is_static && m.is_public && m.returns_int32);
    }
    let rooted = entry.text.replace("System.String", "global::System.String");
    let d = declarations(&[shadow, file("Program.cs", &rooted)], "", REFS).unwrap();
    assert!(d.mains[0].first_is_string_array);
}

#[test]
fn global_alias_sees_later_declarations_and_normalizes_the_target() {
    let entry = file("p.cs", "class P { static int Main(ArgText[] args) => 0; }");
    for (sibling, expected) in [
        (
            "global using ArgText = global::System.String;",
            "P.Main(string[])",
        ),
        (
            "global using ArgText = global::Example.Value; namespace Example { public class Value {} }",
            "P.Main(Example.Value[])",
        ),
    ] {
        let d = declarations(&[entry, file("q.cs", sibling)], "", REFS).unwrap();
        assert_eq!(d.mains[0].display, expected);
        assert_eq!(d.imports[0].alias.as_deref(), Some("ArgText"));
        assert!(d.imports[0].global);
    }
}

#[test]
fn blueprint_imports_reference_the_original_type_even_when_it_follows_the_use() {
    let s = file(
        "TailBounds.scribe.cs",
        r#"using static StrataLint.Scribe.DefinitionDsl;
using static StrataLint.Scribe.FormulaDsl;
using F = StrataLint.Scribe.FormulaDsl;
namespace StrataLint.Scribe.Blueprint.D5.S0.Asymptotics.Bonferroni;
internal sealed class TailBoundsDocument {}"#,
    );
    let defs = file(
        "dsl.cs",
        "namespace StrataLint.Scribe { static class DefinitionDsl {} static class FormulaDsl {} }",
    );
    let d = declarations(&[s, defs], "", &[]).unwrap();
    assert_eq!(d.imports.len(), 3);
    for (i, n) in ["DefinitionDsl", "FormulaDsl", "FormulaDsl"]
        .into_iter()
        .enumerate()
    {
        let Target::Source(id) = d.imports[i].target else {
            panic!()
        };
        assert_eq!(d.types[id as usize].name, n);
        assert_eq!(d.imports[i].is_static, i != 2);
    }
    let errors = declarations(&[s], "", &[]).unwrap_err();
    assert_eq!(errors.0.len(), 3);
    assert_eq!(errors.0[0].site.byte, 0);
}

#[test]
fn definitions_share_partial_owners_across_paths_but_separate_arity() {
    let d=declarations(&[
        file("a.cs","namespace A; partial class P { public static void Main() {} class Inner {} } class P<T> {}"),
        file("b.cs","namespace A { partial class P { public int @Main(int n) => n; } delegate void D(); }")
    ],"",REFS).unwrap();
    assert_eq!(d.types.len(), 4);
    assert_eq!(d.types[0].parts.len(), 2);
    assert_eq!(d.types[1].enclosing, Some(d.types[0].id));
    assert_eq!(d.types[1].qualified_name, "A.P.Inner");
    assert_eq!(d.types[2].qualified_name, "A.P<T>");
    assert_eq!(d.types[3].kind, "delegate_declaration");
    assert_eq!(d.mains.len(), 2);
    assert_eq!(d.mains[0].owner, d.mains[1].owner);
    assert!(d.mains[0].returns_void);
    assert!(!d.mains[1].is_static);
}

#[test]
fn extension_grouping_is_not_a_source_candidate() {
    let d=declarations(&[file("x.cs","namespace X; class R {} static class Extensions { extension(R) { public static int Value() => 1; } }")],"",&[]).unwrap();
    assert_eq!(d.types.len(), 2);
    assert_eq!(d.extensions[0].container, d.types[1].id);
    assert_eq!(d.extensions[0].receiver, Target::Source(d.types[0].id));
}

#[test]
fn namespace_alias_static_imports_and_synthetic_tree_have_distinct_scopes() {
    let f = file(
        "a.cs",
        r#"using N = Types;
using static Types.Outer;
namespace Client { class P { static Task<int> Main(N::Value x, Inner y) => null; } }
namespace Types { class Value {} static class Outer { public class Inner {} } }"#,
    );
    let d = declarations(&[f], "global using System.Threading.Tasks;", REFS).unwrap();
    assert_eq!(d.imports.len(), 2);
    assert_eq!(
        d.mains[0].display,
        "Client.P.Main(Types.Value, Types.Outer.Inner)"
    );
    assert_eq!(d.mains[0].return_name, "Task");
    assert!(
        declarations(&[f], "", REFS)
            .unwrap_err()
            .to_string()
            .contains("Task")
    );
    assert!(declarations(&[f], "class Unexpected {}", REFS).is_err());
}

#[test]
fn report_every_conflict_and_every_bad_signature_in_source_order() {
    let files = [
        file("first.cs", "class D {} class E {}"),
        file("second.cs", "using Absent; struct D {} struct E {}"),
        file(
            "third.cs",
            "class P { static Missing Main(Unknown x, Other y) => null; }",
        ),
        file("fourth.cs", "using static No.Such.Class;"),
    ];
    let errors = declarations(&files, "", &[]).unwrap_err();
    assert_eq!(errors.0.len(), 5);
    let message = errors.to_string();
    for word in [
        "Absent",
        "first.cs",
        "Missing",
        "Unknown",
        "Other",
        "fourth.cs",
    ] {
        assert!(message.contains(word), "{message}")
    }
    assert_eq!(errors.0[0].site.path, "second.cs");
    assert_eq!(errors.0[0].site.byte, 0);
    let failure = Failure::from(errors);
    assert_eq!(failure.kind, FailureKind::UnsupportedSyntax);
    assert_eq!(failure.message, message);
}

#[test]
fn imports_are_ordered_and_distinct_candidates_are_ambiguous() {
    let local = file("entry.cs", "using A; class P { static void Main(T x) {} }");
    let a = file("a.cs", "global using A; namespace A { class T {} }");
    let b = file("b.cs", "global using B; namespace B { class T {} }");
    let d = declarations(&[local, a], "", REFS).unwrap();
    assert_eq!(d.imports[0].site.path, local.relative_path);
    assert_eq!(d.mains[0].display, "P.Main(A.T)");
    let e = declarations(&[local, a, b], "", REFS).unwrap_err();
    assert!(e.to_string().contains("ambiguous imported type"));
}

#[test]
fn direct_string_element_is_independent_of_rank() {
    let f = file(
        "arrays.cs",
        "class C { static void Main(string[,] a){} static void Main(string[][] b){} }",
    );
    let d = declarations(&[f], "", REFS).unwrap();
    assert!(d.mains[0].first_is_string_array);
    assert!(!d.mains[1].first_is_string_array);
    assert_eq!(d.mains[0].display, "C.Main(string[*,*])");
}

#[test]
fn global_statements_keep_offsets_and_local_functions_are_not_methods() {
    let f = file("script.cs", "// é\nPrint();\nvoid Main() {}\nPrint();");
    let d = declarations(&[f], "", REFS).unwrap();
    assert!(d.mains.is_empty());
    let offsets: Vec<_> = d.globals.iter().map(|s| s.byte).collect();
    assert_eq!(
        offsets,
        [
            f.text.find("Print").unwrap(),
            f.text.find("void").unwrap(),
            f.text.rfind("Print").unwrap()
        ]
    );
}

#[test]
fn no_fallback_for_missing_references_shadowing_invalid_imports_or_malformed_trees() {
    for text in [
        "class P { static void Main(System.String[] a){} }",
        "class P { static void Main(string[] a){} }",
    ] {
        assert!(declarations(&[file("p", text)], "", &["System.Void"]).is_err());
    }
    for text in [
        "using X = System; using Y = X.String;",
        "using static System;",
        "using System.String;",
        "using A = System.String; using A = System.Int32;",
        "class P { class System {} static void Main(System.String[] a) {} }",
        "class P { static void Main<T>(T x) {} }",
        "class P { static void Main( }",
        "class B { public class System {} } class P : B { static void Main(System.String[] x){} }",
        "class Outer { private class Hidden {} } class P { static void Main(Outer.Hidden x){} }",
        "partial class P {} partial struct P {}",
        "partial class P<T> {} partial class P<U> {}",
        "#if A\nclass P {}\n#endif",
    ] {
        assert!(
            declarations(&[file("p", text)], "", REFS).is_err(),
            "{text}"
        );
    }
    let file = file("same.cs", "class P {}");
    assert!(declarations(&[file, file], "", REFS).is_err());
    assert!(declarations(&[file], "", &["System.String", "System.String"]).is_err());
}

#[test]
fn only_resolved_interfaces_exclude_inherited_shadowing() {
    let a = file(
        "a.cs",
        "namespace N; partial class Document { private static Formula Main()=>null; } public class Formula {}",
    );
    let b = file(
        "b.cs",
        "using Contract; namespace N; partial class Document : I {}",
    );
    let interface = file("c.cs", "namespace Contract; public interface I {}");
    let d = declarations(&[a, b, interface], "", &[]).unwrap();
    assert_eq!(d.mains[0].return_name, "Formula");
    assert_eq!(d.mains[0].owner, d.types[0].id);
    assert!(declarations(&[a, b], "", &[]).is_err());
    let base = file(
        "c.cs",
        "namespace Contract; class I { public class Formula {} }",
    );
    assert!(declarations(&[a, b, base], "", &[]).is_err());
}

#[test]
fn extension_main_has_a_distinct_grouping_and_uses_its_bound_receiver() {
    let f = file(
        "extensions.cs",
        r#"using R = System.String;
namespace N;
public static class Extensions {
    extension(R) { public static int Main(int x) => x; }
    extension(string s) { public int Main(int x) => x; }
    static void Main() {}
}"#,
    );
    let d = declarations(&[f], "", REFS).unwrap();
    assert_eq!(d.types.len(), 1);
    assert_eq!(d.mains.len(), 3);
    for (method, group) in d.mains.iter().zip(&d.extensions) {
        assert_eq!(method.owner, group.id);
        assert_ne!(method.owner, group.container);
        assert_eq!(group.container, d.types[0].id);
        assert_eq!(method.display, "N.Extensions.extension(string).Main(int)");
    }
    assert!(d.mains[0].is_static);
    assert!(!d.mains[1].is_static);
    assert_eq!(d.mains[2].owner, d.types[0].id);
    assert_eq!(d.mains[2].display, "N.Extensions.Main()");
}

#[test]
fn inactive_static_cannot_supply_an_entry() {
    for (condition, expected) in [("false", false), ("true", true)] {
        let text = format!(
            "class P {{ public\r\n#if {condition}\r\nstatic\r\n#endif\r\nint Main(string[] args)=>0; }}"
        );
        let d = declarations(&[file("source", &text)], "", REFS).unwrap();
        assert_eq!(d.mains.len(), 1);
        assert_eq!(d.mains[0].is_static, expected);
        assert!(d.mains[0].is_public);
        assert_eq!(d.mains[0].site.byte, text.find("public").unwrap());
    }
    for guard in [
        "#if UNKNOWN\nstatic\n#endif",
        "#if false\nstatic\n#else\nstatic\n#endif",
    ] {
        let text = format!("class P {{ public\n{guard}\nint Main(string[] args)=>0; }}");
        assert!(declarations(&[file("source", &text)], "", REFS).is_err());
    }
}

#[test]
fn identifier_values_preserve_unicode_and_ignore_format_characters_after_decoding() {
    for main in [r"Ma\u200Cin", r"Ma\U0000200Cin", "Ma\u{200c}in", "@Main"] {
        let text = format!(
            r"namespace N; class Program {{
            static int I.Main() => 0;
            static int {main}(string[] args) => 0;
            public int 运行() => 0;
            public int Máin() => 0;
        }}"
        );
        let d = declarations(&[file("a.cs", &text)], "", REFS).unwrap();
        assert_eq!(d.mains.len(), 1);
        assert_eq!(d.mains[0].display, "N.Program.Main(string[])");
        assert_eq!(d.mains[0].name, "Main");
    }
    let f = file(
        "a.cs",
        r"using A = N.\u540D; namespace N; class 名 {} class P {static void Main(A a){} }",
    );
    let d = declarations(&[f], "", REFS).unwrap();
    assert_eq!(d.mains[0].display, "N.P.Main(N.名)");
    for invalid in [r"\u0030Main", r"\u002EMain", r"\uD800", r"\U00110000"] {
        let text = format!("class C {{ static void {invalid}() {{}} }}");
        assert!(
            declarations(&[file("a.cs", &text)], "", REFS).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn root_qualification_requires_the_literal_global_token() {
    let other = file(
        "other.cs",
        "namespace Example.System { public class String {} }",
    );
    let alias = file("alias.cs", "global using @global = Example;");
    for (prefix, display, framework) in [
        ("global", "string", true),
        ("@global", "Example.System.String", false),
        (r"\u0067lobal", "Example.System.String", false),
    ] {
        let text = format!("class P {{ static void Main({prefix}::System.String[] a) {{}} }}");
        let entry = file("p.cs", &text);
        let d = declarations(&[entry, other, alias], "", REFS).unwrap();
        assert_eq!(d.mains[0].display, format!("P.Main({display}[])"));
        assert_eq!(d.mains[0].first_is_string_array, framework);
        let missing = declarations(&[entry, other], "", REFS);
        if framework {
            assert_eq!(missing.unwrap().mains[0].display, "P.Main(string[])");
        } else {
            assert!(
                missing
                    .unwrap_err()
                    .to_string()
                    .contains("unknown alias global")
            );
        }
    }
    let inverse = file(
        "i.cs",
        "using @global = global::System; public class String {} class P { static void Main(@global::String[] a) {} }",
    );
    let d = declarations(&[inverse], "", REFS).unwrap();
    assert!(d.mains[0].first_is_string_array);
    assert_eq!(d.mains[0].display, "P.Main(string[])");
}

const BOXES: &str = "namespace A { public class Box<T> { public class Elem {} public class Pair<U> { public class Leaf {} } } }";

#[test]
fn applications_retain_the_owner_and_every_argument() {
    let entry = file(
        "p.cs",
        r#"using X = A.Box<int>;
using Y = A.Box<string>;
using Z = A.Box<System.Int32>.Pair<string>;
class P {
    static X Main(X.Elem a, Y.Elem b, A.Box<int>.Elem c, Z.Leaf d, Y.Pair<string>.Leaf e, X.Pair<int>.Leaf f, X.Pair<string>.Leaf g) => null;
}"#,
    );
    let d = declarations(&[entry, file("box.cs", BOXES)], "", REFS).unwrap();
    let x = &d.imports[0].target;
    let y = &d.imports[1].target;
    assert_ne!(x, y);
    assert_eq!(x.original_definition(), y.original_definition());
    let m = &d.mains[0];
    assert_eq!(&m.return_type, x);
    assert_eq!(
        m.display,
        "P.Main(A.Box<int>.Elem, A.Box<string>.Elem, A.Box<int>.Elem, A.Box<int>.Pair<string>.Leaf, A.Box<string>.Pair<string>.Leaf, A.Box<int>.Pair<int>.Leaf, A.Box<int>.Pair<string>.Leaf)"
    );
    let p = &m.parameter_types;
    assert_eq!(p[0], p[2]);
    assert_eq!(p[3], p[6]);
    for (a, b) in [(0, 1), (3, 4), (3, 5)] {
        assert_ne!(p[a], p[b]);
        assert_eq!(p[a].original_definition(), p[b].original_definition());
    }
}

#[test]
fn static_imports_agree_only_on_the_complete_construction() {
    let defs = file("box.cs", BOXES);
    let one = file("one.cs", "global using static A.Box<int>;");
    let entry = file(
        "p.cs",
        "using static A.Box<System.Int32>; class P { static void Main(Elem[] a){} }",
    );
    let other = file("two.cs", "global using static A.Box<string>;");
    let d = declarations(&[entry, defs, one], "", REFS).unwrap();
    assert_eq!(d.imports[0].target, d.imports[1].target);
    assert_eq!(d.mains[0].display, "P.Main(A.Box<int>.Elem[])");
    for files in [[entry, one, other, defs], [other, one, entry, defs]] {
        let e = declarations(&files, "", REFS).unwrap_err();
        assert_eq!(e.0.len(), 1);
        assert_eq!(e.0[0].site.path, "p.cs");
        assert_eq!(e.0[0].detail, "ambiguous imported type Elem");
    }
    let duplicate = file("d.cs", "using X = A.Box<int>; using X = A.Box<int>;");
    assert!(declarations(&[duplicate, defs], "", REFS).is_err());
    let x = file("x.cs", "global using X = A.Box<int>;");
    let y = file("y.cs", "global using X = A.Box<string>;");
    assert!(
        declarations(&[x, y, defs], "", REFS)
            .unwrap_err()
            .to_string()
            .contains("conflicting alias X")
    );
}

#[test]
fn argument_identity_includes_type_parameter_owner_and_array_rank() {
    // The two source parameters both print T, but have distinct declaring types.
    let f = file(
        "p.cs",
        "class P<T> { static void Main(A.Box<T> a){} } class Q<T> { static void Main(A.Box<T> a){} }",
    );
    let d = declarations(&[f, file("b.cs", BOXES)], "", REFS).unwrap();
    let p = &d.mains[0].parameter_types[0];
    let q = &d.mains[1].parameter_types[0];
    assert_ne!(p, q);
    assert_eq!(p.original_definition(), q.original_definition());
    let mixed = file(
        "m.cs",
        "using static A.Box<int[]>; using static A.Box<int[,]>; class C { static void Main(Elem a){} }",
    );
    assert!(
        declarations(&[mixed, file("b.cs", BOXES)], "", REFS)
            .unwrap_err()
            .to_string()
            .contains("ambiguous imported type Elem")
    );
}

#[test]
fn repeated_nested_static_imports_compare_metadata_arguments_recursively() {
    let defs = file("box.cs", BOXES);
    let first = file(
        "one.cs",
        "global using static A.Box<int>.Pair<System.Threading.Tasks.Task<string>>;",
    );
    for (argument, agrees) in [("System.String", true), ("int", false)] {
        let text = format!(
            "using static A.Box<System.Int32>.Pair<System.Threading.Tasks.Task<{argument}>>; class P {{ static void Main(Leaf a){{}} }}"
        );
        let result = declarations(&[file("entry.cs", &text), first, defs], "", REFS);
        if agrees {
            let d = result.unwrap();
            assert_eq!(d.imports[0].target, d.imports[1].target);
            assert_eq!(
                d.mains[0].display,
                "P.Main(A.Box<int>.Pair<System.Threading.Tasks.Task<string>>.Leaf)"
            );
        } else {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("ambiguous imported type Leaf")
            );
        }
    }
}

#[test]
fn incomplete_applications_and_unresolved_bases_supply_no_entry() {
    for text in [
        "using X = A.Box<>;",
        "using X = A.Box<Missing>;",
        "using static A.Box<int,string>;",
        "using static A.Box<int>.Pair<Missing>;",
        "class C : Absence { static int Main(string[] a)=>0; }",
        "class C<T> { public class X {} static void Main(X a){} }",
        "class C<T> { static void Main(T.String a){} }",
        "class C<T,T> { static void Main(T a){} }",
        "class C { static void Main(A.Box a){} }",
        "class C { static void Main(A.Box<int>.Pair a){} }",
    ] {
        assert!(
            declarations(&[file("p.cs", text), file("box.cs", BOXES)], "", REFS).is_err(),
            "{text}"
        );
    }
    let f = file(
        "q.cs",
        "class Pair<T,U>{} class P{ static void Main(Pair<Absent,Unknown> x){} }",
    );
    let message = declarations(&[f], "", REFS).unwrap_err().to_string();
    assert!(message.contains("Absent") && message.contains("Unknown"));
}

#[test]
fn signature_display_preserves_reserved_names_parameter_modes_and_rank_order() {
    let f = file(
        "p.cs",
        r#"using Text = System.String;
namespace @class {
    public class @string {}
    class P { static void Main(ref string[] a, @string[] b, string[][,] c, string[,][] d){} }
    class C<Text> { static void Main(Text[] a){} }
}"#,
    );
    let d = declarations(&[f], "", REFS).unwrap();
    let m = &d.mains[0];
    assert_eq!(
        m.display,
        "@class.P.Main(ref string[], @class.@string[], string[][*,*], string[*,*][])"
    );
    assert!(m.first_is_string_array);
    assert_ne!(m.parameter_types[2], m.parameter_types[3]);
    assert!(matches!(
        m.parameter_types[2],
        Target::Array { rank: 1, .. }
    ));
    assert!(matches!(
        m.parameter_types[3],
        Target::Array { rank: 2, .. }
    ));
    assert_eq!(d.mains[1].display, "@class.C<Text>.Main(Text[])");
    assert!(!d.mains[1].first_is_string_array);
}
