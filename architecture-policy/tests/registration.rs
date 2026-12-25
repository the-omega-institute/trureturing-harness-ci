//! In-memory selections and inert data. No Git, SDK, child process or report.
use architecture_policy::{
    FailureKind, File, Observation, Outcome,
    registration::{Inputs, METHODS, evaluate},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const MANIFEST: &str = "Meta/engineering-projects.json";
const SCRIPT: &str = "tools/tests/StrataLint.ScriptTests/StrataLint.ScriptTests.csproj";
const PROOF_ONE: &str = "tools/tests/BannedApiCompileFailProof/BannedApiCompileFailProof.csproj";
const PROOF_TWO: &str = "tools/tests/CompileFailProof/CompileFailProof.csproj";

fn project(path: &str, name: &str, role: &str) -> Value {
    json!({
        "path":path,"assembly":name,"role":role,"include":["src/**/*.cs"],"exclude":[],
        "root_namespace":"Unit.Tests","namespace_exclude":[],"global_namespace_exceptions":[],
        "owner":null,"owned_test_assembly":null,"test_partition":null,"references":[]
    })
}
fn sample() -> Value {
    let mut product = project("P.csproj", "Product", "production");
    product["owned_test_assembly"] = json!("Product.Tests");
    let mut test = project("T.csproj", "Product.Tests", "owned-test");
    test["owner"] = json!({"path":"P.csproj","assembly":"PRODUCT"});
    test["test_partition"] = json!("test");
    test["references"] = json!(["P.csproj"]);
    let mut script = project(SCRIPT, "Script", "cross-cutting-test");
    script["test_partition"] = json!("script");
    json!({
        "version":1,"rule_build_inputs":[],"historical_projects":[],
        "projects":[product,test,script,
            project(PROOF_TWO,"Second","compile-fail-proof"),
            project(PROOF_ONE,"First","compile-fail-proof")]
    })
}

struct Fixture {
    root: tempfile::TempDir,
    paths: Vec<(String, PathBuf)>,
}
impl Fixture {
    fn new(m: &Value) -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("Meta")).unwrap();
        let mut paths = vec![(MANIFEST.into(), root.path().join(MANIFEST))];
        for p in m["projects"].as_array().unwrap() {
            let name = p["path"].as_str().unwrap();
            let path = root.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "<Project/>").unwrap();
            paths.push((name.to_owned(), path));
        }
        let fixture = Self { root, paths };
        fixture.write(m);
        fixture
    }
    fn write(&self, m: &Value) {
        fs::write(&self.paths[0].1, m.to_string()).unwrap()
    }
    fn files(&self) -> Vec<File<'_>> {
        self.paths.iter().map(|(p, f)| file(p, f)).collect()
    }
    fn run(&self) -> [Observation; 3] {
        evaluate(Inputs {
            checkout: self.root.path(),
            files: &self.files(),
            registered_sources: &[],
        })
    }
}
fn file<'a>(relative_path: &'a str, full_path: &'a Path) -> File<'a> {
    File {
        relative_path,
        full_path,
    }
}
fn failure(o: &Observation, expected: FailureKind) -> &str {
    let Outcome::Failed { kind, message } = &o.outcome else {
        panic!("{} passed", o.display_name)
    };
    assert_eq!(*kind, expected, "{message}");
    message
}
fn passes(rows: &[Observation]) {
    for o in rows {
        assert_eq!(o.outcome, Outcome::Passed, "{}", o.display_name)
    }
}

