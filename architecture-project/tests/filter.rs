use trureturing_architecture_project::{
    execution::{CASES, Plan},
    filter::FilterError,
};

fn count(pattern: &str) -> usize {
    Plan::from_filter(Some(pattern)).unwrap().cases().len()
}

#[test]
fn row_identity_is_not_method_identity() {
    let all = Plan::from_filter(None).unwrap();
    assert_eq!(all.cases(), CASES);
    let method =
        "StrataLint.ArchitectureTests.WorktreeCopyPolicyTests.CandidateSourceViolationsAreRejected";
    assert_eq!(count(&format!("FullyQualifiedName={method}")), 4);
    assert_eq!(count(&format!("DisplayName={method}")), 0);
    assert_eq!(count("untracked"), 1);
    assert_eq!(count("displayname~Untracked"), 2);
    let exact = format!(r#"DisplayName={method}\(state: "untracked"\)"#);
    let selected = Plan::from_filter(Some(&exact)).unwrap();
    assert_eq!(selected.cases().len(), 1);
    assert_eq!(
        selected.cases()[0].test_id,
        "cc90a105-e75e-cc5b-a8e8-5dda325f0196"
    );
    assert_eq!(count(r"DisplayName~HEAD\~1"), 1);
    assert_eq!(count(r"DisplayName~\("), 9);
    assert_eq!(count("DisplayName~···"), 1);
}

#[test]
fn operators_grouping_and_unknown_properties() {
    assert_eq!(count("worktree|D5&xyz"), 5);
    assert_eq!(count("(worktree|D5)&xyz"), 0);
    assert_eq!(
        count(" ( worktree | WORKTREE ) & displayname ~ unstaged "),
        1
    );
    assert_eq!(count("FullyQualifiedName !~ Worktree"), 48);
    assert_eq!(count("FullyQualifiedName != Worktree"), 53);
    for name in ["Name", "Source", "ClassName", "Id", "TestCategory", "Other"] {
        assert_eq!(count(&format!("{name}~strata")), 0);
        assert_eq!(count(&format!("{name}!=strata")), 53);
        assert_eq!(count(&format!("{name}!~strata&Worktree")), 5);
    }
    assert_eq!(count("worktree|worktree"), 5);
}

#[test]
fn invalid_input_cannot_be_hidden_by_a_matching_clause() {
    for s in [
        "",
        " ",
        "worktree|",
        "( )",
        "worktree & ()",
        "A=B=C|D5",
        "A=B=C|Strata",
        "(Worktree)(D5)",
        "Foo!",
        "x!~",
        "FullyQualifiedName==Foo",
        "bad)",
        "(bad",
        r"Worktree\x",
        "Worktree\\",
        "DisplayName~HEAD~1",
    ] {
        assert!(Plan::from_filter(Some(s)).is_err(), "{s:?}");
    }
    assert!(matches!(
        Plan::from_filter(Some("worktree|")),
        Err(FilterError::MissingOperand)
    ));
    let empty = Plan::from_filter(Some("Unknown=absent")).unwrap();
    assert!(empty.start().finish().is_none());
    assert_eq!(count("worktree"), 5);
}

#[test]
fn deep_filters_preserve_order_and_do_not_recurse() {
    let paired = format!("{}Strata{}", "(".repeat(30_000), ")".repeat(30_000));
    assert_eq!(Plan::from_filter(Some(&paired)).unwrap().cases(), CASES);
    let long = "Worktree|".repeat(6_000) + "Strata";
    assert_eq!(Plan::from_filter(Some(&long)).unwrap().cases(), CASES);
    assert!(Plan::from_filter(Some(&paired[1..])).is_err());
}

#[test]
fn adapter_checks_fast_filter_after_reduction() {
    for s in [
        "|(FullyQualifiedName!=a)(DisplayName!=b)",
        "( | (X!=1) (Y!=2) )",
        "|(|(X!=a)(X!=b))(Z!=c)",
        "|(X!=a)((Y!=b)|(Z!=c))",
        "|(X!=a)(Y!=b)(Z!=c)|",
    ] {
        let err = Plan::from_filter(Some(s))
            .err()
            .expect("invalid fast filter");
        assert_eq!(
            err.to_string(),
            "An error occurred while creating Fast filter."
        );
    }
    assert!(matches!(
        Plan::from_filter(Some("|(X!=a)")),
        Err(FilterError::MissingOperand)
    ));
    assert_eq!(count("(X!=a)|(Y!=b)"), 53);
    assert_eq!(count("(X!=a)(Y!=b)|"), 53);
    assert_eq!(count("|(Worktree)(D5)"), 6);
    assert_eq!(count("|(X!=a)(Y!=b)|worktree"), 53);
    assert_eq!(count("|(X!=a)(Y!=b)&(Z!=c)"), 53);
    assert_eq!(count("|(X!=a)(Y=b)"), 53);
    assert_eq!(count("&(X!=a)(Y!=b)"), 53);
}
