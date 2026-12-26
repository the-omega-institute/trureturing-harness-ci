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

mod uses {
    use super::*;
    use architecture_source_graph::binding::NameBinding;
    use tree_sitter::{Node, Parser, Tree};

    fn parse(source: Source<'_>) -> Tree {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
            .unwrap();
        let tree = parser.parse(source.text, None).unwrap();
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
        tree
    }

    fn at<'a>(tree: &'a Tree, source: Source<'_>, text: &str, kind: &str) -> Node<'a> {
        let start = site(source, text).byte;
        let mut n = tree
            .root_node()
            .named_descendant_for_byte_range(start, start + 1)
            .unwrap();
        while n.kind() != kind {
            n = n
                .parent()
                .unwrap_or_else(|| panic!("missing {kind} at {text}"));
        }
        assert_eq!(n.start_byte(), start);
        n
    }

    mod witnesses {
        use super::*;
        use architecture_source_graph::binding::{CensusReferences, census_declarations};
        use std::collections::BTreeSet;

        struct Catalog {
            names: Vec<String>,
            roots: BTreeSet<String>,
            interfaces: Option<BTreeSet<String>>,
        }

        impl CensusReferences for Catalog {
            fn public_types(&self) -> &[String] {
                &self.names
            }
            fn occupied_roots(&self) -> &BTreeSet<String> {
                &self.roots
            }
            fn public_interfaces(&self) -> Option<&BTreeSet<String>> {
                self.interfaces.as_ref()
            }
        }

        fn witness(
            s: Source<'_>,
            extra: &str,
            needle: &str,
            kinds: Option<&[&str]>,
        ) -> Option<String> {
            let inventory = Catalog {
                names: vec!["M.Contract`1".into(), "System.Int32".into()],
                roots: ["M".into(), "System".into()].into(),
                interfaces: kinds.map(|keys| keys.iter().map(|k| k.to_string()).collect()),
            };
            let graph = census_declarations(&[s, file("other.cs", extra)], "", &inventory).unwrap();
            let d = graph.declarations();
            let tree = parse(s);
            let n = at(&tree, s, needle, "identifier");
            let copied = s.text.to_string();
            assert!(d.type_witness(file(s.relative_path, &copied), n).is_err());
            d.type_witness(s, n)
                .ok()
                .map(|i| d.types[i as usize].qualified_name.clone())
        }

        #[test]
        fn only_affirmative_interface_facts_clear_the_actual_base() {
            let s = file(
                "main.cs",
                "using M; namespace N; interface Sink {}
                class User : Contract<User> { void Put(Sink? v){} }",
            );
            let kinds = ["M.Contract`1"];
            for facts in [
                None,
                Some(&[][..]),
                Some(&["M.Contract"][..]),
                Some(&["N.Contract`1"][..]),
            ] {
                assert_eq!(witness(s, "", "Sink?", facts), None);
            }
            for shadow in [
                "",
                "namespace N {class Contract<T> { public class Sink {} }}",
                "",
            ] {
                let answer = witness(s, shadow, "Sink?", Some(&kinds));
                assert_eq!(answer.as_deref(), shadow.is_empty().then_some("N.Sink"));
            }
            let unrelated = file(
                "main.cs",
                "namespace N; interface Sink {}
                class User { void Put(Sink? v){} }",
            );
            assert_eq!(
                witness(unrelated, "", "Sink?", None).as_deref(),
                Some("N.Sink")
            );
        }

        #[test]
        fn self_fields_and_nested_constructions_require_their_own_declaration() {
            let s = file(
                "types.cs",
                "namespace A; class Outer {
                private class Node : M.Contract<int> { static Node Instance = new(); }
                public class Leaf {} }
                class C { object Build(int Outer) => new Outer.Leaf(); }",
            );
            assert_eq!(
                witness(s, "", "Node Instance", Some(&["M.Contract`1"])).as_deref(),
                Some("A.Outer.Node")
            );
            assert_eq!(
                witness(s, "", "Leaf();", None).as_deref(),
                Some("A.Outer.Leaf")
            );
            for replacement in [
                "private class Leaf",
                "public class Leaf<T>",
                "public int Leaf; class Other",
            ] {
                let changed = s.text.replace("public class Leaf", replacement);
                assert_eq!(
                    witness(file("types.cs", &changed), "", "Leaf();", None),
                    None
                );
            }
            assert_eq!(witness(s, "", "Leaf {}", None), None);
        }