#[test]
fn original_identities_and_independent_execution() {
    let f = Fixture::new(&sample());
    let files = f.files();
    let inputs = Inputs {
        checkout: f.root.path(),
        files: &files,
        registered_sources: &[],
    };
    let rows = evaluate(inputs);
    passes(&rows);
    for ((row,method),(id,name)) in rows.iter().zip(METHODS).zip([
        ("13c72fc9-998a-ff41-3611-4a66c5939242","DependencyDirectionTests.RegisteredProgramCompileInputsExcludeBlueprintDefinitions"),
        ("32dca3ad-29ce-953b-d5e3-331113ef3054","EngineeringProjectRegistrationTests.RepositoryRegistrationKeepsScriptCiExclusionAndBothProofProjects"),
        ("03df5c62-d98c-e5f7-d4c6-b72a72040aff","TestProjectTopologyPolicyTests.CurrentRepositoryTopologyContainsKnownDebtAndOwnedPairs")
    ]){
        assert_eq!(row.test_id,id);
        assert_eq!(row.assembly,"StrataLint.ArchitectureTests");
        assert_eq!(row.display_name,format!("StrataLint.ArchitectureTests.{name}"));
        assert_eq!(*row,method.execute(inputs));
    }
}

#[test]
fn selection_precedence_distinguishes_project_lookup_from_enumeration() {
    let f = Fixture::new(&sample());
    let issued = f.root.path().join("issued.xml");
    fs::write(
        &issued,
        "<Project><Compile Include='Blueprint.cs'/></Project>",
    )
    .unwrap();
    let missing = f.root.path().join("missing");
    let registered = [file("P.csproj", &issued), file(MANIFEST, &missing)];
    let files = f.files();
    let inputs = Inputs {
        checkout: f.root.path(),
        files: &files,
        registered_sources: &registered,
    };
    let rows = evaluate(inputs);
    assert_eq!(
        failure(&rows[0], FailureKind::Assertion),
        "Assert.DoesNotContain() Failure: Filter matched in collection\n             ↓ (pos 0)\nCollection: [<Compile Include=\"Blueprint.cs\" />]"
    );
    passes(&rows[1..]);
    let mut incomplete = files.clone();
    incomplete.remove(1);
    let rows = evaluate(Inputs {
        files: &incomplete,
        ..inputs
    });
    assert_eq!(
        failure(&rows[0], FailureKind::UnsupportedSyntax),
        "registered engineering project is absent: P.csproj"
    );
    passes(&rows[1..]);
    let registered = [
        file("src/other.cs", &missing),
        file("ignored.csx", &missing),
    ];
    let rows = evaluate(Inputs {
        registered_sources: &registered,
        ..inputs
    });
    passes(&rows[..1]);
    for row in &rows[1..] {
        assert!(failure(row, FailureKind::InvalidOperation).contains("missing"))
    }
    fs::write(&missing, "").unwrap();
    passes(&evaluate(Inputs {
        registered_sources: &registered,
        ..inputs
    }));
}

#[test]
fn all_registration_failures_precede_xml_and_each_execution_reopens_inputs() {
    let mut m = sample();
    let f = Fixture::new(&m);
    fs::write(&f.paths[1].1, "<?xmlversion='1.0'?><Project/>").unwrap();
    for n in [0, 1] {
        m["projects"][n]["include"] = json!(["Blueprint/**/*.cs"])
    }
    f.write(&m);
    let rows = f.run();
    let msg = failure(&rows[0], FailureKind::Assertion);
    assert!(msg.starts_with("Assert.All() Failure: 2 out of 5 items"));
    assert!(msg.contains("[0]: Item:  EngineeringProjectRegistration { Path = P.csproj"));
    assert!(msg.contains("[1]: Item:  EngineeringProjectRegistration { Path = T.csproj"));
    passes(&rows[1..]);
    f.write(&sample());
    failure(&f.run()[0], FailureKind::UnsupportedSyntax);
    fs::write(&f.paths[1].1, "<Project/>").unwrap();
    passes(&f.run());
}

