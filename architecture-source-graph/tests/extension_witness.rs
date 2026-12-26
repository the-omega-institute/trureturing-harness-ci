use architecture_source_graph::{
    Source,
    binding::{
        CensusReferences, ExtensionFacts, ExtensionOwner, census_declarations, declarations,
    },
};
use std::collections::BTreeSet;
use tree_sitter::Parser;

const IMPORTS: &str = "global using System; global using System.Collections.Generic;";
const REFS: &[&str] = &[
    "System.String",
    "System.StringComparison",
    "System.Int32",
    "System.Boolean",
    "System.Object",
    "System.Collections.Generic.IEnumerable`1",
    "System.Collections.Generic.HashSet`1",
    "System.Collections.Generic.IReadOnlySet`1",
    "System.Collections.Immutable.ImmutableArray`1",
    "System.Collections.Immutable.ImmutableArray",
    "System.Linq.Enumerable",
    "System.Linq.ImmutableArrayExtensions",
    "System.StringComparer",
];

struct Batch(Vec<String>, BTreeSet<String>, Option<ExtensionFacts>);
impl CensusReferences for Batch {
    fn public_types(&self) -> &[String] {
        &self.0
    }
    fn occupied_roots(&self) -> &BTreeSet<String> {
        &self.1
    }
    fn extension_facts(&self) -> Option<ExtensionFacts> {
        self.2
    }
}

fn relations() -> ExtensionFacts {
    ExtensionFacts {
        string_comparison_ordinal: true,
        string_starts_with: true,
        immutable_enumerable: true,
        hash_set_read_only: true,
        string_comparer_ordinal: true,
        enumerable_select: true,
        immutable_select: true,
        to_immutable_array: true,
        to_hash_set: true,
    }
}

fn witness(
    decls: &str,
    code: &str,
    call: &str,
    facts: Option<ExtensionFacts>,
) -> Result<(ExtensionOwner, String, usize), String> {
    witness_with_import(decls, "", code, call, facts)
}

fn witness_with_import(
    decls: &str,
    other: &str,
    code: &str,
    call: &str,
    facts: Option<ExtensionFacts>,
) -> Result<(ExtensionOwner, String, usize), String> {
    let caller = Source {
        relative_path: "use.cs",
        text: code,
    };
    let sources = [
        Source {
            relative_path: "types.cs",
            text: decls,
        },
        Source {
            relative_path: "more.cs",
            text: other,
        },
        caller,
    ];
    let b = Batch(
        REFS.iter().map(|k| k.to_string()).collect(),
        BTreeSet::from(["System".to_string()]),
        facts,
    );
    let c = census_declarations(&sources, IMPORTS, &b).expect("complete graph");
    let d = c.declarations();
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .unwrap();
    let tree = parser.parse(code, None).unwrap();
    let i = code.find(call).unwrap();
    let mut node = tree
        .root_node()
        .named_descendant_for_byte_range(i, i + 1)
        .unwrap();
    while node.kind() != "invocation_expression" {
        node = node.parent().unwrap();
    }
    assert_eq!(node.start_byte(), i);
    let w = d.extension_witness(caller, node)?;
    let id = match w.owner {
        ExtensionOwner::Group(g) => d.extensions.iter().find(|e| e.id == g).unwrap().container,
        ExtensionOwner::Reduced(i) | ExtensionOwner::Extension(i) => i,
    };
    Ok((
        w.owner,
        d.types[id as usize].qualified_name.clone(),
        w.method.byte,
    ))
}

const EXT: &str = "namespace N; static class E { public static bool StartsWith(this string s, IEnumerable<string> xs, StringComparison c) => false; }";
const STRING_CALL: &str = r#"namespace N; class C { bool Use(string x) => x.StartsWith(new[] {"a","b"}, StringComparison.Ordinal); }"#;

