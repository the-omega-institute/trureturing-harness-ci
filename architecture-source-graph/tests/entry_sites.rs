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
        "class Lib {}",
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