        #[test]
        fn switch_patterns_distinguish_nested_types_from_values() {
            let s = file(
                "app.cs",
                "namespace N; partial class C {
                int X(object o) => o switch { Choice.Tag => 1, _ => 0 }; }",
            );
            let exact =
                "namespace N; public partial record Choice { public partial record Tag(); }";
            assert_eq!(
                witness(s, exact, "Tag =>", None).as_deref(),
                Some("N.Choice.Tag")
            );
            for alt in [
                "namespace N; class Choice { public const int Tag=1; }",
                "namespace N; class Choice { private class Tag {} }",
                "namespace N; file class Choice { public class Tag {} }",
                "namespace N; class Choice { public class Tag {} } partial class C { object Choice => null; }",
                "namespace N; class Choice { public class Tag {} } partial class C(object Choice) {}",
                "namespace N; class Choice { public class Tag {} } partial class C { class Choice {} }",
            ] {
                assert_eq!(witness(s, alt, "Tag =>", None), None, "{alt}");
            }
            let shadow = s.text.replace("object o", "object o, int Choice");
            assert_eq!(
                witness(file("app.cs", &shadow), exact, "Tag =>", None),
                None
            );
        }

        #[test]
        fn receivers_require_type_lookup_and_do_not_supply_a_method_binding() {
            let api = "namespace N; static class Check { public static int Read(int x)=>x; }
                enum Tone { Light }";
            let s = file(
                "app.cs",
                "namespace N; record Base {
                public record Row : Base { public Row(int x) { Check.Read(x); } } }
                class C { Tone Pick(int i) => i switch {1=>Tone.Light}; }",
            );
            for (needle, expected) in [("Check.Read", "N.Check"), ("Tone.Light", "N.Tone")] {
                assert_eq!(witness(s, api, needle, None).as_deref(), Some(expected));
            }
            assert_eq!(witness(s, api, "Read(x)", None), None);
            let tree = parse(s);
            let d = declarations(&[s, file("other.cs", api)], "", REFS).unwrap();
            assert!(
                d.invocation(s, at(&tree, s, "Check.Read", "invocation_expression"))
                    .is_err()
            );
            for text in [
                "namespace N; class C { void M(int Check) { Check.Read(0); } }",
                "namespace N; class C { void M() { int Check=0; Check.Read(0); } }",
                "namespace N; class C<T> { void M() { Check.Read(0); } }",
                "namespace N; class C { void M<Check>() { Check.Read(0); } }",
                "namespace N; class C { void M() {\n#if false\nCheck.Read(0);\n#endif\n} }",
                "namespace N; class C : Missing { void M() { Check.Read(0); } }",
                "namespace N; class C { object Check => null; void M() { Check.Read(0); } }",
                "namespace N; class C { void M() { var f = (int Check) => Check.Read(0); } }",
            ] {
                assert_eq!(
                    witness(file("app.cs", text), api, "Check.Read", None),
                    None,
                    "{text}"
                );
            }
        }
    }

    const LIB: Source<'_> = Source {
        relative_path: "lib.cs",
        text: "namespace N; public static class Api {
            public static int Read(string s) => 0;
            public static int Read(int n) => 1;
        }",
    };

    #[test]
    fn the_same_occurrence_tracks_the_selected_alias_and_signature() {
        let other = file(
            "other.cs",
            "namespace M; public static class Api {
            public static int Read(int n) => 2; }",
        );
        let s = file("use.cs", "class C { int π() => F.Read(42); }");
        let tree = parse(s);
        let receiver = at(&tree, s, "F.Read", "identifier");
        let method = at(&tree, s, "Read", "identifier");
        let call = at(&tree, s, "F.Read", "invocation_expression");
        for (ns, def, expected) in [("N", 0, LIB), ("M", 1, other), ("N", 0, LIB)] {
            let alias = format!("global using F={ns}.Api;");
            let d = declarations(&[LIB, other, s, file("aliases.cs", &alias)], "", REFS).unwrap();
            assert_eq!(
                d.simple_name(s, receiver),
                Ok(NameBinding::Alias(Target::Source(def)))
            );
            let target = site(expected, "public static int Read(int");
            assert_eq!(
                d.simple_name(s, method),
                Ok(NameBinding::Method(StaticBinding::Bound(target)))
            );
            assert_eq!(d.invocation(s, call), Ok(StaticBinding::Bound(target)));
            assert!(d.simple_name(file("wrong.cs", s.text), receiver).is_err());
            assert!(d.invocation(file("use.cs", "class C {}"), call).is_err());
        }
    }

    #[test]
    fn each_partial_declaration_uses_its_own_scope_and_closed_types() {
        let defs = file(
            "defs.cs",
            "namespace N; class Box<T>{public class Item{}} class A{} class B{}",
        );
        let a = file("a.cs", "using X=N.A; partial class Q { N.Box<X>.Item a; }");
        let b = file("b.cs", "using X=N.B; partial class Q { N.Box<X>.Item b; }");
        let d = declarations(&[defs, a, b], "", REFS).unwrap();
        for (s, id) in [(a, 2), (b, 3)] {
            let tree = parse(s);
            let query = |needle, kind| d.simple_name(s, at(&tree, s, needle, kind));
            assert_eq!(
                query("N.Box", "identifier"),
                Ok(NameBinding::Namespace("N".into()))
            );
            assert_eq!(
                query("X>", "identifier"),
                Ok(NameBinding::Alias(Target::Source(id)))
            );
            let applied = Target::Constructed {
                definition: Box::new(Target::Source(0)),
                containing: None,
                arguments: vec![Target::Source(id)],
            };
            assert_eq!(
                query("Box<X>", "generic_name"),
                Ok(NameBinding::Type(applied.clone()))
            );
            assert_eq!(
                query("Item", "identifier"),
                Ok(NameBinding::Type(Target::Constructed {
                    definition: Box::new(Target::Source(1)),
                    containing: Some(Box::new(applied)),
                    arguments: vec![]
                }))
            );
            assert!(query("Box<X>", "identifier").is_err());
        }
    }

    #[test]
    fn only_type_tokens_supply_type_edges() {
        let s = file(
            "a.cs",
            "class Read {} class C { (int Read, Read x) field; object p = N.Api.Read; }",
        );
        let d = declarations(&[LIB, s], "", REFS).unwrap();
        let tree = parse(s);
        let query = |text| d.simple_name(s, at(&tree, s, text, "identifier"));
        for token in ["Read {}", "Read,", "x)", "field;"] {
            assert_eq!(query(token), Ok(NameBinding::Declaration));
        }
        assert_eq!(query("Read x"), Ok(NameBinding::Type(Target::Source(1))));
        assert_eq!(query("Api.Read"), Ok(NameBinding::Type(Target::Source(0))));
        assert!(query("Read;").is_err());
    }

    #[test]
    fn possible_values_do_not_become_type_receivers() {
        for body in [
            "void M(object @F) { F.Read(1); }",
            "void M(object F\\u200C) { F.Read(1); }",
            "void M() { var F = x; F.Read(1); }",
            "void M() { foreach(var F in xs) F.Read(1); }",
            "void M() { var q = xs.Select(F => F.Read(1)); }",
            "void M() { var q = from F in xs select F.Read(1); }",
            "void M() { if (x is V F) F.Read(1); }",
            "void M<F>() { F.Read(1); }",
        ] {
            let text = format!("using F=N.Api; class C {{ {body} }}");
            let s = file("use.cs", &text);
            let tree = parse(s);
            let d = declarations(&[LIB, s], "", REFS).unwrap();
            assert!(
                d.simple_name(s, at(&tree, s, "F.Read", "identifier"))
                    .is_err(),
                "{body}"
            );
            assert!(
                d.invocation(s, at(&tree, s, "F.Read", "invocation_expression"))
                    .is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn value_members_on_other_parts_block_a_type_receiver() {
        let s = file(
            "use.cs",
            "using F=N.Api; partial class C { int M() => F.Read(1); }",
        );
        let tree = parse(s);
        let call = at(&tree, s, "F.Read", "invocation_expression");
        for shadow in [
            "partial class C { object F; }",
            "partial class C(object F) {}",
        ] {
            let d = declarations(&[LIB, s, file("part.cs", shadow)], "", REFS).unwrap();
            assert!(d.invocation(s, call).is_err(), "{shadow}");
        }
        let d = declarations(&[LIB, s], "", REFS).unwrap();
        assert_eq!(
            d.invocation(s, call),
            Ok(StaticBinding::Bound(site(
                LIB,
                "public static int Read(int"
            )))
        );
    }

    #[test]
    fn unbound_arguments_and_absent_literal_metadata_are_not_null_symbols() {
        for arg in [
            "x",
            "null",
            "1L",
            "2147483648",
            "ref x",
            "s: \"t\"",
            "\"t\"u8",
            "false",
        ] {
            let text = format!("class Q {{ int X() => N.Api.Read({arg}); }}");
            let s = file("q.cs", &text);
            let tree = parse(s);
            let d = declarations(&[LIB, s], "", REFS).unwrap();
            assert!(
                d.invocation(s, at(&tree, s, "N.Api", "invocation_expression"))
                    .is_err(),
                "{arg}"
            );
        }
        let s = file(
            "q.cs",
            r#"class Q { int X() => global::N.Api.Read(/*a*/ "hi"); }"#,
        );
        let tree = parse(s);
        let call = at(&tree, s, "global", "invocation_expression");
        let missing = declarations(&[LIB, s], "", &["System.Int32"]).unwrap();
        assert!(
            missing
                .invocation(s, call)
                .unwrap_err()
                .contains("missing literal type System.String")
        );
        let d = declarations(&[LIB, s], "", REFS).unwrap();
        assert_eq!(
            d.invocation(s, call),
            Ok(StaticBinding::Bound(site(
                LIB,
                "public static int Read(string"
            )))
        );
    }

    #[test]
    fn recovered_overload_collision_preserves_both_candidates_and_recovers() {
        let extra = file(
            "dup.cs",
            "namespace N; static class Api { public static int Read(int a) => a; }",
        );
        let s = file("use.cs", "class Q { int X() => N.Api.Read(1); }");
        let tree = parse(s);
        let call = at(&tree, s, "N.Api", "invocation_expression");
        for (l, r) in [(LIB, extra), (extra, LIB)] {
            let d = declarations(&[l, r, s], "", REFS).unwrap();
            let candidates = [l, r].map(|f| site(f, "public static int Read(int"));
            assert_eq!(
                d.invocation(s, call),
                Ok(StaticBinding::Ambiguous(candidates.into()))
            );
            let reduced = declarations(&[l, s], "", REFS).unwrap();
            assert_eq!(
                reduced.invocation(s, call),
                Ok(StaticBinding::Bound(candidates[0]))
            );
        }
    }

    #[test]
    fn a_misplaced_directive_cannot_establish_a_binding() {
        let s = file(
            "a.cs",
            "class A {} using F=N.Api; class Q { int X() => F.Read(1); }",
        );
        let tree = parse(s);
        let d = declarations(&[LIB, s], "", REFS).unwrap();
        assert_eq!(d.imports[0].target, Target::Source(0));
        assert!(
            d.simple_name(s, at(&tree, s, "F.Read", "identifier"))
                .unwrap_err()
                .contains("misplaced using")
        );
    }

    #[test]
    fn a_base_argument_precedes_the_nested_type_scope() {
        let s = file(
            "a.cs",
            "class K {} class Base<T>{} class C:Base<K>{ public class K{} K field; }",
        );
        let tree = parse(s);
        let d = declarations(&[s], "", REFS).unwrap();
        for (needle, id) in [("K>", 0), ("K field", 3)] {
            assert_eq!(
                d.simple_name(s, at(&tree, s, needle, "identifier")),
                Ok(NameBinding::Type(Target::Source(id)))
            );
        }
    }

    #[test]
    fn alias_visibility_is_checked_at_each_use() {
        let local = file(
            "a.cs",
            "global using F=Hidden; file class Hidden{} class A { F first; }",
        );
        let foreign = file("b.cs", "class B { F second; }");
        let d = declarations(&[local, foreign], "", REFS).unwrap();
        assert_eq!(
            d.simple_name(local, at(&parse(local), local, "F first", "identifier")),
            Ok(NameBinding::Alias(Target::Source(0)))
        );
        assert!(
            d.simple_name(
                foreign,
                at(&parse(foreign), foreign, "F second", "identifier")
            )
            .is_err()
        );
    }

    #[test]
    fn ordinary_lookup_must_not_infer_an_extension_tier() {
        use architecture_source_graph::binding::ExtensionBinding;
        let s = file(
            "a.cs",
            "class R {} static class E { extension(R) {public static int Get()=>0;} }
                class C { int M()=>R.Get(); }",
        );
        let tree = parse(s);
        let d = declarations(&[s], "", REFS).unwrap();
        let receiver = Target::Source(0);
        assert_eq!(
            d.simple_name(s, at(&tree, s, "R.Get", "identifier")),
            Ok(NameBinding::Type(receiver.clone()))
        );
        assert!(
            d.invocation(s, at(&tree, s, "R.Get", "invocation_expression"))
                .is_err()
        );
        assert!(matches!(
            d.static_extension_call(s.relative_path,&[1],&receiver,"Get",&[]),
            Ok(ExtensionBinding::Bound(site)) if site.group == d.extensions[0].id
        ));
    }

    #[test]
    fn checked_literal_kinds_select_only_identity_conversions() {
        let s = file(
            "a.cs",
            r#"class Api {
            internal static void Send(bool b, char c, string s){}
            void M(){ Api.Send(false, 'a', @"xy"); }
        }"#,
        );
        let refs = ["System.Boolean", "System.Char", "System.String"];
        let tree = parse(s);
        let call = at(&tree, s, "Api.Send", "invocation_expression");
        for missing in 0..refs.len() {
            let mut subset = refs.to_vec();
            subset.remove(missing);
            assert!(
                declarations(&[s], "", &subset)
                    .unwrap()
                    .invocation(s, call)
                    .is_err()
            );
        }
        let d = declarations(&[s], "", &refs).unwrap();
        assert_eq!(
            d.invocation(s, call),
            Ok(StaticBinding::Bound(site(s, "internal static")))
        );
    }

    #[test]
    fn an_accessor_field_cannot_supply_a_static_type_or_call() {
        let types = file(
            "types.cs",
            "public class field { public static V Read(int n) => new V(); }
            public class V { public V Read(int n) => this; }",
        );
        for property in [
            "V P { get => field.Read(1); }",
            "V P { get { return field.Read(1); } }",
            "V P { get; set { field.Read(1); } }",
            "V P { get; init => field.Read(1); }",
            "V P => field.Read(1);",
            "static V P { get => field.Read(1); }",
            "V P { get { V F() => field.Read(1); return F(); } }",
            "V P { get { System.Func<V> f = () => field.Read(1); return f(); } }",
        ] {
            let text = format!("class C {{ {property} }}");
            let s = file("use.cs", &text);
            let tree = parse(s);
            let d = declarations(&[types, s], "", REFS).unwrap();
            for needle in ["field.Read", "Read(1)"] {
                assert!(
                    d.simple_name(s, at(&tree, s, needle, "identifier"))
                        .is_err(),
                    "{property}"
                );
            }
            assert!(
                d.invocation(s, at(&tree, s, "field.Read", "invocation_expression"))
                    .is_err(),
                "{property}"
            );
        }
    }

    #[test]
    fn field_is_contextual_only_at_an_unescaped_property_expression_head() {
        let types = file(
            "types.cs",
            "public class field { public static V Read(int n) => new V(); }
            public class V { public V Read(int n) => this; }",
        );
        for (member, needle) in [
            ("V P { get => @field.Read(1); }", "@field"),
            (r"V P { get => f\u0069eld.Read(1); }", r"f\u0069eld"),
            (r"V P { get => fi\u200Celd.Read(1); }", r"fi\u200Celd"),
            ("V P { get => global::field.Read(1); }", "global::field"),
            ("V P { get; set; } = field.Read(1);", "field"),
            ("V M() => field.Read(1);", "field"),
            ("V this[int i] { get => field.Read(1); }", "field"),
            (
                "event System.Action E { add { field.Read(1); } remove {} }",
                "field",
            ),
        ] {
            let text = format!("class C {{ {member} }}");
            let s = file("use.cs", &text);
            let tree = parse(s);
            let d = declarations(&[types, s], "", REFS).unwrap();
            assert_eq!(
                d.invocation(s, at(&tree, s, needle, "invocation_expression")),
                Ok(StaticBinding::Bound(site(types, "public static V"))),
                "{member}"
            );
        }
        let s = file(
            "use.cs",
            "class C { V P { get { field local = null; return field.Read(1); } } }",
        );
        let d = declarations(&[types, s], "", REFS).unwrap();
        let tree = parse(s);
        assert_eq!(
            d.simple_name(s, at(&tree, s, "field local", "identifier")),
            Ok(NameBinding::Type(Target::Source(0)))
        );
        assert!(
            d.simple_name(s, at(&tree, s, "field.Read", "identifier"))
                .is_err()
        );
    }

    #[test]
    fn backing_field_precedes_alias_or_namespace_lookup_on_every_segment() {
        for text in [
            "using field=N.Api; class C { int P => field.Read(1); }",
            "using field=N; class C { int P => field.Api.Read(1); }",
        ] {
            let s = file("use.cs", text);
            let d = declarations(&[LIB, s], "", REFS).unwrap();
            let tree = parse(s);
            for needle in ["field.", "Api.Read", "Read(1)"] {
                if text.contains(needle) {
                    assert!(
                        d.simple_name(s, at(&tree, s, needle, "identifier"))
                            .is_err(),
                        "{text}"
                    );
                }
            }
            assert!(
                d.invocation(s, at(&tree, s, "field.", "invocation_expression"))
                    .is_err()
            );
        }
        for (text, needle) in [
            (
                "using field=N.Api; class C { int P => @field.Read(1); }",
                "@field",
            ),
            (
                "using field=N; class C { int P => field::Api.Read(1); }",
                "field::",
            ),
        ] {
            let s = file("use.cs", text);
            let d = declarations(&[LIB, s], "", REFS).unwrap();
            assert_eq!(
                d.invocation(s, at(&parse(s), s, needle, "invocation_expression")),
                Ok(StaticBinding::Bound(site(
                    LIB,
                    "public static int Read(int"
                )))
            );
        }
    }

    #[test]
    fn primary_parameter_types_precede_the_body_but_constructor_parameters_do_not() {
        let outer = file("def.cs", "public class K {}");
        for kind in ["class", "struct", "record", "record struct"] {
            let text = format!("{kind} C(K k, K[] other) {{public class K {{}} K member;}}");
            let s = file("use.cs", &text);
            let d = declarations(&[outer, s], "", REFS).unwrap();
            let tree = parse(s);
            for (needle, id) in [("K k", 0), ("K[]", 0), ("K member", 2)] {
                assert_eq!(
                    d.simple_name(s, at(&tree, s, needle, "identifier")),
                    Ok(NameBinding::Type(Target::Source(id))),
                    "{text}"
                );
            }
        }
        let s = file("use.cs", "class C { C(K k){} public class K{} }");
        let d = declarations(&[outer, s], "", REFS).unwrap();
        assert_eq!(
            d.simple_name(s, at(&parse(s), s, "K k", "identifier")),
            Ok(NameBinding::Type(Target::Source(2)))
        );
    }

    #[test]
    fn primary_scope_preserves_parameters_outer_types_and_aliases_through_type_arguments() {
        let defs = file(
            "def.cs",
            "namespace N; public class K {} public class Box<T,U> {}",
        );
        let s = file(
            "use.cs",
            "using K=N.K; class C<T>(T a, N.Box<T,K> b, K c) { public class K{} }",
        );
        let d = declarations(&[defs, s], "", REFS).unwrap();
        let tree = parse(s);
        let param = Target::Parameter {
            owner: 2,
            ordinal: 0,
        };
        for needle in ["T a", "T,K"] {
            assert_eq!(
                d.simple_name(s, at(&tree, s, needle, "identifier")),
                Ok(NameBinding::Type(param.clone()))
            );
        }
        for needle in ["K>", "K c"] {
            assert_eq!(
                d.simple_name(s, at(&tree, s, needle, "identifier")),
                Ok(NameBinding::Alias(Target::Source(0)))
            );
        }
        assert_eq!(
            d.simple_name(s, at(&tree, s, "Box<T,K>", "generic_name")),
            Ok(NameBinding::Type(Target::Constructed {
                definition: Box::new(Target::Source(1)),
                containing: None,
                arguments: vec![param, Target::Source(0)]
            }))
        );
        let s = file(
            "use.cs",
            "class O { public class K {} public class C(K k) {public class K {}} }",
        );
        let d = declarations(&[s], "", REFS).unwrap();
        assert_eq!(
            d.simple_name(s, at(&parse(s), s, "K k", "identifier")),
            Ok(NameBinding::Type(Target::Source(1)))
        );
    }

    #[test]
    fn a_missing_primary_type_cannot_fall_back_to_another_part_or_base() {
        let s = file("use.cs", "partial class C(K k) : Parent {}");
        let part = file(
            "part.cs",
            "partial class C {public class K {} } class Parent {public class K {} }",
        );
        let def = file("def.cs", "public class K {}");
        let tree = parse(s);
        let param = at(&tree, s, "K k", "identifier");
        for pair in [[s, part], [part, s]] {
            let d = declarations(&pair, "", REFS).unwrap();
            assert!(
                d.simple_name(s, param)
                    .unwrap_err()
                    .contains("unresolved name K")
            );
            let restored = declarations(&[def, pair[0], pair[1]], "", REFS).unwrap();
            assert_eq!(
                restored.simple_name(s, param),
                Ok(NameBinding::Type(Target::Source(0)))
            );
        }
    }

    mod census {
        use super::*;
        use architecture_source_graph::binding::{
            CensusReferences, NoSymbolReason, census_declarations, entry_sites,
        };
        use std::collections::BTreeSet;

        struct Inventory {
            names: Vec<String>,
            roots: BTreeSet<String>,
        }

        fn inventory() -> Inventory {
            Inventory {
                names: REFS.iter().map(|t| t.to_string()).collect(),
                roots: ["System", "<PrivateImplementationDetails>"]
                    .map(String::from)
                    .into(),
            }
        }

        impl CensusReferences for Inventory {
            fn public_types(&self) -> &[String] {
                &self.names
            }
            fn occupied_roots(&self) -> &BTreeSet<String> {
                &self.roots
            }
        }

        #[test]
        fn evidence_is_scoped_to_each_selected_import_identifier() {
            let z = file(
                "z.cs",
                "/*π*/ using @Missing /* gap */ . More.T; using Other; class Z { More x; }",
            );
            let a = file("a.cs", "using @Missing.More; class A {}");
            for order in [[z, a], [a, z]] {
                let c = census_declarations(&order, "", &inventory()).unwrap();
                assert!(c.declarations().imports.is_empty());
                let mut rows = c.no_symbols().iter();
                for s in order {
                    let tree = parse(s);
                    let mut pieces = vec![("@Missing", "using @"), ("More", "using @")];
                    if s == z {
                        pieces.extend([("T;", "using @"), ("Other", "using Other")]);
                    }
                    for (needle, directive) in pieces {
                        let node = at(&tree, s, needle, "identifier");
                        let hit = c.no_symbol(s, node).unwrap().unwrap();
                        assert_eq!(Some(&hit), rows.next());
                        assert_eq!(hit.site, site(s, needle));
                        assert_eq!(hit.directive, site(s, directive));
                        assert_eq!(hit.end_byte, node.end_byte());
                        assert_eq!(hit.reason, NoSymbolReason::MissingRoot);
                    }
                }
                assert!(rows.next().is_none());
                let tree = parse(z);
                let later = at(&tree, z, "More x", "identifier");
                assert_eq!(c.no_symbol(z, later), Ok(None));
                assert!(c.declarations().simple_name(z, later).is_err());
                let root = at(&tree, z, "@Missing", "identifier");
                assert!(c.no_symbol(file("other.cs", z.text), root).is_err());
                assert!(c.no_symbol(file("z.cs", "using Empty;"), root).is_err());
                let copy = z.text.to_owned();
                assert!(c.no_symbol(file("z.cs", &copy), root).is_err());
                assert!(
                    c.no_symbol(z, at(&tree, z, "@Missing", "qualified_name"))
                        .is_err()
                );
                let changed = file("z.cs", "/*π*/ using Different.More.T;");
                assert!(
                    c.no_symbol(z, at(&parse(changed), changed, "Different", "identifier"))
                        .is_err()
                );
            }
        }

        #[test]
        fn import_absence_does_not_erase_neighbors_calls_or_unknowns() {
            let s = file(
                "app.cs",
                "using N; using Q.Absent; using F=N.Api; class C { int M()=>F.Read(42); int U()=>F.Read(missing); }",
            );
            let tree = parse(s);
            let alias = at(&tree, s, "F.Read(42)", "identifier");
            let call = at(&tree, s, "F.Read(42)", "invocation_expression");
            let unknown = at(&tree, s, "F.Read(missing)", "invocation_expression");
            let c = census_declarations(&[LIB, s], "", &inventory()).unwrap();
            assert_eq!(c.no_symbols().len(), 2);
            let d = c.declarations();
            assert_eq!(
                d.imports.iter().map(|i| i.site).collect::<Vec<_>>(),
                [site(s, "using N"), site(s, "using F")]
            );
            assert_eq!(c.no_symbol(s, alias), Ok(None));
            assert_eq!(
                d.simple_name(s, alias),
                Ok(NameBinding::Alias(Target::Source(0)))
            );
            assert_eq!(
                d.invocation(s, call),
                Ok(StaticBinding::Bound(site(
                    LIB,
                    "public static int Read(int"
                )))
            );
            assert!(d.invocation(s, unknown).is_err());
            let extra = file("new.cs", "namespace Q.Absent { class Real{} }");
            let bound = census_declarations(&[LIB, s, extra], "", &inventory()).unwrap();
            assert!(bound.no_symbols().is_empty());
            assert_eq!(
                bound.declarations().imports[1].target,
                Target::Namespace("Q.Absent".into())
            );
            let again = census_declarations(&[LIB, s], "", &inventory()).unwrap();
            assert_eq!(c.no_symbols(), again.no_symbols());
        }

        #[test]
        fn occupied_or_uncertain_roots_cannot_prove_absence() {
            let s = file("app.cs", "using Q.S; class C {}");
            for sibling in [
                "class Q<T> {}",
                "internal class Q {}",
                "namespace Q {}",
                "file class Q {}",
                "namespace Q { public class S<T> {} }",
                "global using Q = System;",
                "class @Q {}",
                r"class \u0051 {}",
                "class Q {} struct Q {}",
            ] {
                let t = file("sibling.cs", sibling);
                for order in [[s, t], [t, s]] {
                    assert!(
                        census_declarations(&order, "", &inventory()).is_err(),
                        "{sibling}"
                    );
                }
            }
            for src in [
                "using Q.S; using Q = System;",
                "using Program.S; return;",
                "using System.NotHere;",
                "using static Q.S;",
                "using T=Q.S;",
                "global using Q.S;",
                "using global::Q.S;",
                "using Q<int>.S;",
                "namespace N { using Q.S; }",
                "namespace N; using Q.S;",
                "extern alias Q; using Q.S;",
                "class C {} using Q.S;",
                "#if false\nusing Q.S;\n#endif",
                "using Q.S;\n#if false\nclass Q {}\n#endif",
                "using Q.S; class C { static void Main(Bad b) {} }",
                "using Q.S; class C {",
            ] {
                assert!(
                    census_declarations(&[file("app.cs", src)], "", &inventory()).is_err(),
                    "{src}"
                );
            }
            assert!(census_declarations(&[s, s], "", &inventory()).is_err());
            assert!(census_declarations(&[s], "global using Q.S;", &inventory()).is_err());
            let mut facts = inventory();
            facts.roots.insert("Q".into());
            assert!(census_declarations(&[s], "", &facts).is_err());
            facts.roots.remove("Q");
            facts.roots.insert("q".into());
            assert_eq!(
                census_declarations(&[s], "", &facts)
                    .unwrap()
                    .no_symbols()
                    .len(),
                2
            );
        }

        #[test]
        fn incomplete_reference_facts_and_unknown_signatures_fail_closed() {
            let s = file("app.cs", "using Missing;");
            for cut in 0..7 {
                let mut catalog = inventory();
                match cut {
                    0 => catalog.names.clear(),
                    1 => catalog.roots.clear(),
                    2 => {
                        catalog.roots.remove("System");
                    }
                    3 => catalog.names.push("Uncovered`1".into()),
                    4 => catalog.names.push("System.String".into()),
                    5 => {
                        catalog.roots.insert("Hidden`2".into());
                    }
                    _ => {
                        catalog.roots.insert("".into());
                    }
                }
                let err = census_declarations(&[s], "", &catalog).unwrap_err();
                assert!(err.0.iter().any(|d| d.site.path == "<references>"));
            }
            let err = census_declarations(
                &[
                    file("z.cs", "using Missing; using System.Bad;"),
                    file("a.cs", "using A=Unknown;"),
                ],
                "",
                &inventory(),
            )
            .unwrap_err();
            assert_eq!(
                err.0
                    .iter()
                    .map(|d| (d.site.path, d.site.byte))
                    .collect::<Vec<_>>(),
                [("z.cs", 15), ("a.cs", 0)]
            );
        }

        #[test]
        fn a_compiler_token_boundary_cannot_hide_a_type_use() {
            let kept = file("tools/StrataLint.Engine/Kept.cs", "public class Kept {}");
            let refs = inventory();
            for spelling in ["𝐀", r"\U0001D400", "\u{E0001}", r"\U000E0001"] {
                for text in [
                    format!("using Kept{spelling}bc.T;"),
                    format!("using @Kept{spelling}bc.T;"),
                    format!("using Missing.Kept{spelling}bc;"),
                    format!("using Missing.{spelling}bc;"),
                ] {
                    let user = file("tools/StrataLint.Cli/Use.cs", &text);
                    for files in [[user, kept], [kept, user]] {
                        assert!(census_declarations(&files, "", &refs).is_err(), "{text}");
                    }
                }
                let use_site = file("app.cs", "using Kept.T;");
                for text in [
                    format!("public class Kept{spelling}bc {{}}"),
                    format!("namespace Kept{spelling}bc.Child {{}}"),
                    format!("global using Kept{spelling}bc = System;"),
                ] {
                    let decl = file("decl.cs", &text);
                    for files in [[decl, use_site], [use_site, decl]] {
                        assert!(census_declarations(&files, "", &refs).is_err(), "{text}");
                    }
                }
            }
        }

        #[test]
        fn special_keywords_require_identifier_spelling_in_every_segment() {
            let refs = inventory();
            for keyword in ["__arglist", "__makeref", "__reftype", "__refvalue"] {
                for name in [format!("{keyword}.T"), format!("Missing.{keyword}")] {
                    let text = format!("using {name};");
                    assert!(
                        census_declarations(&[file("app.cs", &text)], "", &refs).is_err(),
                        "{text}"
                    );
                }
                for token in [format!("@{keyword}"), keyword.replacen('_', r"\u005f", 1)] {
                    let text = format!("using {token}.Missing.{token};");
                    let source = file("app.cs", &text);
                    let q = census_declarations(&[source], "", &refs).unwrap();
                    let names = q
                        .no_symbols()
                        .iter()
                        .map(|s| &text[s.site.byte..s.end_byte])
                        .collect::<Vec<_>>();
                    assert_eq!(names, [token.as_str(), "Missing", token.as_str()]);
                }
            }
        }

        #[test]
        fn bmp_segments_and_supplementary_text_outside_names_keep_their_sites() {
            let refs = inventory();
            let source = file(
                "app.cs",
                r#"/* 𝐀 */ using Lost.Δ.One; using Kept\U00007532bc.T; class App { string s = "𝐀"; }"#,
            );
            let kept = file("kept.cs", "public class Kept {}");
            let q = census_declarations(&[source, kept], "", &refs).unwrap();
            let spans = q
                .no_symbols()
                .iter()
                .map(|row| &source.text[row.site.byte..row.end_byte])
                .collect::<Vec<_>>();
            assert_eq!(spans, ["Lost", "Δ", "One", r"Kept\U00007532bc", "T"]);
            let invalid = file("app.cs", r"using Kept\U0001D400bc.T;");
            assert!(census_declarations(&[invalid, kept], "", &refs).is_err());
            let again = census_declarations(&[source, kept], "", &refs).unwrap();
            assert_eq!(q.no_symbols(), again.no_symbols());
        }

        #[test]
        fn only_the_census_may_accept_a_missing_import() {
            let s = file("a.cs", "using Q.S; class C { static void Main(){} }");
            let before = declarations(&[s], "", REFS).unwrap_err();
            let entry = entry_sites(&[s], "", REFS).unwrap_err();
            let q = census_declarations(&[s], "", &inventory()).unwrap();
            assert_eq!(q.declarations().mains.len(), 1);
            assert_eq!(q.no_symbols().len(), 2);
            assert_eq!(declarations(&[s], "", REFS).unwrap_err(), before);
            assert_eq!(entry_sites(&[s], "", REFS).unwrap_err(), entry);
        }
    }

    #[test]
    fn lexical_nested_type_uses_follow_the_actual_owner_and_part() {
        let types = file(
            "types.cs",
            "partial class C { private sealed record Item(int Value); }",
        );
        let s = file(
            "use.cs",
            "partial class C {
                private Item Make() => new Item(0);
                private record Batch(Item[] items);
                class Child { Box<Item> items; }
            }
            class Box<T> {}",
        );
        let tree = parse(s);
        for sources in [[types, s], [s, types]] {
            let d = declarations(&sources, "", REFS).unwrap();
            let item = d
                .types
                .iter()
                .find(|t| t.parts == [site(types, "private sealed")])
                .unwrap();
            for text in ["Item Make", "Item(0)", "Item[]", "Item>"] {
                let node = at(&tree, s, text, "identifier");
                assert_eq!(
                    d.simple_name(s, node),
                    Ok(NameBinding::Type(Target::Source(item.id))),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn conditional_locals_require_an_active_nested_type_use() {
        for (body, active) in [
            ("Detail x;", true),
            ("#if false\n Detail x;\n#endif", false),
            ("#if true\n Detail x;\n#endif", true),
            ("#if SYMBOL\n Detail x;\n#endif", false),
            ("#if true\n Detail x;", false),
            ("#if true\n Detail x;\n#else\n int x;\n#endif", true),
            ("#if false\n Detail x;\n#else\n int x;\n#endif", false),
            ("#if false\n#if true\n { Detail x; }\n#endif\n#endif", false),
            ("#if true\n#if false\n Detail x;\n#endif\n#endif", false),
            ("#if true\n#if true\n Detail x;\n#endif\n#endif", true),
            ("#if false\n int i;\n#endif\n Detail x;", true),
            ("// #if false\n Detail x;", true),
            ("Detail x;", true),
        ] {
            let text =
                format!("class Host {{ private class Detail {{}} void M() {{\n{body}\n}} }}");
            let s = file("tools/StrataLint.Engine/Host.cs", &text);
            let tree = parse(s);
            let d = declarations(&[s], "", REFS).unwrap();
            let actual = d.simple_name(s, at(&tree, s, "Detail x", "identifier"));
            if active {
                assert_eq!(actual, Ok(NameBinding::Type(Target::Source(1))), "{body}");
            } else {
                assert!(actual.is_err(), "{body}: {actual:?}");
            }
        }
    }

    #[test]
    fn conditional_regions_are_local_to_each_use_in_the_same_method() {
        let s = file(
            "Host.cs",
            "class Host { private class Detail {} void M() {
                Detail before;
                #if false
                Detail disabled;
                #endif
                #if SYMBOL
                Detail uncertain;
                #endif
                Detail after;
            } }",
        );
        let tree = parse(s);
        let d = declarations(&[s], "", REFS).unwrap();
        for (needle, active) in [
            ("Detail after", true),
            ("Detail uncertain", false),
            ("Detail before", true),
            ("Detail disabled", false),
            ("Detail after", true),
        ] {
            let result = d.simple_name(s, at(&tree, s, needle, "identifier"));
            if active {
                assert_eq!(result, Ok(NameBinding::Type(Target::Source(1))));
            } else {
                assert!(result.is_err(), "{needle}: {result:?}");
            }
        }
    }

    #[test]
    fn nested_witness_uses_the_nearest_declaration_and_recovers() {
        let outer = file("outer.cs", "partial class C { private class Item {} }");
        let uses = file(
            "use.cs",
            "using Item = N.Item;
             namespace N { public class Item {} }
             partial class C {
                 partial class Inner { Item value; }
                 private Item Make(int Item) => new Item();
             }",
        );
        let tree = parse(uses);
        let nearer = file(
            "near.cs",
            "partial class C { partial class Inner { private class Item {} } }",
        );
        for extra in [file("other.cs", ""), nearer, file("other.cs", "")] {
            for files in [[outer, uses, extra], [extra, uses, outer]] {
                let d = declarations(&files, "", REFS).unwrap();
                for needle in ["Item value", "Item Make", "Item();"] {
                    let expected = if needle == "Item value" && !extra.text.is_empty() {
                        nearer
                    } else {
                        outer
                    };
                    let id = d
                        .types
                        .iter()
                        .find(|t| t.parts == [site(expected, "private class Item")])
                        .unwrap()
                        .id;
                    assert_eq!(
                        d.simple_name(uses, at(&tree, uses, needle, "identifier")),
                        Ok(NameBinding::Type(Target::Source(id)))
                    );
                }
            }
        }
    }

    #[test]
    fn nested_witness_needs_a_proven_lexical_type_position() {
        for (text, needle) in [
            (
                "using static C; class C { private class Item {} } class Other { Item value; }",
                "Item value",
            ),
            (
                "class C { private class Item {} } class Other { C.Item value; }",
                "Item value",
            ),
            (
                "class C { class D { private class Item {} } D.Item value; }",
                "Item value",
            ),
            (
                "class C { private class Item {} } class D : C { Item value; }",
                "Item value",
            ),
            (
                "class Base { public class Item {} } class C { private class Item {} class D : Base { Item value; } }",
                "Item value",
            ),
            (
                "class C<T> { private class Item {} Item value; }",
                "Item value",
            ),
            (
                "class C { private class Item<T> {} Item value; }",
                "Item value",
            ),
            (
                "class C { private class Item {} void Run<Item>(Item value) {} }",
                "Item value",
            ),
            (
                "class C { private class Item {} void Run() { void Use<Item>(Item value) {} } }",
                "Item value",
            ),
            (
                "class C { private class Item {} object Make() => Item.Make(); }",
                "Item.Make",
            ),
            (
                "class C { private class Item {} string Label() => nameof(Item); }",
                "Item);",
            ),
            (
                "class C(Item first) { private class Item {} }",
                "Item first",
            ),
            (
                "[Tag(typeof(Item))] class C { private class Item {} }",
                "Item))",
            ),
        ] {
            let s = file("types.cs", text);
            let tree = parse(s);
            let d = declarations(&[s], "", REFS).unwrap();
            let answer = d.simple_name(s, at(&tree, s, needle, "identifier"));
            assert!(answer.is_err(), "{text} gave {answer:?}");
        }
    }

    #[test]
    fn nested_type_access_cannot_cross_same_spelled_file_owners() {
        let one = file("one.cs", "file class C { private class Item {} Item a; }");
        let two = file("two.cs", "file class C { private class Item {} Item b; }");
        for files in [[one, two], [two, one]] {
            let d = declarations(&files, "", REFS).unwrap();
            for (s, needle) in [(one, "Item a"), (two, "Item b")] {
                let node_tree = parse(s);
                let node = at(&node_tree, s, needle, "identifier");
                let Ok(NameBinding::Type(Target::Source(id))) = d.simple_name(s, node) else {
                    panic!("missing nested reference");
                };
                assert_eq!(d.types[id as usize].parts, [site(s, "private class Item")]);
            }
        }
    }
}