#[test]
fn distinguish_reduced_direct_and_instance_methods() {
    let got = witness(EXT, STRING_CALL, "x.StartsWith", Some(relations())).unwrap();
    assert!(matches!(got.0, ExtensionOwner::Reduced(_)));
    assert_eq!(got.1, "N.E");
    assert_eq!(got.2, EXT.find("public static bool").unwrap());
    let direct = STRING_CALL.replace("x.StartsWith(", "E.StartsWith(x, ");
    let got = witness(EXT, &direct, "E.StartsWith", Some(relations())).unwrap();
    assert!(matches!(got.0, ExtensionOwner::Extension(_)));
    let instance = STRING_CALL.replace(r#"new[] {"a","b"}"#, r#""a""#);
    assert!(witness(EXT, &instance, "x.StartsWith", Some(relations())).is_err());
}

#[test]
fn inactive_visibility_cannot_credit_a_nearer_extension() {
    let imported = EXT.replace(
        "namespace N; static class E",
        "namespace Other; static class X",
    );
    let code = format!("using Other; {STRING_CALL}");
    let bind = |access: &str| {
        let local = EXT.replace("public static", access);
        witness_with_import(&local, &imported, &code, "x.StartsWith", Some(relations()))
    };
    // When the local method is private, the imported tier wins. This
    // query must withhold the local owner, even if a modifier node exists.
    for access in [
        "static\n#if false\npublic\n#endif\n",
        "static\n#if false\ninternal\n#endif\n",
        "static\n#if FEATURE\npublic\n#endif\n",
        "static\n#if false\n#if true\npublic\n#endif\n#endif\n",
        "private static",
    ] {
        assert!(bind(access).is_err(), "{access}");
    }
    for access in ["static\n#if true\ninternal\n#endif\n", "public static"] {
        let (owner, name, _) = bind(access).unwrap();
        assert!(matches!(owner, ExtensionOwner::Reduced(_)));
        assert_eq!(name, "N.E");
    }
}

#[test]
fn reject_uncertain_receiver_argument_tier_or_conversion() {
    for bad in [
        None,
        Some(ExtensionFacts {
            string_starts_with: false,
            ..relations()
        }),
        Some(ExtensionFacts {
            string_comparison_ordinal: false,
            ..relations()
        }),
    ] {
        assert!(witness(EXT, STRING_CALL, "x.StartsWith", bad).is_err());
    }
    for code in [
        STRING_CALL.replace("string x", "object x"),
        STRING_CALL.replace("\"b\"", "42"),
        STRING_CALL.replace("Ordinal", "Unknown"),
        STRING_CALL.replace("string x", "string x, object StringComparison"),
        STRING_CALL.replace("N;", "Other;"),
    ] {
        assert!(
            witness(EXT, &code, "x.StartsWith", Some(relations())).is_err(),
            "{code}"
        );
    }
    for def in [
        EXT.replace("this string", "string"),
        EXT.replace("public static", "private static"),
        EXT.replace("IEnumerable<string>", "IEnumerable<int>"),
        format!(
            "{EXT} {}",
            EXT.replace("namespace N; ", "")
                .replace("class E", "class F")
        ),
    ] {
        assert!(
            witness(&def, STRING_CALL, "x.StartsWith", Some(relations())).is_err(),
            "{def}"
        );
    }
    assert!(witness(EXT, STRING_CALL, "x.StartsWith", Some(relations())).is_ok());
}

const GROUP: &str = "static class E { extension(R) { public static int F() => 1; } }";
const CALL: &str = "class C { static int Run() => R.F(); }";
#[test]
fn retain_group_identity_for_the_callers_lexical_check() {
    let defs = format!("class R {{}} {GROUP}");
    let hit = witness(&defs, CALL, "R.F", None).unwrap();
    assert!(matches!(hit.0, ExtensionOwner::Group(_)));
    assert_eq!(hit.1, "E");
    assert_eq!(hit.2, defs.find("public static int F").unwrap());
    let inside = format!("{} {CALL} }}", GROUP.trim_end_matches('}'));
    let nested = witness("class R {}", &inside, "R.F", None).unwrap();
    assert!(matches!(nested.0, ExtensionOwner::Group(_)));
    assert_eq!(nested.1, "E");
}

#[test]
fn reject_ordinary_precedence_ties_and_hidden_qualifiers() {
    for def in [
        format!("class R {{public static int F()=>2;}} {GROUP}"),
        format!(
            "class R {{}} {GROUP} {}",
            GROUP.replace("class E", "class Other")
        ),
        format!("class B {{public static int F()=>2;}} class R:B {{}} {GROUP}"),
        format!("record R(int F); {GROUP}"),
        format!(
            "class R {{}} {}",
            GROUP.replace("public static", "private static")
        ),
    ] {
        assert!(witness(&def, CALL, "R.F", None).is_err(), "{def}");
    }
    assert!(
        witness(
            &format!("class R {{}} {GROUP}"),
            &CALL.replace("Run()", "Run(R R)"),
            "R.F",
            None
        )
        .is_err()
    );
}

const SIGNATURE: &str = "using System.Collections.Immutable; class R {} class D {} static class E {
 extension(R) { public static void F(IEnumerable<D> a, IReadOnlySet<string> b, out int n){ n=0; } } }";
