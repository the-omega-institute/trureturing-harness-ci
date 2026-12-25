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
