use architecture_source_graph::{
    Source,
    binding::{declarations, entry_sites},
};

const REFS: &[&str] = &["System.String", "System.Void", "System.Int32"];

fn file<'a>(relative_path: &'a str, text: &'a str) -> Source<'a> {
    Source {
        relative_path,
        text,
    }
}

#[test]
fn a_file_alias_does_not_block_entries_or_hide_other_imports() {
    let owner = file(
        "alias.cs",
        "global using ReviewAlias=ReviewScope.OnlyHere;
         namespace ReviewScope { file class OnlyHere {} }",
    );
    let main = file("cli.cs", "class P { static void Main(string[] args) {} }");
    let original = entry_sites(&[main], "", REFS).unwrap();
    for files in [[owner, main], [main, owner]] {
        assert_eq!(entry_sites(&files, "", REFS).unwrap(), original);
        let d = declarations(&files, "", REFS).unwrap();
        assert_eq!(d.imports[0].alias.as_deref(), Some("ReviewAlias"));
        assert_eq!(d.mains[0].site, original.mains[0].site);
    }
    let other = file(
        "other.cs",
        "using V; namespace V { class ReviewAlias {} }
         class Other { static int Main(ReviewAlias a) => 0; }",
    );
    let sites = entry_sites(&[owner, other], "", REFS).unwrap();
    assert_eq!(sites.mains[0].display, "Other.Main(V.ReviewAlias)");
    let second = file(
        "second.cs",
        "global using W; namespace W { class ReviewAlias {} }",
    );
    let ambiguous = entry_sites(&[owner, other, second], "", REFS).unwrap_err();
    assert!(
        ambiguous
            .to_string()
            .contains("ambiguous imported type ReviewAlias")
    );
    let same = file(
        "alias.cs",
        "global using X=N.Local;
        namespace N { file class Local {} }
        namespace Nested { using Y=X; file class P { static void Main(Y y) {} } }",
    );
    assert_eq!(
        entry_sites(&[same], "", REFS).unwrap().mains[0].display,
        "Nested.P.Main(N.Local)"
    );
    let missing = file(
        "missing.cs",
        "file class Q { static void Main(ReviewAlias a) {} }",
    );
    for files in [[owner, missing], [missing, owner]] {
        let err = entry_sites(&files, "", REFS).unwrap_err();
        assert_eq!(err, declarations(&files, "", REFS).unwrap_err());
        assert_eq!(err.0.len(), 1);
        assert_eq!(err.0[0].site.path, "missing.cs");
        assert!(err.0[0].detail.contains("unresolved name ReviewAlias"));
    }
    assert_eq!(entry_sites(&[owner, main], "", REFS).unwrap(), original);
}

#[test]
fn global_aliases_do_not_enable_invalid_imports_or_qualified_names() {
    let a = file(
        "a.cs",
        "global using X=N.Local; namespace N { file class Local {} }",
    );
    for (text, reason) in [
        (
            "global using static Box<N.Local>; class Box<T> {}",
            "unresolved name N.Local",
        ),
        (
            "global using static Local; file class Local {}",
            "file-local type in global import",
        ),
        (
            "global using X=Local[]; file class Local {}",
            "unsupported array alias",
        ),
        (
            "global using X=Local.Bad; file class Local { private class Bad {} }",
            "restricted nested type",
        ),
        (
            "file class Q { static void Main(global::N.Local a) {} }",
            "unresolved name N.Local",
        ),
        (
            "file class Q { static void Main(X::Item a) {} }",
            "unknown alias X",
        ),
    ] {
        let files = [a, file("b.cs", text)];
        let err = entry_sites(&files, "", REFS).unwrap_err();
        assert_eq!(err, declarations(&files, "", REFS).unwrap_err());
        assert_eq!(err.0[0].site.path, "b.cs");
        assert!(err.to_string().contains(reason), "{err}");
    }
}