const ARGUMENTS: &str = "using System.Collections.Immutable; class C {
 static void Run(ImmutableArray<D> x, HashSet<string> y, out int n) => R.F(x,y,out n); }";

#[test]
fn no_unproven_boxing_generic_substitution_or_out_conversion() {
    for f in [
        None,
        Some(ExtensionFacts {
            immutable_enumerable: false,
            ..relations()
        }),
        Some(ExtensionFacts {
            hash_set_read_only: false,
            ..relations()
        }),
    ] {
        assert!(witness(SIGNATURE, ARGUMENTS, "R.F", f).is_err());
    }
    for call in [
        ARGUMENTS.replace("Array<D>", "Array<R>"),
        ARGUMENTS.replace("Set<string>", "Set<int>"),
        ARGUMENTS.replace("out n", "n"),
        ARGUMENTS.replace("out int", "out string"),
    ] {
        assert!(
            witness(SIGNATURE, &call, "R.F", Some(relations())).is_err(),
            "{call}"
        );
    }
    assert!(witness(SIGNATURE, ARGUMENTS, "R.F", Some(relations())).is_ok());
}

const PROJECTION: &str = r#"using System.Collections.Immutable; using System.Linq;
class C {
 static void Run(IEnumerable<D> input, ImmutableArray<Item> rows, out int n) {
    var docs=input.Select(x=>new View(x)).ToImmutableArray();
    var keys=rows.Select(static row=>row.Key).ToHashSet(StringComparer.Ordinal);
    R.F(docs,keys,out n);
 } }"#;

#[test]
fn projection_requires_actual_selectors_imports_and_result_types() {
    let decls = format!(
        "{} record View(D D); record Item(string Key);",
        SIGNATURE.replace("IEnumerable<D>", "IEnumerable<View>")
    );
    let bind = |defs: &str, text: &str, f| witness(defs, text, "R.F", Some(f));
    assert!(bind(&decls, PROJECTION, relations()).is_ok());
    let guarded = decls.replace(
        "record Item(string Key);",
        "class Item { public\n#if false\nstatic\n#endif\n string Key { get; } }",
    );
    assert!(bind(&guarded, PROJECTION, relations()).is_ok());
    for condition in ["true", "FEATURE"] {
        let changed = guarded.replace("#if false", &format!("#if {condition}"));
        assert!(bind(&changed, PROJECTION, relations()).is_err());
    }
    for f in [
        ExtensionFacts {
            to_hash_set: false,
            ..relations()
        },
        ExtensionFacts {
            to_immutable_array: false,
            ..relations()
        },
        ExtensionFacts {
            immutable_select: false,
            ..relations()
        },
        ExtensionFacts {
            enumerable_select: false,
            ..relations()
        },
        ExtensionFacts {
            string_comparer_ordinal: false,
            ..relations()
        },
    ] {
        assert!(bind(&decls, PROJECTION, f).is_err());
    }
    for text in [
        PROJECTION.replace("using System.Linq;", ""),
        PROJECTION.replace(
            "using System.Linq;",
            "using System.Linq; using var = System.String;",
        ),
        PROJECTION.replace("row.Key", "row.Missing"),
        PROJECTION.replace("new View(x)", "x"),
        PROJECTION.replace("Ordinal", "Other"),
    ] {
        assert!(bind(&decls, &text, relations()).is_err(), "{text}");
    }
    let local =
        format!("{decls} static class More {{ public static int Select(this string s)=>1; }}");
    assert!(bind(&local, PROJECTION, relations()).is_err());
    assert!(
        bind(
            &local.replace("this string", "string"),
            PROJECTION,
            relations()
        )
        .is_ok()
    );
    assert!(bind(&decls, PROJECTION, relations()).is_ok());
}

