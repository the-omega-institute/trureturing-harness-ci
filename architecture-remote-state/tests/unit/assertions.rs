use super::*;

#[test]
fn original_assertions_stop_at_the_first_failure() {
    let source = "RunGit(RepositoryLayout.FindRoot(), \"fetch\");";
    let hits = inspect("Test.cs", source);
    let expected = Some((1, Detail::Operation("git fetch")));
    assert_eq!(compare("Test.cs", &hits, expected), Ok(()));
    let error = |path: &str, input: &[Finding], expect| {
        let (kind, message) = compare(path, input, expect).unwrap_err();
        assert_eq!(kind, FailureKind::Assertion);
        message
    };
    assert!(error("Test.cs", &[], expected).contains("Assert.Single()"));
    assert!(error("Other.cs", &[hits[0].clone(), hits[0].clone()], expected).contains("2 items"));
    assert!(error("Other.cs", &hits, expected).contains("Actual: Test.cs:1"));
    let detail = Some((8, Detail::Operation("git pull")));
    assert!(error("Test.cs", &hits, detail).contains("Expected: Test.cs:8"));
    assert!(
        error("Test.cs", &hits, Some((1, Detail::Operation("git pull"))))
            .contains("Actual: git fetch")
    );
    assert!(
        error(
            "Test.cs",
            &hits,
            Some((1, Detail::Message("not head or base")))
        )
        .contains("Assert.Contains()")
    );
    assert_eq!(
        compare(
            "Test.cs",
            &hits,
            Some((1, Detail::Message("contacts a repository")))
        ),
        Ok(())
    );
    assert!(error("Test.cs", &hits, None).contains("Test.cs:1: git fetch"));
}

#[test]
fn sub_in_the_parser_view_keeps_literal_offsets_and_values() {
    let source = "#if\x1atrue\nclass T { string π = \"a\x1ab\"; }\n#endif";
    let tree = syntax::parse(source).unwrap();
    let mut values = Vec::new();
    syntax::walk(tree.root_node(), |node| {
        if let Some(value) = syntax::literal(source, node) {
            values.push((node.start_byte(), value));
        }
    });
    assert_eq!(values, [(source.find('"').unwrap(), "a\x1ab".to_owned())]);
}

#[test]
fn raw_literal_decoding_retains_blank_lines_and_exact_surplus_whitespace() {
    let source = "class C { string s = \"\"\" \n \n \t\x1aa\n \t \n\n \t\"\"\"; }";
    let tree = syntax::parse(source).unwrap();
    let mut values = Vec::new();
    syntax::walk(tree.root_node(), |node| {
        if let Some(value) = syntax::literal(source, node) {
            values.push(value);
        }
    });
    assert_eq!(values, ["\n\x1aa\n \n"]);
}

#[test]
fn raw_indentation_error_keeps_the_recovered_literal_token() {
    let source = "class T { string v = \"\"\"\n\x1afetch\n \"\"\"; }";
    let tree = syntax::parse(source).unwrap();
    let mut tokens = Vec::new();
    syntax::walk(tree.root_node(), |node| {
        if node.kind() == "raw_string_literal" {
            tokens.push(syntax::literal(source, node).unwrap());
        }
    });
    assert_eq!(tokens, ["\n\x1afetch\n \"\"\""]);
}