#[test]
fn alias_visibility_preserves_conflicts_and_dependency_diagnostics() {
    let a = file("a.cs", "global using X=Local; file class Local {}");
    let b = file("b.cs", "global using X=Local; file class Local {}");
    for files in [[a, b], [b, a]] {
        let errors = entry_sites(&files, "", REFS).unwrap_err();
        assert_eq!(errors.0[0].site.path, files[1].relative_path);
        assert_eq!(errors.0[0].detail, "conflicting alias X");
    }
    let collision = file("c.cs", "class X {} class P { static int Main(X a)=>0; }");
    let err = entry_sites(&[a, collision], "", REFS).unwrap_err();
    assert!(err.to_string().contains("alias conflicts with X"));
    let owner = file(
        "owner.cs",
        "global using X=Box<N.Local>; class Box<T> {}
        namespace N { using Earlier; file class Local {} }",
    );
    let caller = file(
        "caller.cs",
        "file class P { static void Main(X x, Bad b) {} }",
    );
    let errors = entry_sites(&[owner, caller], "", REFS).unwrap_err();
    assert_eq!(
        errors,
        declarations(&[owner, caller], "", REFS).unwrap_err()
    );
    assert_eq!(errors.0.len(), 2);
    assert!(errors.0[0].detail.contains("Earlier"));
    assert!(errors.0[1].detail.contains("Bad"));
    assert!(entry_sites(&[owner], "", REFS).unwrap().mains.is_empty());
}

#[test]
fn a_local_import_is_scoped_to_its_declaration_region() {
    let entry = file(
        "same.cs",
        r#"
namespace N { using Absent; class Library {} }
namespace N { class P { static void Main(string[] a) {} } }
"#,
    );
    let strict = declarations(&[entry], "", REFS).unwrap_err();
    assert_eq!(strict.0.len(), 1);
    let d = entry_sites(&[entry], "", REFS).unwrap();
    assert_eq!(d.mains[0].display, "N.P.Main(string[])");
    let related = entry.text.replace(
        "class Library {}",
        "class Library { static void Main() {} }",
    );
    assert_eq!(
        entry_sites(&[file("same.cs", &related)], "", REFS).unwrap_err(),
        strict
    );
    assert_eq!(entry_sites(&[entry], "", REFS).unwrap(), d);
}

#[test]
fn global_imports_and_index_failures_apply_even_without_a_main() {
    let unrelated = file("library.cs", "using Missing; class Lib {}");
    let d = entry_sites(&[unrelated], "", REFS).unwrap();
    assert!(d.mains.is_empty() && d.globals.is_empty());
    for text in [
        "global using Missing;",
        "global using static Missing;",
        "global using A = Missing;",
        "class Broken {",
        "struct Lib {}",
    ] {
        let sources = [unrelated, file("other.cs", text)];
        let e = entry_sites(&sources, "", REFS).unwrap_err();
        assert!(e.0.iter().any(|d| d.site.path == "other.cs"), "{text}");
    }
    assert!(entry_sites(&[unrelated], "global using Missing;", REFS).is_err());
    assert!(entry_sites(&[unrelated, unrelated], "", REFS).is_err());
    assert!(entry_sites(&[], "", &["X", "X"]).is_err());
}

#[test]
fn identical_entry_bytes_observe_all_declarations_and_global_aliases() {
    let p = file(
        "program",
        "namespace N; class P { static int Main(System.String[] a, Arg b)=>0; }",
    );
    let other = file(
        "alias",
        "global using Arg=global::System.String; using NoSuch; class L {}",
    );
    let shadow = file(
        "library",
        "namespace N { public class System { public class String {} } }",
    );
    let missing = file("library", "namespace N { public class System {} }");
    let normal = entry_sites(&[p, other], "", REFS).unwrap();
    assert_eq!(normal.mains[0].display, "N.P.Main(string[], string)");
    for files in [[p, other, shadow], [shadow, other, p]] {
        let d = entry_sites(&files, "", REFS).unwrap();
        assert_eq!(d.mains[0].display, "N.P.Main(N.System.String[], string)");
    }
    assert!(
        entry_sites(&[p, other, missing], "", REFS)
            .unwrap_err()
            .to_string()
            .contains("N.System.String")
    );
}