#[test]
fn strict_names_alone_do_not_authorize_a_string_witness() {
    let src = Source {
        relative_path: "caller.cs",
        text: STRING_CALL,
    };
    let graph = declarations(
        &[
            Source {
                relative_path: "defs.cs",
                text: EXT,
            },
            src,
        ],
        IMPORTS,
        REFS,
    )
    .unwrap();
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .unwrap();
    let tree = parser.parse(src.text, None).unwrap();
    let i = src.text.find("x.StartsWith").unwrap();
    let mut node = tree
        .root_node()
        .named_descendant_for_byte_range(i, i + 1)
        .unwrap();
    while node.kind() != "invocation_expression" {
        node = node.parent().unwrap();
    }
    assert!(graph.extension_witness(src, node).is_err());
    assert!(
        graph
            .extension_witness(Source { text: "", ..src }, node)
            .is_err()
    );
}

#[test]
fn do_not_infer_boxing_from_source_interface_membership() {
    let defs = "interface I {} ref struct S:I {} class R {} static class E { extension(R) { public static int F(I x)=>1; } }";
    let code = "class C { static int Run(S x)=>R.F(x); }";
    assert!(witness(defs, code, "R.F", Some(relations())).is_err());
    assert!(witness(&defs.replace("F(I x)", "F(S x)"), code, "R.F", None).is_ok());
}

#[test]
fn infer_the_factory_result_in_its_own_scope_and_reject_a_changed_signature() {
    let defs = r#"using System.Collections.Immutable;
    class Model {}
    class Catalog {}
    record Row(string Key);
    record Entry(string Value);
    record View(string Value);
    class R {}
    static class Factory {
        public static Model Build(IEnumerable<string> input, Catalog? c, string? path=null, bool check=true)=>new();
    }
    static class E {
        extension(R){
            public static void Run(IEnumerable<View> views,Model model,Catalog cat,IReadOnlySet<string> keys,out int n){ n=0; }
        }
    }"#;
    let code = r#"using System.Collections.Immutable; using System.Linq;
    class C {
        static void Test(IEnumerable<Entry> input, ImmutableArray<Row> rows, Catalog cat, out int n){
            var keys=rows.Select(static row=>row.Key).ToHashSet(StringComparer.Ordinal);
            var views=input.Select(x=>new View(x.Value)).ToImmutableArray();
            var model=Factory.Build(views.Select(x=>x.Value),cat,check:false);
            R.Run(views,model,cat,keys,out n);
        }
    }"#;
    let bind = |d: &str, c: &str| witness(d, c, "R.Run", Some(relations()));
    assert!(bind(defs, code).is_ok());
    for d in [
        defs.replace("Model Build", "Catalog Build"),
        defs.replace("string? path=null", "string? path"),
        defs.replace("bool check", "bool renamed"),
        defs.replace("public static Model", "private static Model"),
        defs.replace(
            "public static Model",
            "static\n#if false\npublic\n#endif\n Model",
        ),
        defs.replace(
            "public static Model",
            "static\n#if FEATURE\npublic\n#endif\n Model",
        ),
        defs.replace("record View(string", "record View(int"),
        defs.replace("class R {}", "class R { public static void Run(){} }"),
        defs.replace(
            "Model Build",
            "Model Build(int a)=>new(); public static Model Build",
        ),
    ] {
        assert!(bind(&d, code).is_err(), "{d}");
    }
    let enabled = defs.replace(
        "public static Model",
        "static\n#if true\npublic\n#endif\n Model",
    );
    assert!(bind(&enabled, code).is_ok());
    assert!(bind(defs, &code.replace("check:false", "missing:false")).is_err());
    assert!(bind(defs, code).is_ok());
}
