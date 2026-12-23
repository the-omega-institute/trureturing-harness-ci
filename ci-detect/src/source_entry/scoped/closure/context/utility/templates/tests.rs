use super::*;

#[test]
fn authored_names_use_source_tokens_not_generated_names() {
    let names = names::public(
        r##"
      namespace A
      section Test
      -- theorem ignored
      /- lemma missing /- nested -/ -/
      def s := r#"theorem hidden"#
      def t := s!"{f "lemma nested"}"
      private noncomputable theorem hidden
      protected lemma «x»
      theorem _root_.«has.dot»
      end
      end
      theorem y
      def y := 0
    "##,
    )
    .unwrap();
    assert_eq!(names.get("A.hidden"), Some(&false));
    assert_eq!(names.get("A.x"), Some(&true));
    assert_eq!(names.get("«has.dot»"), Some(&true));
    assert_eq!(names.get("y"), Some(&false));
    for k in ["A.ignored", "A.missing", "A.nested"] {
        assert!(!names.contains_key(k));
    }
    assert!(names::public("private theorem x /-").is_err());
    assert!(names::public("lemma x").unwrap()["x"]);
}

#[test]
fn occurrence_names_are_more_restrictive_than_source_tokens() {
    for s in ["0", "α.1.𝒜", "«字»", "«λ»", "«a.b»", "x₁", "«»"] {
        assert!(wire::name(s.into()).is_ok(), "{s}");
    }
    for s in ["01", "«α»", "字", "a.", "a..b", "λ", "Π", "𐐀"] {
        assert!(wire::name(s.into()).is_err(), "{s}");
    }
}

#[test]
fn raw_duplicate_fields_and_version_spelling_survive_projection() {
    let s = br#"{"schema_version":1.0,"inventory":[],"records":[],"registered":[]}"#;
    let value = wire::Json(s);
    assert_eq!(value.get("schema_version").unwrap().0, b"1.0");
    let v = wire::Json(br#"{"x":"a","x":"b"}"#);
    assert_eq!(v.string("x").unwrap(), "b");
    assert!(v.fields(&["x"]).is_err());
}

#[test]
fn record_selection_checks_both_addresses_and_theorem_before_fields() {
    let payload = br#"{"records":[{"key":{"theorem":"foo"}},{"key":{"theorem":"ignored"}}]}"#;
    assert!(collect::mentions(payload, "foo").unwrap());
    assert!(!collect::mentions(payload, "other").unwrap());
    let bad=br#"{"schema_version":1,"inventory":[],"registered":[],"records":[{"registration_source_path":"Reg/Other.lean","key":{"registration_module":"Reg.X","theorem":"foo"}}]}"#;
    let path = "Reg/X.lean";
    let result = collect::read(bad, path, Some("foo"));
    assert_eq!(
        result.err().as_deref(),
        Some("DTR-Evidence: missing, duplicate or unknown fields")
    );
    assert!(collect::read(bad, path, Some("other")).unwrap().is_empty());
}

#[test]
fn finite_projection_can_use_one_owner_for_two_roles() {
    let key = wire::Key {
        root: "Root".into(),
        registration_module: "Reg.X".into(),
        theorem: "T".into(),
        object_arena: "T".into(),
        catalog: "C".into(),
    };
    let hash = "1".repeat(64);
    let binding = serde_json::json!({
        "source_owner":"D5.X","source_name":"T","source_type_identity":hash,
        "telescope_size":1,"level_count":0,"coordinates":[],"coordinate_paths":[],
        "registration_identity":hash,"finite_projection":{"family_arena":"A","bridge":"B"},
        "readouts":[{"path":["body"],"state_binder":0,"scope_size":1,"scope_paths":[["body"]],"occurrence_identity":hash}]
    });
    let raw = serde_json::to_vec(&binding).unwrap();
    let rows = ["A", "B", "T", "R"].map(|name| record::Dependency {
        name: name.into(),
        owner: "D5.X".into(),
        ty: hash.clone(),
        body: String::new(),
    });
    let result = source::read(wire::Json(&raw), &key, &hash, "R", &rows).unwrap();
    assert_eq!(result.projections.len(), 4);
    assert_eq!(
        source::read(wire::Json(&raw), &key, &hash, "R", &rows[..3])
            .err()
            .as_deref(),
        Some("DTR-Evidence: missing finite source dependency")
    );
}

#[test]
fn independent_failures_are_observed_each_time() {
    use crate::source_entry::scoped::AuthenticatedModule;
    let mut out = Observations {
        emitted: HashSet::new(),
        findings: Vec::new(),
    };
    let path = "Reg/X.lean";
    let files = [(
        path.into(),
        AuthenticatedModule::duplicate_fixture(path, vec![]),
    )]
    .into();
    for _ in 0..2 {
        assert!(!out.assess(&files, path, None).unwrap());
    }
    assert_eq!(out.findings.len(), 2);
    assert!(out.findings.iter().all(|f| f.effect == Some(0)));
}
#[test]
fn material_filter_uses_the_failure_class_even_when_messages_match() {
    use crate::policy::lean_report::MaterialFault::*;
    let message = "Unable to read beyond the end of the stream.";
    for kind in [ShortRead, InvalidCount, InvalidOffset, Other] {
        let fault = super::Fault::material((kind, message.into()));
        match fault {
            super::Fault::Observe(text) => {
                assert_ne!(kind, Other);
                assert_eq!(text, message);
            }
            super::Fault::Escape(text) => {
                assert_eq!(kind, Other);
                assert_eq!(text, message);
            }
        }
    }
}