#[test]
fn containing_scopes_and_partial_parts_retain_their_own_imports() {
    let p = file(
        "p",
        "namespace N { partial class Outer { public class P { static void Main(){} } } }",
    );
    let q = file(
        "q",
        "using First; namespace N { using Second; partial class Outer {} }",
    );
    let other = file("other", "using Third; namespace N { class Another {} }");
    let expected = declarations(&[p, q], "", REFS).unwrap_err();
    assert_eq!(expected.0.len(), 2);
    assert_eq!(entry_sites(&[p, other, q], "", REFS).unwrap_err(), expected);
    let alias = file(
        "alias",
        "using Text=System.String; namespace App { using A=Text; class C {static void Main(A x){}} }",
    );
    let d = entry_sites(&[alias, other], "", REFS).unwrap();
    assert_eq!(d.mains[0].display, "App.C.Main(string)");
}

#[test]
fn a_partial_base_uses_its_declaring_scope_and_nearest_inherited_type() {
    let p = file(
        "p",
        "namespace N; partial class P { static void Main(String[] a){} }",
    );
    let q = file(
        "q",
        "using Parent=Types.B; namespace N; partial class P : Parent {}",
    );
    let bases = file(
        "b",
        "namespace Types { public class A { public class String {} } public class B : A {} }",
    );
    let implicit = "global using System;";
    for files in [[p, q, bases], [bases, p, q]] {
        let d = entry_sites(&files, implicit, REFS).unwrap();
        assert_eq!(d.mains[0].display, "N.P.Main(Types.A.String[])");
        assert!(declarations(&files, implicit, REFS).is_err());
    }
    let closer = bases
        .text
        .replace("B : A {}", "B : A { public new class String {} }");
    let d = entry_sites(&[p, q, file("b", &closer)], implicit, REFS).unwrap();
    assert_eq!(d.mains[0].display, "N.P.Main(Types.B.String[])");
    let interface = file(
        "b",
        "namespace Types { public interface B { public class String {} } }",
    );
    let d = entry_sites(&[p, q, interface], implicit, REFS).unwrap();
    assert_eq!(d.mains[0].display, "N.P.Main(string[])");
}

#[test]
fn missing_cyclic_and_uncertain_base_edges_never_default_to_framework_lookup() {
    let p = file(
        "p",
        "partial class P : A { static void Main(String[] a){} }",
    );
    for text in [
        "class A : Unknown {}",
        "class A : B {} class B : P {}",
        "class A : A {}",
        "class A {} partial class P : B {} class B {}",
        "class A { private class String {} }",
        "class A : B<int> {} class B<T> { public class String {} }",
        "using Bad; class A {}",
    ] {
        let e = entry_sites(&[p, file("types", text)], "global using System;", REFS);
        assert!(e.is_err(), "{text}: {e:?}");
    }
}

#[test]
fn constructed_signature_dependencies_reach_other_files_and_parts() {
    let p = file(
        "p",
        "using Alias=N.Box<Value>; class P { static Result Main(Alias.Elem[] a)=>null; }",
    );
    let sources = [
        p,
        file(
            "box",
            "using BadBox; namespace N { public class Box<T> { public class Elem {} } }",
        ),
        file("value", "public partial class Value {}"),
        file("part", "using BadPart; public partial class Value {}"),
        file("result", "using BadReturn; public class Result {}"),
        file("other", "using Unrelated; class Other {}"),
    ];
    let e = entry_sites(&sources, "", REFS).unwrap_err();
    let paths: Vec<_> = e.0.iter().map(|d| d.site.path).collect();
    assert_eq!(paths, ["box", "part", "result"]);
    let other = file("p", "class P { static void Main() {} }");
    assert_eq!(
        entry_sites(
            &[other, sources[1], sources[2], sources[3], sources[4]],
            "",
            REFS
        )
        .unwrap()
        .mains
        .len(),
        1
    );
}