#[test]
fn compile_uses_unqualified_names_and_decoded_ordinal_substrings() {
    let mut m = sample();
    m["projects"][0]["include"] = json!(["blueprint/*.cs", "src/Blueprint/**/*.cs"]);
    let f = Fixture::new(&m);
    let p = &f.paths[1].1;
    fs::write(p,r#"<Project xmlns:p="urn:p"><Compile p:Include="Blueprint"/><p:Compile Include="Blueprint"/><Compile Include="blueprint.cs"/><Compile Remove="Blueprint"/></Project>"#).unwrap();
    passes(&f.run());
    fs::write(p,r#"<Project xmlns:p="urn:p"><Compile p:Include="Blueprint"/><Compile Include="p&apos;s&amp;B&#108;ueprint"/></Project>"#).unwrap();
    assert_eq!(
        failure(&f.run()[0], FailureKind::Assertion),
        concat!(
            "Assert.DoesNotContain() Failure: Filter matched in collection\n",
            "                                                                ↓ (pos 1)\n",
            "Collection: [<Compile p:Include=\"Blueprint\" xmlns:p=\"urn:p\" />, <Compile Include=\"p's&amp;Blueprint\" />]"
        )
    );
}

#[test]
fn role_first_then_sorted_proof_projects() {
    let mut m = sample();
    let f = Fixture::new(&m);
    m["projects"][2]["role"] = json!("test-support");
    m["projects"][2]["test_partition"] = Value::Null;
    m["projects"][3]["role"] = json!("test-support");
    f.write(&m);
    assert_eq!(
        failure(&f.run()[1], FailureKind::Assertion),
        "Assert.Equal() Failure: Strings differ\n           ↓ (pos 0)\nExpected: \"cross-cutting-test\"\nActual:   \"test-support\"\n           ↑ (pos 0)"
    );
    m["projects"][2] = sample()["projects"][2].take();
    f.write(&m);
    let rows = f.run();
    let diagnostic = failure(&rows[1], FailureKind::Assertion);
    assert!(diagnostic.contains("↓ (pos 1)"));
    assert!(
        diagnostic
            .contains("Actual:   ArrayWhereSelectIterator<TestProjectTopologyProject, string> [")
    );
    passes(&rows[2..]);
    f.write(&sample());
    passes(&f.run());
}

#[test]
fn all_six_debt_kinds_can_disqualify_an_owned_pair() {
    for kind in [
        "duplicate",
        "missing",
        "orphan",
        "expected",
        "extra",
        "cross",
    ] {
        let mut m = sample();
        let mut other = project("Q.csproj", "Other", "production");
        other["owned_test_assembly"] = json!("Other.Tests");
        match kind {
            "duplicate" => other["assembly"] = json!("product"),
            "missing" => m["projects"][0]["owned_test_assembly"] = json!("Different.Tests"),
            "orphan" => m["projects"][1]["owner"]["assembly"] = json!("Wrong"),
            "expected" => m["projects"][1]["references"] = json!([]),
            "extra" => m["projects"][1]["references"] = json!(["P.csproj", "Q.csproj"]),
            "cross" => m["projects"][2]["references"] = json!(["T.csproj"]),
            _ => unreachable!(),
        }
        m["projects"].as_array_mut().unwrap().push(other);
        let f = Fixture::new(&m);
        let rows = f.run();
        passes(&rows[..2]);
        assert!(
            failure(&rows[2], FailureKind::Assertion)
                .starts_with("Assert.Contains() Failure: Filter not matched in collection"),
            "{kind}"
        );
    }
}

#[test]
fn unrelated_debt_is_allowed_and_external_tests_do_not_create_local_pairs() {
    let mut m = sample();
    let mut other = project("Q.csproj", "Other", "production");
    other["owned_test_assembly"] = json!("Other.Tests");
    m["projects"].as_array_mut().unwrap().push(other);
    let f = Fixture::new(&m);
    passes(&f.run());
    m["external_owned_tests"] = json!([{"path":"Elsewhere.csproj","assembly":"other.tests","test_partition":"elsewhere","owner":{"path":"Q.csproj","assembly":"OTHER"}}]);
    f.write(&m);
    passes(&f.run());
    m["projects"][1]["role"] = json!("cross-cutting-test");
    m["projects"][1]["owner"] = Value::Null;
    f.write(&m);
    assert_eq!(
        failure(&f.run()[2], FailureKind::Assertion),
        "Assert.Contains() Failure: Filter not matched in collection\nCollection: []"
    );
    m["external_owned_tests"][0]["owner"]["assembly"] = json!("Bogus");
    f.write(&m);
    for row in f.run() {
        assert_eq!(
            failure(&row, FailureKind::UnsupportedSyntax),
            "invalid production owner for external owned test: Elsewhere.csproj"
        )
    }
}

#[test]
fn invalid_shapes_graphs_and_exact_inputs_fail_closed_then_recover() {
    let f = Fixture::new(&sample());
    for case in [
        "unknown",
        "missing",
        "historical",
        "cycle",
        "reference",
        "exact",
        "pattern",
        "duplicate",
        "partition",
        "namespace",
        "input",
        "owner",
    ] {
        let mut m = sample();
        match case {
            "unknown" => m["projects"][0]["extra"] = json!(true),
            "missing" => {
                m["projects"][0].as_object_mut().unwrap().remove("owner");
            }
            "historical" => m["historical_projects"] = json!([m["projects"][0]]),
            "cycle" => m["projects"][0]["references"] = json!(["T.csproj"]),
            "reference" => m["projects"][1]["references"] = json!(["missing.csproj"]),
            "exact" => m["projects"][0]["include"] = json!(["Blueprint/missing.cs"]),
            "pattern" => m["projects"][0]["include"] = json!(["../*.cs"]),
            "duplicate" => m["projects"][3]["assembly"] = json!("Product"),
            "partition" => m["projects"][1]["test_partition"] = json!("script"),
            "namespace" => m["projects"][0]["root_namespace"] = json!("Bad.1"),
            "input" => m["rule_build_inputs"] = json!(["x", "x"]),
            "owner" => m["projects"][1]["owner"] = json!(["P.csproj", "Product"]),
            _ => unreachable!(),
        }
        f.write(&m);
        for row in f.run() {
            assert!(
                !failure(&row, FailureKind::UnsupportedSyntax).is_empty(),
                "{case}"
            )
        }
    }
    fs::write(
        &f.paths[0].1,
        sample().to_string().replacen('{', "{\"version\":1,", 1),
    )
    .unwrap();
    for row in f.run() {
        failure(&row, FailureKind::UnsupportedSyntax);
    }
    f.write(&sample());
    passes(&f.run());
}

#[test]
fn a_duplicate_manifest_precedes_schema_errors_and_is_never_collapsed() {
    let f = Fixture::new(&sample());
    let mut files = f.files();
    files.push(files[0]);
    let inputs = Inputs {
        checkout: f.root.path(),
        files: &files,
        registered_sources: &[],
    };
    for row in evaluate(inputs) {
        assert_eq!(
            failure(&row, FailureKind::InvalidOperation),
            "Sequence contains more than one matching element"
        );
    }
    fs::write(&f.paths[0].1, "{").unwrap();
    for row in evaluate(inputs) {
        failure(&row, FailureKind::InvalidOperation);
    }
    f.write(&sample());
    passes(&f.run());
}

#[test]
fn compile_namespace_reset_preserves_project_order_and_recovers() {
    let f = Fixture::new(&sample());
    let first = &f.paths[1].1;
    let next = &f.paths[2].1;
    fs::write(next, "<broken").unwrap();
    for xml in [
        r#"<Project><Compile xmlns="" Include="Blueprint/file.cs"/></Project>"#,
        r#"<Project xmlns="urn:p"><Compile xmlns="" Include="Blueprint/file.cs"/></Project>"#,
    ] {
        fs::write(first, xml).unwrap();
        let rows = f.run();
        assert_eq!(
            failure(&rows[0], FailureKind::Assertion),
            concat!(
                "Assert.DoesNotContain() Failure: Filter matched in collection\n",
                "             ↓ (pos 0)\n",
                "Collection: [<Compile xmlns=\"\" Include=\"Blueprint/file.cs\" />]"
            )
        );
        passes(&rows[1..]);
    }
    fs::write(
        first,
        r#"<Project xmlns="urn:p"><Compile Include="Blueprint"/></Project>"#,
    )
    .unwrap();
    failure(&f.run()[0], FailureKind::UnsupportedSyntax);
    fs::write(next, "<Project/>").unwrap();
    passes(&f.run());
    fs::write(first, r#"<Project xmlns="urn:p"><ItemGroup xmlns=""><Compile Include="Blueprint"/></ItemGroup></Project>"#).unwrap();
    assert!(
        failure(&f.run()[0], FailureKind::Assertion)
            .ends_with(r#"[<Compile Include="Blueprint" />]"#)
    );
}

#[test]
fn compile_loads_the_entire_document_before_testing_includes() {
    let f = Fixture::new(&sample());
    let p = &f.paths[1].1;
    for space in ["bad", "DEFAULT", "", "\u{a0}preserve"] {
        for include in ["Good", "Blueprint"] {
            fs::write(p, format!(r#"<Project><Compile Include="{include}"/><ItemGroup xml:space="{space}"/></Project>"#)).unwrap();
            let rows = f.run();
            assert!(failure(&rows[0], FailureKind::UnsupportedSyntax).contains("xml:space"));
            passes(&rows[1..]);
        }
    }
    fs::write(p, r#"<Project xml:space=" default "><ItemGroup xml:space="&#x9;preserve&#xA;"/><Compile space="bad"/></Project>"#).unwrap();
    passes(&f.run());
}

#[test]
fn compile_diagnostics_retain_explicit_namespace_order_and_indentation() {
    let f = Fixture::new(&sample());
    for (xml, rendered) in [
        (
            r#"<Compile xmlns:p='urn:test' Include='Blueprint'/>"#,
            r#"<Compile xmlns:p="urn:test" Include="Blueprint" />"#,
        ),
        (
            r#"<Compile xmlns:q='urn:y' q:b='x' Include='Blueprint'/>"#,
            r#"<Compile xmlns:q="urn:y" q:b="x" Include="Blueprint" />"#,
        ),
        (
            r#"<Compile Include='Blueprint' xmlns:q='urn:q' q:x='a'/>"#,
            r#"<Compile Include="Blueprint" xmlns:q="urn:q" q:x="a" />"#,
        ),
        (
            "<Compile Include='Blueprint'><Link>Path</Link></Compile>",
            "<Compile Include=\"Blueprint\">\n  <Link>Path</Link>\n</Compile>",
        ),
        (
            "<Compile Include='Blueprint'> <Link>c&lt;d</Link> </Compile>",
            "<Compile Include=\"Blueprint\">\n  <Link>c&lt;d</Link>\n</Compile>",
        ),
        (
            "<Compile Include='Blueprint' xml:space='preserve'>   </Compile>",
            "<Compile Include=\"Blueprint\" xml:space=\"preserve\">   </Compile>",
        ),
    ] {
        fs::write(&f.paths[1].1, format!("<Project>{xml}</Project>")).unwrap();
        assert_eq!(
            failure(&f.run()[0], FailureKind::Assertion),
            format!(
                "Assert.DoesNotContain() Failure: Filter matched in collection\n             ↓ (pos 0)\nCollection: [{rendered}]"
            )
        );
    }
}

#[test]
fn topology_uses_simple_ordinal_casing_for_ownership_and_duplicate_debt() {
    for (lower, upper) in [
        ('ᾀ', 'ᾈ'),
        ('ᾗ', 'ᾟ'),
        ('ᾠ', 'ᾨ'),
        ('ᾳ', 'ᾼ'),
        ('ῃ', 'ῌ'),
        ('ῳ', 'ῼ'),
    ] {
        let mut m = sample();
        m["projects"][0]["assembly"] = json!(upper);
        m["projects"][1]["owner"]["assembly"] = json!(lower);
        let f = Fixture::new(&m);
        passes(&f.run());
        m["projects"][0]["assembly"] = json!(lower);
        let mut other = project("Q.csproj", &upper.to_string(), "production");
        other["owned_test_assembly"] = json!("Other.Tests");
        m["projects"].as_array_mut().unwrap().push(other);
        let duplicate = Fixture::new(&m);
        let rows = duplicate.run();
        passes(&rows[..2]);
        assert_eq!(
            failure(&rows[2], FailureKind::Assertion),
            format!(
                "Assert.Contains() Failure: Filter not matched in collection\nCollection: [Tuple (\"Product.Tests\", \"{lower}\")]"
            )
        );
        m["projects"][5]["assembly"] = json!("Other");
        duplicate.write(&m);
        passes(&duplicate.run());
    }
    for (left, right) in [
        ("ß", "SS"),
        ("ᾀ", "ἈΙ"),
        ("ı", "I"),
        ("ſ", "S"),
        ("\u{16ebb}", "\u{16ea0}"),
        ("\u{16ed3}", "\u{16eb8}"),
    ] {
        let mut m = sample();
        m["projects"][0]["assembly"] = json!(left);
        m["projects"][1]["owner"]["assembly"] = json!(right);
        failure(&Fixture::new(&m).run()[2], FailureKind::Assertion);
    }
}

#[test]
fn prefixed_empty_namespace_fails_project_load_before_compile_and_later_projects() {
    let f = Fixture::new(&sample());
    let first = &f.paths[1].1;
    let second = &f.paths[2].1;
    fs::write(second, "<broken").unwrap();
    for xml in [
        r#"<Project xmlns:q=""><Compile /></Project>"#,
        r#"<Project xmlns:q=""><Compile q:Include="Blueprint"/></Project>"#,
        r#"<Project xmlns:q=""><q:Compile Include="Blueprint"/></Project>"#,
        r#"<Project><Compile Include="Blueprint"/><ItemGroup xmlns:q=""/></Project>"#,
        r#"<Project xmlns:q="urn:p"><ItemGroup xmlns:q = ''/></Project>"#,
    ] {
        fs::write(first, xml).unwrap();
        let rows = f.run();
        let message = failure(&rows[0], FailureKind::UnsupportedSyntax);
        assert!(
            message.starts_with(&format!("{}:", first.display())),
            "{message}"
        );
        assert!(
            message.contains("Invalid namespace declaration"),
            "{message}"
        );
        passes(&rows[1..]);
    }
    fs::write(first, r#"<Project xmlns=""><!-- xmlns:q="" --><Compile xmlns:q="urn:p" q:Include="Blueprint"/></Project>"#).unwrap();
    assert!(
        failure(&f.run()[0], FailureKind::UnsupportedSyntax)
            .starts_with(&format!("{}:", second.display()))
    );
    fs::write(second, "<Project/>").unwrap();
    passes(&f.run());
}

#[test]
fn compile_diagnostics_keep_adjacent_cdata_text_and_character_references() {
    let f = Fixture::new(&sample());
    for (input, output) in [
        ("<![CDATA[X]]>A", "<![CDATA[X]]>A"),
        ("A<![CDATA[X]]>", "A<![CDATA[X]]>"),
        (
            "A&amp;&#x42;<![CDATA[<&]]>&lt;C",
            "A&amp;B<![CDATA[<&]]>&lt;C",
        ),
        (
            "<![CDATA[X]]><![CDATA[Y]]>A<![CDATA[Z]]>",
            "<![CDATA[X]]><![CDATA[Y]]>A<![CDATA[Z]]>",
        ),
        ("<![CDATA[]]>A", "<![CDATA[]]>A"),
        ("<![CDATA[x\r\ny]]>é&amp;🦀", "<![CDATA[x\ny]]>é&amp;🦀"),
        (
            r#"<Child xmlns="urn:child" name="X"/>"#,
            "\n    <Child xmlns=\"urn:child\" name=\"X\" />\n  ",
        ),
        (
            "<![CDATA[X]]>A<Child/>B<![CDATA[Y]]>",
            "<![CDATA[X]]>A<Child />B<![CDATA[Y]]>",
        ),
    ] {
        fs::write(
            &f.paths[1].1,
            format!(
                r#"<Project><Compile Include="Blueprint"><Link>{input}</Link></Compile></Project>"#
            ),
        )
        .unwrap();
        assert_eq!(
            failure(&f.run()[0], FailureKind::Assertion),
            format!(
                "Assert.DoesNotContain() Failure: Filter matched in collection\n             ↓ (pos 0)\nCollection: [<Compile Include=\"Blueprint\">\n  <Link>{output}</Link>\n</Compile>]"
            )
        );
    }
}

#[test]
fn compile_diagnostics_use_detached_element_prefixes_and_binding_order() {
    let f = Fixture::new(&sample());
    for (xml, rendered) in [
        (
            r#"<Project xmlns:q="urn:p" xmlns:p="urn:q"><Compile Include="Blueprint" q:y="a" p:x="b"/></Project>"#,
            r#"<Compile Include="Blueprint" q:y="a" p:x="b" xmlns:p="urn:q" xmlns:q="urn:p" />"#,
        ),
        (
            r#"<Project xmlns:q="urn:p" xmlns:p="urn:p"><Compile Include="Blueprint" q:y="a" p:x="b"/></Project>"#,
            r#"<Compile Include="Blueprint" q:y="a" q:x="b" xmlns:q="urn:p" />"#,
        ),
        (
            r#"<Project><Compile xmlns:p="urn:p" Include="Blueprint" p:y="a" xmlns:q="urn:p" p:x="b"/></Project>"#,
            r#"<Compile xmlns:p="urn:p" Include="Blueprint" q:y="a" xmlns:q="urn:p" q:x="b" />"#,
        ),
    ] {
        fs::write(&f.paths[1].1, xml).unwrap();
        assert_eq!(
            failure(&f.run()[0], FailureKind::Assertion),
            format!(
                "Assert.DoesNotContain() Failure: Filter matched in collection\n             ↓ (pos 0)\nCollection: [{rendered}]"
            )
        );
    }
}

#[test]
fn compile_reuses_the_project_readers_initial_probe_and_name_checks() {
    let f = Fixture::new(&sample());
    let p = &f.paths[1].1;
    for (prefix, valid) in [
        ("<?xmlא?>", false),
        ("\u{feff}<?xmlא?>", true),
        ("<?xml一?>", true),
        ("<?a、?>", false),
    ] {
        for include in ["Good", "Blueprint"] {
            fs::write(
                p,
                format!(r#"{prefix}<Project><Compile Include="{include}"/></Project>"#),
            )
            .unwrap();
            let rows = f.run();
            if !valid {
                failure(&rows[0], FailureKind::UnsupportedSyntax);
            } else if include == "Blueprint" {
                failure(&rows[0], FailureKind::Assertion);
            } else {
                passes(&rows);
            }
            passes(&rows[1..]);
        }
    }
    fs::write(p, "<Project/>").unwrap();
    passes(&f.run());
}

#[test]
fn qualified_xmlns_never_hides_an_unqualified_compile() {
    let f = Fixture::new(&sample());
    let p = &f.paths[1].1;
    let forbidden = r#"<ItemGroup><Compile Include="Blueprint/X.cs" /></ItemGroup>"#;
    for attr in ["q:other", "q:xmlns", "q:other", "xml:xmlns"] {
        fs::write(
            p,
            format!(r#"<Project xmlns:q="urn:q" {attr}="urn:value">{forbidden}</Project>"#),
        )
        .unwrap();
        let rows = f.run();
        assert!(failure(&rows[0], FailureKind::Assertion).contains("Blueprint/X.cs"));
        passes(&rows[1..]);
    }
    for xml in [
        r#"<Project xmlns="urn:default" xmlns:q="urn:q" q:xmlns=""><Compile Include="Blueprint/X.cs"/></Project>"#,
        r#"<Project><xml:Compile Include="Blueprint/X.cs"/><_xml_Compile Include="Blueprint/X.cs"/></Project>"#,
        r#"<Project><Compile xml:Include="Blueprint" q:xmlns="urn:value" xmlns:q="urn:q"/></Project>"#,
    ] {
        fs::write(p, xml).unwrap();
        passes(&f.run());
    }
    fs::write(p, r#"<Project xmlns:q="urn:q"><Compile q:xmlns="v" q:_xmlns="w" Include="Blueprint"><xml:part/><_xml_part/></Compile></Project>"#).unwrap();
    let rows = f.run();
    let msg = failure(&rows[0], FailureKind::Assertion);
    for item in [
        r#"q:xmlns="v""#,
        r#"q:_xmlns="w""#,
        "<xml:part />",
        "<_xml_part />",
    ] {
        assert!(msg.contains(item), "{msg}");
    }
    passes(&rows[1..]);
    fs::write(p, "<Project/>").unwrap();
    passes(&f.run());
}

#[test]
fn invalid_namespaces_in_the_same_document_precede_forbidden_compile() {
    let f = Fixture::new(&sample());
    let p = &f.paths[1].1;
    for attrs in [
        r#"xmlns="" xmlns="""#,
        r#"xmlns:xml="http://www.w3.org/XML/1998/namespace" xmlns:xml="http://www.w3.org/XML/1998/namespace""#,
        r#"xmlns:xmlns="urn:invalid""#,
        r#"q:xmlns="urn:value""#,
    ] {
        for include in ["Good", "Blueprint"] {
            fs::write(
                p,
                format!(r#"<Project><Compile Include="{include}"/><x {attrs}/></Project>"#),
            )
            .unwrap();
            let rows = f.run();
            failure(&rows[0], FailureKind::UnsupportedSyntax);
            passes(&rows[1..]);
        }
    }
    fs::write(p, "<Project><xml:part/></Project>").unwrap();
    passes(&f.run());
}

#[test]
fn implicit_xmlns_elements_do_not_hide_or_create_compile_violations() {
    let f = Fixture::new(&sample());
    let p = &f.paths[1].1;
    for child in [
        "<xmlns:part/>",
        r#"<xmlns:Compile Include="Blueprint"/>"#,
        r#"<_xmlns_Compile Include="Blueprint"/>"#,
        r#"<xmlns:part xmlns="urn:default"><xmlns:Compile Include="Blueprint"/></xmlns:part>"#,
    ] {
        fs::write(p, format!("<Project>{child}</Project>")).unwrap();
        passes(&f.run());
    }
    let forbidden = r#"<Compile Include="Blueprint/X.cs"/>"#;
    for sibling in [
        "",
        "<xmlns:part/>",
        r#"<xmlns:Compile Include="Blueprint"/>"#,
    ] {
        fs::write(p, format!("<Project>{forbidden}{sibling}</Project>")).unwrap();
        let rows = f.run();
        let message = failure(&rows[0], FailureKind::Assertion);
        assert!(message.contains("Blueprint/X.cs"));
        assert!(!message.contains("xmlns:"));
        passes(&rows[1..]);
    }
    fs::write(
        p,
        format!(r#"<Project>{forbidden}<x xmlns:xmlns="urn:x"/></Project>"#),
    )
    .unwrap();
    failure(&f.run()[0], FailureKind::UnsupportedSyntax);
    fs::write(p, "<Project/>").unwrap();
    passes(&f.run());
}

#[test]
fn unprintable_compile_subtree_keeps_the_assertion_without_exposing_its_contents() {
    let f = Fixture::new(&sample());
    let p = &f.paths[1].1;
    fs::write(p, r#"<Project><Compile Include="Blueprint/X.cs"><Link>before</Link><xmlns:part>private-fixture-text</xmlns:part></Compile></Project>"#).unwrap();
    let rows = f.run();
    let message = failure(&rows[0], FailureKind::Assertion);
    assert!(message.contains("TargetInvocationException"));
    assert!(!message.contains("private-fixture-text"));
    assert!(!message.contains("<Link>before"));
    passes(&rows[1..]);
    fs::write(p, "<Project/>").unwrap();
    passes(&f.run());
}
