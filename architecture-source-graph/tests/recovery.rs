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
fn global_static_imports_reject_file_local_components_and_invalid_nesting() {
    for text in [
        "global using static Local; file class Local {}",
        "global using static Box<Local>; file class Local {} class Box<T> {}",
        "global using static Local.Child; file class Local { public class Child {} }",
        "global using static Box<Local>.Child; file class Local {} class Box<T> { public class Child {} }",
        "class Parent { file class Bad {} }",
    ] {
        let errors = declarations(&[file("bad.cs", text)], "", REFS).unwrap_err();
        assert_eq!(errors.0[0].site.path, "bad.cs");
        assert!(errors.to_string().contains("file-local"), "{errors}");
    }
}

#[test]
fn global_aliases_to_file_types_and_their_children_are_source_bound() {
    let owner = file(
        "owner.cs",
        "
        global using X=Local;
        global using Y=Local.Child;
        global using Z=Generic<int>;
        file class Local { public class Child {} }
        file class Generic<T> {}
        file class P { static void Main(X a, Y b, Z c) {} }",
    );
    let other = file("other.cs", "file class Local {} file class Generic<T> {}");
    for files in [[owner, other], [other, owner]] {
        let d = declarations(&files, "", REFS).unwrap();
        assert_eq!(d.imports.len(), 3);
        let main = &d.mains[0];
        assert_eq!(main.display, "P.Main(Local, Local.Child, Generic<int>)");
        for (import, parameter) in d.imports.iter().zip(&main.parameter_types) {
            assert!(import.global);
            assert_eq!(import.target, *parameter);
            let Target::Source(id) = parameter.original_definition() else {
                panic!()
            };
            assert_eq!(d.types[*id as usize].file_scope, Some(owner.relative_path));
        }
    }
    for alias in ["X", "Y", "Z"] {
        let text =
            format!("file class Local {{}} file class Q {{ static void Main({alias} a) {{}} }}");
        let user = file("user.cs", &text);
        for files in [[owner, user], [user, owner]] {
            let err = declarations(&files, "", REFS).unwrap_err();
            assert_eq!(err.0.len(), 1);
            assert_eq!(err.0[0].site.path, "user.cs");
            assert!(
                err.0[0]
                    .detail
                    .contains(&format!("unresolved name {alias}"))
            );
        }
    }
}