#[test]
fn extensions_only_require_receivers_for_selected_static_mains() {
    let ext = file(
        "ext",
        r#"static class E {
        extension(Unknown r) { public int Main(Missing m)=>0; }
        extension(Unknown r) { public static int Work()=>0; }
        extension(R) { public static void Main(int x){} }
        static void Main() {}
    }"#,
    );
    let r = file("r", "public class R {}");
    let d = entry_sites(&[ext, r], "", REFS).unwrap();
    assert_eq!(d.mains.len(), 2);
    assert_eq!(d.mains[0].display, "E.extension(R).Main(int)");
    assert_eq!(d.mains[1].display, "E.Main()");
    let e = entry_sites(&[ext, file("r", "using Bad; class R {}")], "", REFS).unwrap_err();
    assert_eq!(e.0.len(), 1);
    assert_eq!(e.0[0].site.path, "r");
    assert!(
        entry_sites(&[ext], "", REFS)
            .unwrap_err()
            .to_string()
            .contains("unresolved name R")
    );
}

#[test]
fn statement_offsets_and_static_selection_do_not_depend_on_a_text_search() {
    let f = file(
        "entry",
        r#"// é
Print();
void Main() {}
Print();
class P {
    static int Ma\u200Cin(string[] args) => 0;
    static void @Main() {}
    public
#if false
    static
#endif
    void Main(Missing m) {}
    static void I.Main() {}
}"#,
    );
    let d = entry_sites(&[f], "", REFS).unwrap();
    assert_eq!(d.mains.len(), 2);
    assert!(
        d.mains
            .iter()
            .all(|m| m.is_static && m.name == "Main" && m.site.path == "entry")
    );
    assert_eq!(d.mains[0].site.byte, f.text.find("static int").unwrap());
    assert_eq!(
        d.globals.iter().map(|g| g.byte).collect::<Vec<_>>(),
        [
            f.text.find("Print").unwrap(),
            f.text.find("void").unwrap(),
            f.text.rfind("Print").unwrap()
        ]
    );
    let active = f.text.replace("#if false", "#if true");
    let files = [file("entry", &active)];
    assert_eq!(
        entry_sites(&files, "", REFS).unwrap_err(),
        declarations(&files, "", REFS).unwrap_err()
    );
}

#[test]
fn failures_on_the_method_and_its_import_chain_keep_the_original_diagnostics() {
    for sources in [
        [
            file(
                "p",
                "using Missing; class P { static void Main(Unknown x) {} }",
            ),
            file("q", "class Q { static void Main(Other y) {} }"),
        ],
        [
            file("p", "partial class P { static void Main(string[] args){} }"),
            file("q", "using B = Missing; partial class P : B {}"),
        ],
        [
            file("p", "using X; using Y; class P { static void Main(D x){} }"),
            file("q", "namespace X { class D {} } namespace Y { class D {} }"),
        ],
    ] {
        let original = declarations(&sources, "", REFS).unwrap_err();
        assert_eq!(entry_sites(&sources, "", REFS).unwrap_err(), original);
    }
}

#[test]
fn relevant_and_unrelated_alias_errors_follow_lexical_ownership() {
    let f = file(
        "p",
        "namespace N { using A = int[]; class D {} } namespace N { class P { static void Main(){} } }",
    );
    let d = entry_sites(&[f], "", REFS).unwrap();
    assert_eq!(d.mains.len(), 1);
    let strict = declarations(&[f], "", REFS).unwrap_err();
    let used = f
        .text
        .replace("class D {}", "class D { static void Main(){} }");
    assert_eq!(
        entry_sites(&[file("p", &used)], "", REFS).unwrap_err(),
        strict
    );
    let global = file("other", "global using A = int[];");
    assert!(entry_sites(&[f, global], "", REFS).is_err());
}

