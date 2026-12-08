// SPDX-License-Identifier: Apache-2.0

use super::*;
use serde_json::{Value, json};

fn project(path: &str, assembly: &str, root: &str) -> Value {
    json!({
        "path": path, "assembly": assembly, "role": "test-support",
        "include": [], "exclude": [], "references": [],
        "owner": null, "owned_test_assembly": null, "test_partition": null,
        "root_namespace": root, "namespace_exclude": [], "global_namespace_exceptions": []
    })
}

fn registry(projects: Vec<Value>) -> Value {
    json!({ "version": 1, "projects": projects, "historical_projects": [], "rule_build_inputs": [] })
}

#[test]
fn declaration_regex_keeps_repeated_and_lexically_matched_names() {
    let source =
        "Namespace Wrong;\n\t namespace\n_A..   {\r\nnamespace _A..;\n/*\nnamespace Text;\n*/";
    assert_eq!(declarations(source), ["_A..", "_A..", "Text"]);
    assert!(declarations("namespace Name /* comment */;\rnamespace CR;").is_empty());
    assert_eq!(
        declarations("\u{0085}namespace\u{00a0}A.B\u{2028}{"),
        ["A.B"]
    );
}

#[test]
fn filemap_globs_follow_the_managed_star_grammar() {
    let glob = FileMapGlob::compile("tools/**/test+*.cs").unwrap();
    for path in [
        "tools/test+.cs",
        "tools/a/b/test+One.cs",
        "tools/test+a\nb.cs",
    ] {
        assert!(glob.matches(path), "{path}");
    }
    for path in [
        "tools/a\nb/test+.cs",
        "Tools/test+.cs",
        "tools/test+/A.cs",
        "tools/test+.cs\n",
    ] {
        assert!(!glob.matches(path), "{path}");
    }
    assert!(
        FileMapGlob::compile("literal.cs")
            .unwrap()
            .matches("literal.cs")
    );
    for path in ["a//b", "../file.cs", "a/?", "a/é", "a/.", "/file.cs", "a/"] {
        assert_eq!(
            FileMapGlob::compile(path).unwrap_err(),
            format!("unsafe FILEMAP pattern: {path}")
        );
    }
}

#[test]
fn nullable_fields_must_be_present_and_objects_reject_duplicate_keys() {
    let mut input = registry(vec![project("A.csproj", "A", "Example")]);
    let projects = BTreeSet::from(["A.csproj".into()]);
    let sources = BTreeMap::new();
    assert_eq!(inspect(&input.to_string(), &projects, &sources), Ok(vec![]));
    for field in ["owner", "owned_test_assembly", "test_partition"] {
        let removed = input["projects"][0].as_object_mut().unwrap().remove(field);
        let error = inspect(&input.to_string(), &projects, &sources).unwrap_err();
        assert!(
            error.contains(&format!("missing field \u{60}{field}\u{60}")),
            "{error}"
        );
        input["projects"][0][field] = removed.unwrap();
    }
    let duplicate = input.to_string().replace(
        "\"root_namespace\":",
        r#""root_n\u0061mespace":"Other","root_namespace":"#,
    );
    let error = inspect(&duplicate, &projects, &sources).unwrap_err();
    assert!(error.contains("duplicate field"), "{error}");
    assert!(inspect("[1,[],[],[]]", &BTreeSet::new(), &sources).is_err());
}

#[test]
fn reference_order_precedes_source_coverage_and_drives_exact_input_diagnostics() {
    let actual = BTreeSet::from(["A.csproj".into(), "B.csproj".into(), "C.csproj".into()]);
    let mut a = project("A.csproj", "A", "A");
    a["references"] = json!(["C.csproj", "B.csproj"]);
    let mut b = project("B.csproj", "B", "B");
    b["include"] = json!(["B.cs"]);
    let mut c = project("C.csproj", "C", "C");
    c["include"] = json!(["C.cs"]);
    let entries = vec![b, c, a];
    assert_eq!(
        inspect(&registry(entries).to_string(), &actual, &BTreeMap::new()),
        Err("registered Compile input is absent: C.csproj: C.cs (registration Meta/engineering-projects.json)".into())
    );
}

#[test]
fn linked_owners_agree_on_exceptions_and_namespaces_before_source_findings() {
    let projects = BTreeSet::from(["A.csproj".into(), "B.csproj".into()]);
    let mut a = project("A.csproj", "A", "Example");
    a["include"] = json!(["src/**/*.cs"]);
    a["exclude"] = json!(["src/Generated.cs"]);
    a["global_namespace_exceptions"] = json!(["src/Bootstrap.cs"]);
    let mut b = project("B.csproj", "B", "Example");
    b["include"] = json!(["src/Bootstrap.cs"]);
    let sources = BTreeMap::from([
        ("src/Generated.cs".into(), vec![]),
        ("src/Bootstrap.cs".into(), vec![]),
        ("src/\u{e000}.cs".into(), vec!["Elsewhere".into()]),
        (
            "src/\u{10000}.cs".into(),
            vec!["Example".into(), "Example".into()],
        ),
    ]);
    let first = registry(vec![b.clone(), a.clone()]);
    assert_eq!(
        inspect(&first.to_string(), &projects, &sources),
        Err(
            "conflicting namespace registration for src/Bootstrap.cs: A.csproj and B.csproj".into()
        )
    );
    b["global_namespace_exceptions"] = json!(["src/Bootstrap.cs"]);
    let agreeing = registry(vec![b, a]);
    assert_eq!(
        inspect(&agreeing.to_string(), &projects, &sources),
        Ok(vec![
            "src/\u{10000}.cs: source must declare exactly one namespace".into(),
            "src/\u{e000}.cs: namespace Elsewhere does not match Example".into(),
        ])
    );
}

