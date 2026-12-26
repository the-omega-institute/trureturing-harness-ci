use architecture_source_graph::{
    Source,
    binding::{
        Argument, Declarations, ExtensionBinding, ExtensionSite, Site, Target, declarations,
    },
};

const REFS: &[&str] = &["System.Int32", "System.String", "Lib.Items`1", "Lib.Set`1"];

fn file<'a>(relative_path: &'a str, text: &'a str) -> Source<'a> {
    Source {
        relative_path,
        text,
    }
}

fn source(d: &Declarations<'_>, name: &str) -> u64 {
    d.types.iter().find(|t| t.name == name).unwrap().id
}

fn generic(name: &str, arg: Target) -> Target {
    Target::Constructed {
        definition: Box::new(Target::Metadata(format!("Lib.{name}`1"))),
        containing: None,
        arguments: vec![arg],
    }
}

fn value(ty: &Target) -> Argument<'_> {
    Argument::Value {
        ty,
        interfaces: &[],
    }
}

#[test]
fn static_group_preserves_outer_and_closed_arguments_including_out() {
    let code = "using Lib; using Alias=N.Catalog; namespace N;
        public static class Ex { extension(Projection) {
            public static Projection Create(Items<Doc> docs, Graph graph,
                Alias catalog, Set<string> paths, out int count) => throw null;
        } }";
    let d = declarations(&[
        file("extensions.cs", code),
        file("model.cs","namespace N; public record Projection(); class Doc{} class Graph{} class Catalog{} struct Docs{} class Paths{}"),
    ], "", REFS).unwrap();
    let outer = source(&d, "Ex");
    let target = |name| Target::Source(source(&d, name));
    let receiver = target("Projection");
    let graph = target("Graph");
    let catalog = target("Catalog");
    let docs = target("Docs");
    let paths = target("Paths");
    let int = Target::Metadata("System.Int32".into());
    let string = Target::Metadata("System.String".into());
    let boxing = [generic("Items", target("Doc"))];
    let reference = [generic("Set", string.clone())];
    let query =
        |a: &[Argument<'_>]| d.static_extension_call("caller.cs", &[outer], &receiver, "Create", a);
    let mut args = [
        Argument::Value {
            ty: &docs,
            interfaces: &boxing,
        },
        value(&graph),
        value(&catalog),
        Argument::Value {
            ty: &paths,
            interfaces: &reference,
        },
        Argument::Out(&int),
    ];
    let expected = Ok(ExtensionBinding::Bound(ExtensionSite {
        site: Site {
            path: "extensions.cs",
            byte: code.find("public static Projection").unwrap(),
        },
        group: d.types.len() as u64,
        container: outer,
    }));
    assert_eq!(query(&args), expected);
    assert!(query(&args[..4]).is_err());
    args[4] = value(&int);
    assert!(query(&args).is_err());
    args[4] = Argument::Out(&string);
    assert!(query(&args).is_err());
    args[4] = Argument::Out(&int);
    args[0] = value(&docs);
    assert!(query(&args).is_err());
    args[0] = value(&boxing[0]);
    let wrong = [generic("Set", int.clone())];
    args[3] = Argument::Value {
        ty: &paths,
        interfaces: &wrong,
    };
    assert!(query(&args).is_err());
    args[3] = value(&reference[0]);
    assert_eq!(query(&args), expected);
}

#[test]
fn visible_containers_preserve_duplicate_sites_and_receiver_identity() {
    let left = "using R=Receiver; static class A { extension(R) { public static int F()=>1; } }";
    let right = "static class B { extension(Receiver) { public static int F()=>2; } }";
    let files = [
        file("a.cs", left),
        file("b.cs", right),
        file("m.cs", "class Receiver{} class Other{}"),
    ];
    let d = declarations(&files, "", REFS).unwrap();
    let a = source(&d, "A");
    let b = source(&d, "B");
    let r = Target::Source(source(&d, "Receiver"));
    let f = |containers: &[u64], receiver: &Target| {
        d.static_extension_call("use.cs", containers, receiver, "F", &[])
    };
    let sites: Vec<_> = [a, b]
        .iter()
        .enumerate()
        .map(|(i, id)| ExtensionSite {
            group: (d.types.len() + i) as u64,
            container: *id,
            site: Site {
                path: files[i].relative_path,
                byte: files[i].text.find("public static").unwrap(),
            },
        })
        .collect();
    assert_eq!(f(&[a], &r), Ok(ExtensionBinding::Bound(sites[0])));
    assert_eq!(f(&[b, b], &r), Ok(ExtensionBinding::Bound(sites[1])));
    assert_eq!(f(&[b, a], &r), Ok(ExtensionBinding::Ambiguous(sites)));
    assert!(f(&[a], &Target::Source(source(&d, "Other"))).is_err());
    assert!(f(&[u64::MAX], &r).is_err());
    assert!(f(&[], &r).is_err());
}

#[test]
fn unsupported_same_name_blocks_queries_and_unrelated_names_do_not() {
    for member in [
        "public static int F<T>(T x)=>1;",
        "public static int F(ref int x)=>1;",
        "public static int F(string x)=>1;",
        "public static int F(Missing x)=>1;",
        "public static int F(int x=0)=>1;",
        "public static int F=>1;",
    ] {
        let unrelated = member.replace("int F", "int G");
        for (other, expected) in [(member, false), (unrelated.as_str(), true)] {
            let text = format!(
                "static class E {{ extension(string) {{ public static int F(int x)=>2; {other} }} }}"
            );
            let d = declarations(&[file("test.cs", &text)], "", REFS).unwrap();
            let r = Target::Metadata("System.String".into());
            let int = Target::Metadata("System.Int32".into());
            let result = d.static_extension_call("test.cs", &[0], &r, "F", &[value(&int)]);
            assert_eq!(result.is_ok(), expected, "{text}: {result:?}");
        }
    }
}

#[test]
fn local_container_never_exports_a_method_to_another_file() {
    let text = "file static class E { extension(string) { public static int M() => 1; } }";
    let d = declarations(&[file("local.cs", text)], "", REFS).unwrap();
    let query =
        |p| d.static_extension_call(p, &[0], &Target::Metadata("System.String".into()), "M", &[]);
    assert!(query("other.cs").is_err());
    assert!(matches!(query("local.cs"), Ok(ExtensionBinding::Bound(_))));
}