#[test]
fn a_bad_parameter_does_not_mask_other_signature_dependencies() {
    let p = file("p", "class P { static void Main(Missing a, Value b) {} }");
    let v = file("v", "using MissingDependency; class Value {}");
    let d = entry_sites(&[p, v], "", REFS).unwrap_err();
    assert_eq!(d, declarations(&[p, v], "", REFS).unwrap_err());
    assert_eq!(d.0.len(), 2);
    assert_eq!(d.0[1].detail, "unresolved name MissingDependency");
}

#[test]
fn unused_local_imports_cannot_hide_ambiguous_or_escaped_entry_names() {
    let bad = file("other", "using NoSuch; class Other {}");
    let types = file(
        "t",
        "namespace Example.System { public class String {} } public class Box<T>{public class Elem {}}",
    );
    let entry = file(
        "p",
        "using @global = Example; class P { static void Main(@global::System.String[] a){} }",
    );
    let d = entry_sites(&[bad, entry, types], "", REFS).unwrap();
    assert_eq!(d.mains[0].display, "P.Main(Example.System.String[])");
    let ambiguous = file(
        "p",
        "using static Box<int>; using static Box<string>; class P {static void Main(Elem a){} }",
    );
    let e = entry_sites(&[types, ambiguous, bad], "", REFS).unwrap_err();
    assert_eq!(e, declarations(&[types, ambiguous], "", REFS).unwrap_err());
    assert_eq!(e.0[0].detail, "ambiguous imported type Elem");
}

#[test]
fn traditional_extension_receiver_keeps_its_site_and_parameter_type() {
    let text =
        "namespace N; public static class P { public static int Main(this string[] args)=>0; }";
    let f = file("p", text);
    let normal = text.replace("this ", "");
    assert_eq!(
        entry_sites(&[f], "", REFS).unwrap(),
        entry_sites(&[file("p", &normal)], "", REFS).unwrap()
    );
    assert_eq!(
        entry_sites(&[f], "", REFS).unwrap().mains[0].display,
        "N.P.Main(string[])"
    );
    assert_eq!(
        declarations(&[f], "", REFS).unwrap_err().0[0].detail,
        "unsupported Main parameter modifier"
    );
    for bad in [
        "int x, this string[] args",
        "this this string[] args",
        "this out int x",
        "this Unknown[] args",
    ] {
        let changed = text.replace("this string[] args", bad);
        assert!(
            entry_sites(&[file("p", &changed)], "", REFS).is_err(),
            "{changed}"
        );
    }
    let sibling = file("t", "using Unknown; class R {}");
    let dependent = text.replace("this string[] args", "this R x");
    let e = entry_sites(&[file("p", &dependent), sibling], "", REFS).unwrap_err();
    assert_eq!(e.0[0].site.path, "t");
}

#[test]
fn passing_modes_are_part_of_entry_displays() {
    let f = file(
        "p",
        r#"namespace N; static class E {
        static void Main(this ref int x) {}
        static void Main(scoped ref int x) {}
        extension(ref int x) { public static void Main() {} }
        extension(in int x) { public static void Main(string s) {} }
    }"#,
    );
    let d = entry_sites(&[f], "", REFS).unwrap();
    assert_eq!(
        d.mains
            .iter()
            .map(|m| m.display.as_str())
            .collect::<Vec<_>>(),
        [
            "N.E.Main(ref int)",
            "N.E.Main(scoped ref int)",
            "N.E.extension(ref int).Main()",
            "N.E.extension(in int).Main(string)"
        ]
    );
    let strict = file(
        "q",
        "static class E {extension(ref int x) { public static void Main() {} }}",
    );
    assert_eq!(
        declarations(&[strict], "", REFS).unwrap().mains[0].display,
        "E.extension(int).Main()"
    );
}

