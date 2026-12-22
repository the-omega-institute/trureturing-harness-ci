use super::*;

fn row(path: &str, body: &str, imports: &str) -> String {
    let digest = sha256_hex(body.as_bytes());
    let name = scope::module(path);
    format!(
        r#"{{"declarations": [], "imports": {imports}, "module": "{name}", "source_path": "{path}", "source_sha256": "sha256:{digest}"}}"#
    )
}

#[test]
fn checked_source_precedes_protection_and_imports() {
    let path = "D5/Main.lean";
    let source = "prelude\n";
    let scope = ReportScope::create(
        [(path, Some(source.as_bytes()))].into(),
        &["D5.Main".into()],
    )
    .unwrap();
    let valid = row(path, source, "[]");
    let digest = singleton(valid.as_bytes());
    assert_eq!(
        digest,
        "8337f9ec0aeeb6971eec15856835233048b420f413f84a358d53a43050e359a7"
    );
    let check = |s: &str, d: String| {
        let body = ReportBody {
            modules: vec![s.as_bytes()],
            protected: Some([("D5.Main".to_owned(), d)].into()),
        };
        body.rows(&scope)
    };
    assert!(check(&valid, digest).unwrap()[path].protected);
    assert_eq!(
        check(&row(path, "", "null"), String::new()).unwrap_err(),
        "Raw Lean report source hash does not match D5/Main.lean."
    );
    assert_eq!(
        check(&row(path, source, "null"), String::new()).unwrap_err(),
        "Scoped report differs from protected module: D5.Main"
    );
    let wrong = row(path, source, r#"["Init"]"#);
    assert_eq!(
        check(&wrong, singleton(wrong.as_bytes())).unwrap_err(),
        "Scoped Lean report imports do not match source for D5/Main.lean."
    );
}

#[test]
fn imports_include_implicit_init_once_unless_prelude() {
    let body = "module\nimport Z\nimport all A\npublic import Z\n";
    assert_eq!(imports::reported(body).unwrap(), ["A", "Init", "Z"]);
    assert_eq!(
        imports::reported("import Init\nimport Init").unwrap(),
        ["Init"]
    );
    assert_eq!(
        imports::reported("module /- x -/ prelude\nimport Z").unwrap(),
        ["Z"]
    );
    assert!(imports::strict("").unwrap().is_empty());
}

#[test]
fn missing_rows_wait_for_the_first_invalid_module() {
    let files = [
        ("Reg/Z.lean", Some(b"".as_slice())),
        ("D5/A.lean", Some(b"".as_slice())),
    ];
    let scope = ReportScope::create(files.into(), &["Reg.Z".into(), "D5.A".into()]).unwrap();
    let mut body = ReportBody {
        modules: vec![],
        protected: None,
    };
    assert_eq!(
        body.rows(&scope).unwrap_err(),
        "Raw Lean report is missing modules: D5/A.lean, Reg/Z.lean"
    );
    let first = row("Reg/Z.lean", "", r#"["Init"]"#);
    body.modules.push(first.as_bytes());
    body.modules.push(first.as_bytes());
    assert_eq!(
        body.rows(&scope).unwrap_err(),
        "Raw Lean report modules must be sorted and unique."
    );
}

#[test]
fn a_bad_declaration_precedes_the_next_module_and_reading_addresses_is_lazy() {
    let file = "D5/Main.lean";
    let scope =
        ReportScope::create([(file, Some(b"".as_slice()))].into(), &["D5.Main".into()]).unwrap();
    let address = format!("sha256:{}", "a".repeat(64));
    let mut element = serde_json::json!({
        "name":"x", "name_key":"ns(n0,1:x)", "kind":"theorem", "statement_id":address,
        "type_sha256":format!("{address}\n"),"axioms":["A","B"],"include_in_statement":false
    });
    let check = |declarations: Vec<serde_json::Value>, extra: bool| {
        let raw = row(file, "", r#"["Init"]"#).replacen(
            "[]",
            &serde_json::to_string(&declarations).unwrap(),
            1,
        );
        let mut modules = vec![raw.as_bytes()];
        if extra {
            modules.push(b"null");
        }
        ReportBody {
            modules,
            protected: None,
        }
        .rows(&scope)
    };
    let report = check(vec![element.clone()], false).unwrap();
    let d = &report[file].declarations[0];
    assert!(!d.include_in_statement);
    assert_eq!(d.statement_id, address);
    assert_eq!(d.axioms, ["A", "B"]);
    assert_eq!(
        check(vec![element.clone(), element.clone()], true).unwrap_err(),
        "Raw Lean report declarations must be sorted and unique."
    );
    element["type_sha256"] = serde_json::json!("bad");
    element["statement_id"] = serde_json::Value::Null;
    assert_eq!(
        check(vec![element], true).unwrap_err(),
        "Raw Lean report field statement_id must be a string."
    );
}

#[test]
fn templates_and_registration_errors_distinguish_absence_from_empty_values() {
    let file = "D5/Main.lean";
    let scope =
        ReportScope::create([(file, Some(b"".as_slice()))].into(), &["D5.Main".into()]).unwrap();
    let read = |s: &str| {
        ReportBody {
            modules: vec![s.as_bytes()],
            protected: None,
        }
        .rows(&scope)
        .unwrap()
        .swap_remove(file)
        .unwrap()
    };
    let raw = row(file, "", r#"["Init"]"#);
    let plain = read(&raw);
    assert!(
        plain.information_templates.is_none() && plain.information_registration_errors.is_none()
    );
    let with = read(&raw.replacen(
        r#""module":"#,
        r#""information_registration_errors": [], "information_templates": null, "module":"#,
        1,
    ));
    assert_eq!(with.information_templates.unwrap(), b"null");
    assert!(with.information_registration_errors.unwrap().is_empty());
}