fn external_registry() -> Value {
    let mut product = project("src/Product.csproj", "Product", "Product");
    product["role"] = json!("production");
    product["owned_test_assembly"] = json!("Product.Tests");
    let mut local = project("tests/Local.csproj", "Local.Tests", "Local");
    local["role"] = json!("cross-cutting-test");
    local["test_partition"] = json!("tests/local");
    let mut manifest = registry(vec![product, local]);
    manifest["external_owned_tests"] = json!([{
        "path": "tests/External.csproj",
        "assembly": "product.tests",
        "test_partition": "tests/external",
        "owner": {"path": "src/Product.csproj", "assembly": "PRODUCT"}
    }]);
    manifest
}

#[test]
fn external_tests_bind_current_production_without_claiming_physical_sources() {
    let manifest = external_registry();
    let mut paths = BTreeSet::from(["src/Product.csproj".into(), "tests/Local.csproj".into()]);
    let mut sources = BTreeMap::new();
    let check =
        |manifest: &Value, paths: &BTreeSet<String>, sources: &BTreeMap<String, Vec<String>>| {
            inspect(&manifest.to_string(), paths, sources)
        };
    assert_eq!(check(&manifest, &paths, &sources), Ok(vec![]));
    paths.insert("tests/External.csproj".into());
    assert_eq!(
        check(&manifest, &paths, &sources),
        Err("unregistered engineering project: tests/External.csproj".into())
    );
    paths.remove("tests/External.csproj");
    sources.insert("tests/External.cs".into(), vec!["Product.Tests".into()]);
    assert_eq!(
        check(&manifest, &paths, &sources),
        Err("unregistered engineering source: tests/External.cs".into())
    );
    sources.clear();
    assert_eq!(check(&manifest, &paths, &sources), Ok(vec![]));

    let mut historical = manifest.clone();
    let row = historical
        .as_object_mut()
        .unwrap()
        .remove("external_owned_tests")
        .unwrap();
    let mut test = project("tests/External.csproj", "Product.Tests", "Product.Tests");
    test["role"] = json!("owned-test");
    test["owner"] = row[0]["owner"].clone();
    test["test_partition"] = row[0]["test_partition"].clone();
    test["include"] = json!(["tests/External.cs"]);
    historical["projects"].as_array_mut().unwrap().push(test);
    paths.insert("tests/External.csproj".into());
    sources.insert("tests/External.cs".into(), vec!["Product.Tests".into()]);
    assert_eq!(check(&historical, &paths, &sources), Ok(vec![]));
}

#[test]
fn external_registration_refuses_missing_wrong_or_duplicate_identities_and_recovers() {
    let manifest = external_registry();
    let paths = BTreeSet::from(["src/Product.csproj".into(), "tests/Local.csproj".into()]);
    let check = |input: &Value| inspect(&input.to_string(), &paths, &BTreeMap::new());
    for (field, value) in [
        ("path", json!("../External.csproj")),
        ("path", json!("tests/Local.csproj")),
        ("path", json!("tests/External.cs")),
        ("assembly", json!("LOCAL.TESTS")),
        ("assembly", json!("Unowned.Tests")),
        ("test_partition", json!("tests/local")),
        ("test_partition", json!(" ")),
        (
            "owner",
            json!({"path":"missing.csproj","assembly":"Product"}),
        ),
        (
            "owner",
            json!({"path":"src/Product.csproj","assembly":"Other"}),
        ),
        (
            "owner",
            json!({"path":"tests/Local.csproj","assembly":"Local.Tests"}),
        ),
        ("owner", Value::Null),
        ("owner", json!(["src/Product.csproj", "Product"])),
        (
            "owner",
            json!({"path":"src/Product.csproj","assembly":"Product","extra":true}),
        ),
        ("extra", json!(true)),
    ] {
        let mut changed = manifest.clone();
        changed["external_owned_tests"][0][field] = value;
        assert!(check(&changed).is_err(), "{changed}");
        assert_eq!(check(&manifest), Ok(vec![]));
    }
    for field in ["path", "assembly", "test_partition", "owner"] {
        let mut changed = manifest.clone();
        changed["external_owned_tests"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(check(&changed).is_err(), "{changed}");
    }
    for value in [
        Value::Null,
        json!([null]),
        json!([["a.csproj", "A", "tests", {}]]),
        json!({}),
    ] {
        let mut changed = manifest.clone();
        changed["external_owned_tests"] = value;
        assert!(check(&changed).is_err(), "{changed}");
    }
    let mut duplicate = manifest.clone();
    duplicate["external_owned_tests"]
        .as_array_mut()
        .unwrap()
        .push(manifest["external_owned_tests"][0].clone());
    assert!(check(&duplicate).is_err());
    let mut historical_only = manifest.clone();
    let product = historical_only["projects"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    historical_only["historical_projects"] = json!([product]);
    assert!(
        check(&historical_only)
            .unwrap_err()
            .contains("invalid production owner")
    );
    assert_eq!(check(&manifest), Ok(vec![]));
    let duplicate_key = manifest.to_string().replace(
        "\"external_owned_tests\":",
        "\"external_owned_tests\":[],\"external_owned_tests\":",
    );
    assert!(
        inspect(&duplicate_key, &paths, &BTreeMap::new())
            .unwrap_err()
            .contains("duplicate field")
    );
}