#[test]
fn nested_access_uses_every_part_before_global_and_local_lookup() {
    let p = file(
        "p",
        "namespace N; public sealed class P : Outer.I { public static int Main(string[] a)=>0; }",
    );
    let a = file(
        "a",
        "namespace N; public partial class Outer { public partial interface I {} }",
    );
    let b = file(
        "b",
        "namespace N; public partial class Outer { partial interface I {} }",
    );
    let g = file("g", "global using Alias=N.Outer.I;");
    let q = file(
        "q",
        "namespace N; class P : Alias { static void Main(Alias a){} }",
    );
    for parts in [[a, b], [b, a]] {
        let files = [p, parts[0], parts[1]];
        let d = entry_sites(&files, "", REFS).unwrap();
        assert_eq!(d.mains[0].display, "N.P.Main(string[])");
        let aliased = [g, parts[0], q, parts[1]];
        assert_eq!(
            entry_sites(&aliased, "", REFS).unwrap().mains[0].display,
            "N.P.Main(N.Outer.I)"
        );
        assert!(declarations(&aliased, "", REFS).is_err());
    }
    let local = file(
        "local",
        "namespace N; using X=Outer.I; class P:X { static void Main(X a){} }",
    );
    assert_eq!(
        entry_sites(&[local, b, a], "", REFS).unwrap().mains[0].display,
        "N.P.Main(N.Outer.I)"
    );
}

#[test]
fn inaccessible_and_inconsistent_nested_access_still_fail_in_either_order() {
    let p = file("p", "class P : Outer.I { static void Main(){} }");
    for (first, second, visible) in [
        ("", "", false),
        ("private", "", false),
        ("private", "public", false),
        ("public", "internal", false),
        ("protected", "", false),
        ("internal", "", true),
        ("public", "public", true),
    ] {
        let part =
            |access: &str| format!("partial class Outer {{ {access} partial interface I {{}} }}");
        let a = part(first);
        let b = part(second);
        let f = file("a", &a);
        let g = file("b", &b);
        for inputs in [[p, f, g], [g, f, p]] {
            let result = entry_sites(&inputs, "", REFS);
            assert_eq!(result.is_ok(), visible, "{inputs:?}: {result:?}");
            if let Err(d) = result {
                assert_eq!(d.0[0].detail, "restricted nested type Outer.I");
            }
        }
    }
    let interface = file("i", "interface Outer { interface I {} }");
    assert!(entry_sites(&[p, interface], "", REFS).is_ok());
}

#[test]
fn failed_constructions_keep_resolved_siblings_and_definition_scopes() {
    let first = file("a", "using Earlier;class R{}");
    let definition = file("b", "using InBox;class Box<T,U>{}");
    let unrelated = file("c", "using Other;class C{}");
    for ty in [
        "Box<R,Bad>",
        "Box<Bad,R>",
        "Box<int,Box<R[],Bad>>",
        "Box<Box<Bad,R>,int>",
    ] {
        let text = format!("class P {{ static int Main({ty} a)=>1; }}");
        let f = file("d", &text);
        let e = entry_sites(&[first, definition, unrelated, f], "", REFS).unwrap_err();
        let details =
            e.0.iter()
                .map(|d| (d.site.path, d.detail.as_str()))
                .collect::<Vec<_>>();
        assert_eq!(
            details,
            [
                ("a", "unresolved name Earlier"),
                ("b", "unresolved name InBox"),
                ("d", "unresolved name Bad")
            ]
        );
        assert_eq!(
            entry_sites(&[first, definition, f], "", REFS).unwrap_err(),
            declarations(&[first, definition, f], "", REFS).unwrap_err()
        );
    }
}