#[test]
fn ordinary_alias_preserves_its_file_local_argument_across_sources() {
    let a = file(
        "a.cs",
        "global using X=Box<Local>; global using Y=Box<Local>.Child;
        file class Local {} class Box<T> { public class Child {} }",
    );
    let b = file(
        "b.cs",
        "file class Local {} file class P {static void Main(X x, Y y, Local z) {}}",
    );
    for files in [[a, b], [b, a]] {
        let d = declarations(&files, "", REFS).unwrap();
        let args = &d.mains[0].parameter_types;
        assert_eq!(args[0], d.imports[0].target);
        assert_eq!(args[1], d.imports[1].target);
        let Target::Constructed { arguments, .. } = &args[0] else {
            panic!()
        };
        let Target::Source(id) = arguments[0] else {
            panic!()
        };
        assert_eq!(d.types[id as usize].file_scope, Some("a.cs"));
        assert_ne!(args[2], arguments[0]);
        let Target::Constructed { containing, .. } = &args[1] else {
            panic!()
        };
        assert_eq!(containing.as_deref(), Some(&args[0]));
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

#[test]
fn mixed_class_parts_share_one_local_identity_in_both_orders() {
    for (first, second) in [("file ", ""), ("", "file ")] {
        let text = format!(
            "namespace A.B {{ {first}class C {{ public class N {{}} public static int M()=>1; public static int P=>1; }} }}
             namespace A {{ namespace B {{ {second}class C {{ public class N {{}} public static int M()=>2; public static int P=>2; }}
               class C<T> {{}} class Check {{ static void Main(C x, C.N y) {{}} }} }} }}"
        );
        let a = file("a.cs", &text);
        let defs = declarations(&[a], "", REFS).unwrap();
        assert_eq!(defs.types.len(), 4);
        let c = &defs.types[0];
        assert_eq!(c.file_scope, Some("a.cs"));
        assert_eq!(c.parts.len(), 2);
        assert_eq!(defs.types[1].enclosing, Some(c.id));
        assert_eq!(defs.types[1].file_scope, Some("a.cs"));
        assert_eq!(defs.types[1].parts.len(), 2);
        assert_eq!(defs.types[2].file_scope, None);
        assert_eq!(
            defs.mains[0].parameter_types,
            [Target::Source(0), Target::Source(1)]
        );
        for (name, result) in [
            ("M", c.exact_static_call("a.cs", "M", &[])),
            ("P", c.static_property("a.cs", "P")),
        ] {
            let sites = c
                .members
                .iter()
                .filter(|m| m.name == name)
                .map(|m| m.site)
                .collect::<Vec<_>>();
            assert_eq!(sites.len(), 2);
            assert_eq!(result, Ok(StaticBinding::Ambiguous(sites)));
        }
        assert!(c.exact_static_call("b.cs", "M", &[]).is_err());
        assert!(c.static_property("b.cs", "P").is_err());
        for body in [
            "using Alias=A.B.C;",
            "using Alias=A.B.C.N;",
            "class T { static void Main(A.B.C x) {} }",
        ] {
            let diagnostics = declarations(&[a, file("b.cs", body)], "", REFS).unwrap_err();
            assert_eq!(diagnostics.0[0].site.path, "b.cs");
        }
        let caller = file("b.cs", "using Alias=A.B.C;");
        let defs = declarations(&[a, caller], "", &["A.B.C", "System.Void"]).unwrap();
        assert_eq!(defs.imports[0].target, Target::Metadata("A.B.C".into()));
    }
}

#[test]
fn declaration_order_and_lookup_visibility_are_distinct() {
    let local = "file class C { public static int M()=>1; }";
    let ordinary = "class C { public static int M()=>2; }";
    let other = file("z.cs", ordinary);
    let caller = file("b.cs", "using Outside=C;");
    for (first, second, other_first, counts) in [
        (local, ordinary, false, (2, 1)),
        (local, ordinary, true, (2, 1)),
        (ordinary, local, true, (1, 2)),
        (ordinary, local, false, (3, 0)),
    ] {
        let body = format!("using Inside=C; {first} {second}");
        let mixed = file("a.cs", &body);
        let files = if other_first {
            [other, mixed]
        } else {
            [mixed, other]
        };
        let d = declarations(&files, "", REFS).unwrap();
        let local = d.types.iter().find(|t| t.file_scope.is_some()).unwrap();
        assert_eq!(local.file_scope, Some("a.cs"));
        assert_eq!(local.parts.len(), counts.0);
        assert_eq!(d.imports[0].target, Target::Source(local.id));
        let call = local.exact_static_call("a.cs", "M", &[]).unwrap();
        assert_eq!(matches!(call, StaticBinding::Bound(_)), counts.0 == 1);
        let outside = declarations(&[files[0], files[1], caller], "", REFS);
        if counts.1 == 0 {
            assert_eq!(d.types.len(), 1);
            assert_eq!(outside.unwrap_err().0[0].site.path, "b.cs");
        } else {
            let d = outside.unwrap();
            let global = d.types.iter().find(|t| t.file_scope.is_none()).unwrap();
            assert_eq!(global.parts.len(), counts.1);
            assert_eq!(d.imports[1].target, Target::Source(global.id));
            let call = global.exact_static_call("b.cs", "M", &[]).unwrap();
            assert_eq!(matches!(call, StaticBinding::Bound(_)), counts.1 == 1);
        }
    }
}

#[test]
fn only_active_type_modifiers_contribute_to_identity_and_access() {
    let caller = file("b.cs", "class D { static void Main(C c) {} }");
    for guard in [
        "",
        "#if false\nfile\n#endif\n",
        "#if true\n#if false\nfile\n#endif\n#endif\n",
    ] {
        let text = format!("internal\n{guard}class C {{ public static int M()=>1; }}");
        let d = declarations(&[file("a.cs", &text), caller], "", REFS).unwrap();
        assert_eq!(d.types[0].file_scope, None);
        assert_eq!(d.mains[0].parameter_types, [Target::Source(0)]);
        assert!(matches!(
            d.types[0].exact_static_call("b.cs", "M", &[]),
            Ok(StaticBinding::Bound(_))
        ));
    }
    let visible = file("a.cs", "static\n#if true\nfile\n#endif\nclass C {}");
    assert_eq!(
        declarations(&[visible], "", REFS).unwrap().types[0].file_scope,
        Some("a.cs")
    );
    assert!(declarations(&[visible, caller], "", REFS).is_err());
    let plain = file("a.cs", "internal\n#if false\npartial\n#endif\nclass C {}");
    assert!(!declarations(&[plain], "", REFS).unwrap().types[0].partial);
    let nested = file(
        "a.cs",
        "class Outer { static\n#if false\npublic\n#endif\nclass C {} }",
    );
    assert!(declarations(&[nested, file("b.cs", "using Alias=Outer.C;")], "", REFS).is_err());
    for guard in [
        "#if UNKNOWN\nfile\n#endif",
        "#if false\nfile\n#else\npartial\n#endif",
    ] {
        let text = format!("internal\n{guard}\nclass C {{}}");
        let err = declarations(&[file("a.cs", &text)], "", REFS).unwrap_err();
        assert_eq!(err.0[0].site.path, "a.cs");
    }
}

#[test]
fn partial_then_file_cannot_supply_a_spurious_unique_member() {
    let caller = file(
        "b.cs",
        "class D { static void Main(C c){} public static int Test()=>C.M(); }",
    );
    let other = file("z.cs", "class C { public static int M()=>2; }");
    for modifiers in [
        "partial file",
        "partial /* comment */ file",
        "partial\n#if true\nfile\n#endif",
        "partial\n#if true\n#if true\nfile\n#endif\n#endif",
        "file partial file",
    ] {
        let text = format!("{modifiers}\nclass C {{ public static int M()=>1; }}");
        let part = file("a.cs", &text);
        let same = format!("{text}\n{}", other.text);
        for inputs in [
            vec![part, caller, other],
            vec![other, caller, part],
            vec![file("a.cs", &same), caller],
        ] {
            let errors = declarations(&inputs, "", REFS).unwrap_err();
            assert!(
                errors.0.iter().any(|d| d.site
                    == Site {
                        path: "a.cs",
                        byte: 0
                    }
                    && d.detail == "unsupported file modifier after partial"),
                "{errors}"
            );
        }
    }
    for (modifiers, local) in [
        ("file partial", true),
        ("file\n#if true\npartial\n#endif", true),
        ("partial\n#if false\nfile\n#endif", false),
        ("file partial", true),
    ] {
        let text = format!("{modifiers}\nclass C {{ public static int M()=>1; }}");
        let part = file("a.cs", &text);
        let d = declarations(&[part, caller, other], "", REFS).unwrap();
        let [Target::Source(id)] = d.mains[0].parameter_types.as_slice() else {
            panic!()
        };
        let receiver = &d.types[*id as usize];
        assert_eq!(receiver.file_scope, None);
        let winner = site(other, "public static int M");
        let expected = if local {
            assert_eq!(d.types[0].file_scope, Some("a.cs"));
            assert_eq!(receiver.parts, [site(other, "class C")]);
            StaticBinding::Bound(winner)
        } else {
            assert_eq!(receiver.parts.len(), 2);
            StaticBinding::Ambiguous(vec![site(part, "public static int M"), winner])
        };
        assert_eq!(receiver.exact_static_call("b.cs", "M", &[]), Ok(expected));
    }
}
