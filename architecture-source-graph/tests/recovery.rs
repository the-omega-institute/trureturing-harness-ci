use architecture_source_graph::{
    Source,
    binding::{Definition, Site, StaticBinding, Target, declarations},
};

const REFS: &[&str] = &[
    "System.Void",
    "System.String",
    "System.Int32",
    "System.Int64",
];

fn file<'a>(relative_path: &'a str, text: &'a str) -> Source<'a> {
    Source {
        relative_path,
        text,
    }
}

fn names<'a>(definition: &'a Definition<'_>) -> Vec<&'a str> {
    definition.members.iter().map(|m| m.name.as_str()).collect()
}

fn site<'a>(source: Source<'a>, needle: &str) -> Site<'a> {
    Site {
        path: source.relative_path,
        byte: source.text.find(needle).unwrap(),
    }
}

#[test]
fn four_class_parts_keep_all_null_candidates_in_either_order() {
    let text = "namespace N; internal static class D { internal static int Same() => 1; }";
    let mut files = ["a.cs", "b.cs", "c.cs", "d.cs"].map(|path| file(path, text));
    for _ in 0..2 {
        let d = declarations(&files, "", REFS).unwrap();
        assert_eq!(d.types.len(), 1);
        let ty = &d.types[0];
        assert!(!ty.partial);
        assert_eq!(ty.parts, files.map(|s| site(s, "internal static class")));
        assert_eq!(names(ty), ["Same"; 4]);
        let sites = files.map(|s| site(s, "internal static int"));
        assert_eq!(
            ty.exact_static_call("use.cs", "Same", &[]),
            Ok(StaticBinding::Ambiguous(sites.into()))
        );
        let reduced = declarations(&files[..1], "", REFS).unwrap();
        assert_eq!(
            reduced.types[0].exact_static_call("use.cs", "Same", &[]),
            Ok(StaticBinding::Bound(sites[0]))
        );
        files.reverse();
    }
}

#[test]
fn static_call_and_property_keep_distinct_occurrences_and_original_targets() {
    let left = file(
        "a.cs",
        "using Alias=N.Value; namespace N; static class Helper {
      internal static Value Add(Alias a, Value b) => a;
      internal static Value Eq(Value a, Value b) => a;
      internal static Value X => null;
    }",
    );
    let right = file(
        "b.cs",
        "namespace N; static class Helper {
      internal static Value Eq(Value a, N.Value b) => a;
      internal static Value X => null;
      internal static Value Y => null;
    } class Value {}",
    );
    let d = declarations(&[left, right], "", REFS).unwrap();
    let t = &d.types[0];
    assert_eq!(
        names(t),
        ["Add", "Eq", "X", "get_X", "Eq", "X", "get_X", "Y", "get_Y"]
    );
    let args = [Target::Source(1), Target::Source(1)];
    assert_eq!(
        t.exact_static_call("caller.cs", "Add", &args),
        Ok(StaticBinding::Bound(site(
            left,
            "internal static Value Add"
        )))
    );
    assert_eq!(
        t.exact_static_call("caller.cs", "Eq", &args),
        Ok(StaticBinding::Ambiguous(
            [left, right]
                .map(|s| site(s, "internal static Value Eq"))
                .into()
        ))
    );
    assert_eq!(
        t.static_property("caller.cs", "X"),
        Ok(StaticBinding::Ambiguous(
            [left, right]
                .map(|s| site(s, "internal static Value X"))
                .into()
        ))
    );
    assert_eq!(
        t.static_property("caller.cs", "Y"),
        Ok(StaticBinding::Bound(site(right, "internal static Value Y")))
    );
    assert!(t.exact_static_call("caller.cs", "X", &[]).is_err());
    assert!(t.static_property("caller.cs", "Add").is_err());
    assert!(t.exact_static_call("caller.cs", "get_X", &[]).is_err());
}

#[test]
fn file_identity_reaches_aliases_qualified_names_nested_types_and_main() {
    let text="using Alias=N.Local; using static N.Local;
        namespace N { file class Local {
            internal static int Slot() => 1;
            public class Nested {}
        }
        class Client { public static void Main(Alias x, global::N.Local y, Local.Nested z, Nested w) {} } }";
    let files = [file("a.cs", text), file("b.cs", text)];
    let d = declarations(&files, "", REFS).unwrap();
    assert_eq!(d.mains.len(), 2);
    assert_eq!(d.types.len(), 5);
    assert_eq!(d.types[0].qualified_name, d.types[3].qualified_name);
    assert_eq!(d.types[1].qualified_name, d.types[4].qualified_name);
    for (i, (a, b)) in [(0, 1), (3, 4)].into_iter().enumerate() {
        let path = files[i].relative_path;
        let local = &d.types[a];
        assert_eq!(local.file_scope, Some(path));
        assert_eq!(d.types[b].file_scope, Some(path));
        assert_eq!(d.types[b].enclosing, Some(local.id));
        let id = Target::Source(a as u64);
        let nested = Target::Source(b as u64);
        assert_eq!(d.imports[2 * i].target, id);
        assert_eq!(d.imports[2 * i + 1].target, id);
        assert_eq!(d.mains[i].owner, 2);
        assert_eq!(
            d.mains[i].parameter_types,
            [id.clone(), id, nested.clone(), nested]
        );
        assert_eq!(
            local.exact_static_call(path, "Slot", &[]),
            Ok(StaticBinding::Bound(site(
                files[i],
                "internal static int Slot"
            )))
        );
        assert!(
            local
                .exact_static_call(files[1 - i].relative_path, "Slot", &[])
                .is_err()
        );
    }
}