#[test]
fn receiver_position_is_independent_of_passing_mode_order() {
    for (mode, display) in [
        ("this ref", "ref"),
        ("ref this", "ref"),
        ("in this", "in"),
        ("this in", "in"),
        ("this ref readonly", "ref readonly"),
        ("ref readonly this", "ref readonly"),
        ("this scoped ref readonly", "scoped ref readonly"),
    ] {
        let text = format!(
            "namespace N; static class P {{ public static int Main(string[] x)=>0; public static int Main({mode} int x)=>0; }}"
        );
        let f = file("p", &text);
        let d = entry_sites(&[f], "", REFS).unwrap();
        assert_eq!(d.mains.len(), 2);
        assert_eq!(d.mains[0].display, "N.P.Main(string[])");
        assert_eq!(d.mains[1].display, format!("N.P.Main({display} int)"));
        assert_eq!(d.mains[1].site.byte, text.rfind("public static").unwrap());
        assert_eq!(
            declarations(&[f], "", REFS).unwrap_err().0[0].detail,
            "unsupported Main parameter modifier"
        );
    }
    for args in [
        "int a, ref this int b",
        "this ref this int a",
        "out this int a",
        "ref this ref int a",
    ] {
        let text = format!("static class E {{ static void Main({args}) {{}} }}");
        assert!(
            entry_sites(&[file("p", &text)], "", REFS).is_err(),
            "{args}"
        );
    }
}

#[test]
fn partial_access_compares_complete_modifier_sets_in_both_orders() {
    let entry = file(
        "p",
        "internal class P : Outer.I { public static int Main(string[] args)=>0; }",
    );
    let part = |access: &str| {
        format!("internal partial class Outer {{ {access} partial interface I {{}} }}")
    };
    for (left, right, visible) in [
        ("internal", "protected internal", false),
        ("internal", "internal protected", false),
        ("internal protected", "public", false),
        ("protected internal", "private protected", false),
        ("protected internal", "protected internal", true),
        ("protected internal", "internal protected", true),
        ("internal protected", "", true),
        ("internal", "internal", true),
    ] {
        let first = part(left);
        let second = part(right);
        let a = file("a", &first);
        let b = file("b", &second);
        for files in [[a, entry, b], [b, entry, a]] {
            let result = entry_sites(&files, "", REFS);
            assert_eq!(result.is_ok(), visible, "{left} / {right}: {result:?}");
            if let Err(e) = result {
                assert_eq!(e.0[0].detail, "restricted nested type Outer.I");
                assert_eq!(e.0[0].site.path, "p");
            }
        }
    }
}

#[test]
fn alias_failures_keep_resolved_dependencies_for_activated_imports_only() {
    let dep = file("earlier", "using Earlier;class R{}");
    let def = file("box", "class Box<T,U>{}");
    let unrelated = file("unrelated", "using Y=Box<R,Absent>;class Unused{}");
    let entry = file("entry", "class P{static int Main(X a)=>0;}");
    for ty in ["Box<R,Bad>", "Box<Bad,R>", "Box<Box<R[],Bad>,int>"] {
        let local = format!("using X={ty};{}", entry.text);
        let global = format!("global using X={ty};");
        let files = [dep, def, file("entry", &local)];
        let expected = declarations(&files, "", REFS).unwrap_err();
        assert_eq!(expected.0.len(), 3);
        assert_eq!(expected.0[0].detail, "unresolved name Earlier");
        assert_eq!(expected.0[1].detail, "unresolved name Bad");
        assert_eq!(expected.0[2].detail, "unresolved name X");
        assert_eq!(
            entry_sites(&[dep, unrelated, def, files[2]], "", REFS).unwrap_err(),
            expected
        );
        let files = [dep, def, file("alias", &global), entry];
        assert_eq!(
            entry_sites(&files, "", REFS).unwrap_err(),
            declarations(&files, "", REFS).unwrap_err()
        );
        let unused = file(
            "other",
            "using X=Box<R,int>;class C { static void Main(){} }",
        );
        assert_eq!(
            entry_sites(&[dep, def, unrelated, unused], "", REFS)
                .unwrap()
                .mains[0]
                .display,
            "C.Main()"
        );
    }
}

#[test]
fn scoped_value_parameters_preserve_the_mode_and_resolve_the_underlying_type() {
    let references = ["System.Void", "System.Int32", "System.Span`1"];
    let text = r#"namespace N; public ref struct V {}
        static class E {
            public static int Main(this scoped System.Span<int> x) => 0;
            public static int Main(scoped /* trivia */ V x) => 0;
            public static int Main(this scoped ref V x) => 0;
            public static int Main(int n, scoped V x) => 0;
            extension(scoped V x) {public static int Main() => 0;}
        }"#;
    let f = file("m", text);
    let result = entry_sites(&[f], "", &references).unwrap();
    assert_eq!(
        result
            .mains
            .iter()
            .map(|m| m.display.as_str())
            .collect::<Vec<_>>(),
        [
            "N.E.Main(scoped System.Span<int>)",
            "N.E.Main(scoped N.V)",
            "N.E.Main(scoped ref N.V)",
            "N.E.Main(int, scoped N.V)",
            "N.E.extension(scoped N.V).Main()",
        ]
    );
    assert_eq!(
        result.mains[0].site.byte,
        text.find("public static").unwrap()
    );
    assert!(entry_sites(&[f], "", REFS).is_err());
    let strict = declarations(&[f], "", &references).unwrap_err();
    assert!(
        strict
            .0
            .iter()
            .any(|d| d.detail == "unsupported signature type scoped V")
    );
    assert!(
        strict
            .0
            .iter()
            .any(|d| d.detail == "unsupported Main parameter modifier")
    );
}

#[test]
fn scoped_value_aliases_keep_source_dependencies_and_escaped_names() {
    let a = file(
        "entry",
        r#"using Arg=N.V;
         static class E {static void Main(this scoped Arg x){} static void Main(@scoped x){} }
         class @scoped {}"#,
    );
    let value = file("value", "namespace N {public ref struct V{}}");
    let unrelated = file("other", "using Unrelated; class Other {}");
    let ok = entry_sites(&[a, value, unrelated], "", REFS).unwrap();
    assert_eq!(ok.mains[0].display, "E.Main(scoped N.V)");
    assert_eq!(ok.mains[1].display, "E.Main(scoped)");
    let v = file(
        "value",
        "using Missing; namespace N {public ref struct V{}}",
    );
    for files in [[v, unrelated, a], [a, unrelated, v]] {
        let error = entry_sites(&files, "", REFS).unwrap_err();
        assert_eq!(error.0.len(), 1);
        assert_eq!(error.0[0].site.path, "value");
        assert_eq!(error.0[0].detail, "unresolved name Missing");
    }
    assert_eq!(entry_sites(&[a, value, unrelated], "", REFS).unwrap(), ok);
}

#[test]
fn scoped_values_do_not_hide_unbound_or_conflicting_parameters() {
    for params in [
        "this scoped Missing x",
        "int n, this scoped V x",
        "this scoped scoped V x",
        "ref scoped V x",
    ] {
        let text = format!("ref struct V {{}} static class E {{static void Main({params}){{}}}}");
        let e = entry_sites(&[file("p", &text)], "", REFS).unwrap_err();
        if params.contains("Missing") {
            assert_eq!(e.0[0].detail, "unresolved name Missing");
        }
    }
    let bad = file(
        "p",
        "static class E {static void Main(this scoped Box<R,Bad> x){} }",
    );
    let r = file("r", "using Earlier; class R{} ref struct Box<T,U>{}");
    let errors = entry_sites(&[r, bad], "", REFS).unwrap_err();
    assert_eq!(
        errors
            .0
            .iter()
            .map(|e| e.detail.as_str())
            .collect::<Vec<_>>(),
        ["unresolved name Earlier", "unresolved name Bad"]
    );
}