#[test]
fn local_and_ordinary_names_coexist_without_nested_leakage() {
    let a = file(
        "a.cs",
        "namespace A.B; file class X { public class Y {} } class P { static void Main(X p) {} }",
    );
    let b = file(
        "b.cs",
        "namespace A.B; class X {} class Q { static void Main(X q) {} }",
    );
    let c = file("c.cs", "using A.B; class R { static void Main(X r) {} }");
    for files in [[a, b, c], [c, b, a]] {
        let d = declarations(&files, "", REFS).unwrap();
        for m in &d.mains {
            let Target::Source(id) = m.parameter_types[0] else {
                panic!()
            };
            let t = &d.types[id as usize];
            assert_eq!(t.file_scope, (m.site.path == "a.cs").then_some("a.cs"));
        }
    }
    for text in [
        "using Local=A.B.X;",
        "using static A.B.X;",
        "class T { static void Main(A.B.X x) {} }",
    ] {
        let err = declarations(&[a, file("bad.cs", text)], "", REFS).unwrap_err();
        assert_eq!(err.0[0].site.path, "bad.cs");
    }
    let wrong = file("bad.cs", "using Local=A.B.X.Y;");
    assert!(declarations(&[a, b, wrong], "", REFS).is_err());
}

#[test]
fn file_local_types_do_not_escape_through_global_imports_or_type_arguments() {
    for text in [
        "global using X=Local; file class Local {}",
        "global using static Local; file class Local {}",
        "global using X=Box<Local>; file class Local {} class Box<T> {}",
        "global using X=Local.Child; file class Local { public class Child {} }",
        "class Parent { file class Bad {} }",
    ] {
        let errors = declarations(&[file("bad.cs", text)], "", REFS).unwrap_err();
        assert_eq!(errors.0[0].site.path, "bad.cs");
        assert!(errors.to_string().contains("file-local"), "{errors}");
    }
}

#[test]
fn partial_compatibility_keeps_all_main_sites_without_merging_kinds_or_arities() {
    let first = file(
        "p.cs",
        "partial class D { static void Main() {} } class D<T> {}",
    );
    let second = file("q.cs", "class D { static int Main() => 1; }");
    for files in [[first, second], [second, first]] {
        let d = declarations(&files, "", REFS).unwrap();
        assert_eq!(d.types.len(), 2);
        assert!(!d.types[0].partial);
        assert_eq!(names(&d.types[0]), ["Main", "Main"]);
        assert_eq!(d.mains.iter().map(|m| m.owner).collect::<Vec<_>>(), [0, 0]);
        assert_eq!(
            d.mains.iter().map(|m| m.site.path).collect::<Vec<_>>(),
            files.map(|f| f.relative_path)
        );
    }
    for text in [
        "class D {} struct D {}",
        "class D<T> {} class D<U> {}",
        "interface D {} interface D {}",
    ] {
        let err = declarations(&[file("bad.cs", text)], "", REFS).unwrap_err();
        assert!(err.to_string().contains("conflicting declarations"));
    }
}

#[test]
fn identity_conversion_uses_each_parts_lexical_scope_and_parameter_order() {
    let left = file(
        "p.cs",
        "using X=System.Int32; class C { public static void M(X a,string b) {} }",
    );
    let right = file(
        "q.cs",
        "using X=System.String; class C { public static void M(X a,int b) {} }",
    );
    let d = declarations(&[left, right], "", REFS).unwrap();
    let mut args = [
        Target::Metadata("System.Int32".into()),
        Target::Metadata("System.String".into()),
    ];
    for f in [left, right] {
        assert_eq!(
            d.types[0].exact_static_call("use.cs", "M", &args),
            Ok(StaticBinding::Bound(site(f, "public static void M")))
        );
        args.reverse();
    }
    assert!(
        d.types[0]
            .exact_static_call("use.cs", "M", &[Target::Metadata("System.Int64".into())])
            .is_err()
    );
}

#[test]
fn unsupported_overload_cannot_be_hidden_by_an_exact_candidate() {
    let exact = file("exact.cs", "class C { public static void M() {} }");
    for method in [
        "public static void M<T>() {}",
        "[OverloadResolutionPriority(2)] public static void M() {}",
        "public static void M([Optional] int x) {}",
        "public static void M(Missing x) {}",
        "public static void M(int x=1) {}",
        "public static void M(params int[] args) {}",
        "public static void M(ref int x) {}",
        "public void M() {}",
        "private static void M() {}",
        "public static int M => 1;",
        "public static int A,M;",
    ] {
        let source = format!("class C {{ {method} }}");
        let d = declarations(&[exact, file("other.cs", &source)], "", REFS).unwrap();
        assert!(
            d.types[0].exact_static_call("use.cs", "M", &[]).is_err(),
            "{method}"
        );
    }
    let ok = declarations(&[exact], "", REFS).unwrap();
    assert!(matches!(
        ok.types[0].exact_static_call("use.cs", "M", &[]),
        Ok(StaticBinding::Bound(_))
    ));
}
