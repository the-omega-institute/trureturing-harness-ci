use architecture_remote_state::{
    CASES, FailureKind, Finding, Outcome, WORKTREE, evaluate, inspect,
};
use std::{collections::HashSet, fs};

fn method(body: &str) -> Vec<Finding> {
    inspect(
        "Test.cs",
        &format!(
            "class T {{ void M() {{\nvar checkout = TestRepositoryLayout.FindRoot();\n{body}\n}} }}"
        ),
    )
}

fn ops(body: &str) -> Vec<String> {
    method(body).into_iter().map(|f| f.operation).collect()
}

#[test]
fn identities_and_independent_execution() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input");
    fs::write(&path, "class T {}")?;
    let rows = evaluate(&path);
    assert_eq!(
        rows.iter().map(|r| r.test_id).collect::<HashSet<_>>().len(),
        16
    );
    assert_eq!(
        rows.iter()
            .map(|r| r.method_name)
            .collect::<HashSet<_>>()
            .len(),
        13
    );
    assert_eq!(
        CASES
            .iter()
            .filter_map(|c| c.required_path())
            .collect::<Vec<_>>(),
        [WORKTREE]
    );
    for (case, row) in CASES.into_iter().zip(&rows) {
        assert_eq!(row, &case.execute(&path));
        assert_eq!(row.assembly, "StrataLint.ArchitectureTests");
        assert_eq!(
            row.class_name,
            "StrataLint.ArchitectureTests.RemoteStateEarlyFeedbackPolicyTests"
        );
        assert_eq!(row.outcome, Outcome::Passed, "{}", row.display_name);
    }
    assert!(
        rows[5]
            .display_name
            .ends_with("(relativePath: \"tools/tests/StrataLint.Tests/Commands/WorktreeComm\"···)")
    );
    for (row, (rev, id)) in rows[6..10].iter().zip([
        ("refs/tags/v1", "f575501a-1640-eb58-d9db-3f09b00371e5"),
        ("refs/heads/dev", "d2aa4ee0-ebaf-cc79-5ba1-1257bca706d0"),
        ("HEAD~1", "557e6258-0cfe-f423-ddd2-8255d993b04f"),
        (
            "0123456789012345678901234567890123456789",
            "d58168ee-1323-10d9-d980-11e35a59185e",
        ),
    ]) {
        assert_eq!(row.test_id, id);
        assert_eq!(
            row.display_name,
            format!(
                "{}.RealRepositoryOnlyHeadAndBaseReferencesAreAllowed(revision: \"{rev}\")",
                row.class_name
            )
        );
    }
    Ok(())
}

#[test]
fn read_failure_overrides_and_recovery_do_not_change_other_cases() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("override.cs");
    let missing = evaluate(&path);
    for (i, row) in missing.iter().enumerate() {
        if i == 5 {
            assert!(
                matches!(&row.outcome,Outcome::Failed{kind:FailureKind::InvalidOperation,message} if message.contains("override.cs"))
            );
        } else {
            assert_eq!(row.outcome, Outcome::Passed);
        }
    }
    let source =
        "class Test {\r\nvoid F() {\r\nRunGit(RepositoryLayout.FindRoot(), \"pull\");\r\n} }";
    for bytes in [
        source.as_bytes().to_vec(),
        [b"\xef\xbb\xbf".as_slice(), source.as_bytes()].concat(),
        [0xfe, 0xff]
            .into_iter()
            .chain(source.encode_utf16().flat_map(u16::to_be_bytes))
            .collect(),
        [255, 254, 0, 0]
            .into_iter()
            .chain(source.chars().flat_map(|c| (c as u32).to_le_bytes()))
            .collect(),
    ] {
        fs::write(&path, &bytes)?;
        assert_eq!(
            CASES[5].execute(&path).outcome,
            Outcome::Failed {
                kind: FailureKind::Assertion,
                message: format!(
                    "Assert.Empty() Failure: Collection was not empty\nCollection: [{WORKTREE}:3: git pull: early-feedback shape match, not a remote-unreachability proof: real checkout command contacts a repository remote]"
                )
            }
        );
        assert_eq!(fs::read(&path)?, bytes);
    }
    fs::write(&path, "class T { void M( {")?;
    assert!(
        matches!(CASES[5].execute(&path).outcome,Outcome::Failed{kind:FailureKind::Assertion,message} if message.contains("unrecognized C#"))
    );
    fs::write(&path, "class T { string s=\"git fetch\"; }")?;
    assert!(evaluate(&path).iter().all(|o| o.outcome == Outcome::Passed));
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn gateway_requires_the_original_literal_and_reports_a_physical_location() {
    let read = |expr: &str| {
        method(&format!(
            "var gateway=new GitRepositoryGateway(checkout);\n(gateway).ReadRevisionFile({expr});"
        ))
    };
    for expr in [
        r#""HEAD""#,
        r#"@"HEAD^1""#,
        r#""H\u0045AD""#,
        r#""HEA\x44""#,
        r#""""HEAD""""#,
    ] {
        assert!(read(expr).is_empty(), "{expr}");
    }
    for expr in [
        r#""refs/heads/dev""#,
        r#""refs/tags/v1""#,
        r#""HEAD~1""#,
        r#""0123456789012345678901234567890123456789""#,
        r#""head""#,
        r#"("HEAD")"#,
        r#""HE" + "AD""#,
        r#"$"HEAD""#,
        r#""HEAD"u8"#,
        "revision",
        "",
    ] {
        assert_eq!(
            read(expr),
            [Finding {
                path: "Test.cs".into(),
                line: 4,
                operation: "disallowed revision".into(),
                message: "real checkout revision is not head or base (HEAD or HEAD^1)".into()
            }],
            "{expr}"
        );
    }
}

#[test]
fn aliases_use_the_method_scope_and_break_cycles() {
    let findings = method(
        r#"
        var first = second;
        var second = first;
        var a = checkout;
        var g = (new Namespace.GitRepositoryGateway(a));
        var alias = (g);
        alias.InspectAdmissionTopology();
        first.ReadRevision("unresolved");
        new GitRepositoryGateway((a)).ReadRevision("origin/dev");
        new GitRepositoryGateway(Wrap(N.TestRepositoryLayout.FindRoot())).ReadRevision("dev");
        alias.ReadRevision("dev");
    "#,
    );
    assert_eq!(
        findings.iter().map(|f| f.line).collect::<Vec<_>>(),
        [9, 12, 13]
    );
    assert_eq!(
        findings[0].message,
        "real checkout topology inspection calls git ls-remote"
    );
    assert!(
        inspect(
            "X.cs",
            r#"class T {
        void A(){var x = TestRepositoryLayout.FindRoot();}
        void B(){RunGit(x,"fetch");}
    }"#
        )
        .is_empty()
    );
    assert_eq!(
        ops(r#"void Local(){RunGit(checkout, "fetch");}"#),
        ["git fetch"]
    );
}

#[test]
fn remote_commands_and_revision_operand_boundaries() {
    for command in ["fetch", "pull", "ls-remote"] {
        assert_eq!(
            ops(&format!("RunGit(checkout,\"{command}\");")),
            [format!("git {command}")]
        );
    }
    for cmd in [
        "branch",
        "cat-file",
        "checkout",
        "diff",
        "log",
        "ls-tree",
        "merge-base",
        "reset",
        "rev-parse",
        "show",
        "switch",
    ] {
        let run = |tail: &str| ops(&format!("RunGit(checkout,\"{cmd}\",{tail});"));
        assert!(run(r#""-n","HEAD^1","HEAD","--",unknown,"origin/dev""#).is_empty());
        for args in [
            "unknown",
            r#""""#,
            r#""HEAD","dev","--""#,
            r#""--all","HEAD~1""#,
        ] {
            assert_eq!(run(args), ["disallowed revision"], "{cmd} {args}");
        }
    }
    assert_eq!(
        ops(
            r#"RunGit(checkout, command); RunGit(checkout,"status",arg); RunGit(checkout); RunGit(fixture.Path,"fetch");"#
        ),
        ["git command"]
    );
}

#[test]
fn process_arrays_keep_unknown_values_and_skip_spreads() {
    let run = |args: &str| {
        ops(&format!(
            "N.BoundedProcessRunner.Run(\"/usr/bin/git\",{args},checkout);"
        ))
    };
    for args in [
        r#"["fetch"]"#,
        r#"new []{"fetch"}"#,
        r#"new string[]{"fetch"}"#,
        r#"[..rest,"fetch"]"#,
    ] {
        assert_eq!(run(args), ["git fetch"]);
    }
    for args in ["[]", "values", "new string[2]", "[unknown]"] {
        assert_eq!(run(args), ["git command"]);
    }
    assert_eq!(run(r#"["show",dynamicArg]"#), ["disallowed revision"]);
    assert!(ops(r#"BoundedProcessRunner.Run("notgit",["fetch"],checkout); BoundedProcessRunner.Run("git",["fetch"],tmp);"#).is_empty());
}

#[test]
fn cli_and_http_are_inspected_without_execution() {
    for api in [
        "api", "issue", "pr", "release", "repo", "run", "search", "workflow",
    ] {
        assert_eq!(
            ops(&format!(
                "BoundedProcessRunner.Run(\"/bin/gh\",[\"{api}\"]);"
            )),
            ["remote API"]
        );
    }
    assert_eq!(
        ops(r#"
        BoundedProcessRunner.Run("gh",[]);
        BoundedProcessRunner.Run("gh",[unknown]);
        BoundedProcessRunner.Run("gh",args);
        BoundedProcessRunner.Run("curl", ["-s","https://a.github.com/api/v3"]);
        BoundedProcessRunner.Run("wget", new[]{"https://gitlab.com/api/v4"});
        BoundedProcessRunner.Run("wget", ["https://github.com/api/v3"]);
    "#),
        ["remote API", "remote API", "remote API"]
    );
    for method in [
        "GetAsync",
        "GetByteArrayAsync",
        "GetStreamAsync",
        "GetStringAsync",
        "PostAsync",
        "SendAsync",
    ] {
        let run = |value: &str| {
            ops(&format!(
                "System.Net.Http.HttpClient c = factory(); c.{method}({value});"
            ))
        };
        for value in [
            r#""https://API.GitHub.com:443/repos/foo""#,
            r#""https://gitlab.com/api/x""#,
            r#""https://sub.github.com/api/""#,
            "uri",
            "",
        ] {
            assert_eq!(run(value), ["remote API"], "{method} {value}");
        }
        for value in [
            r#""http://127.0.0.1:8080/api/""#,
            r#""https://api.github.com@localhost/""#,
            r#""https://gitlab.com/API/v4""#,
            r#""/api/v4""#,
            r#""https://badgithub.com/api/""#,
        ] {
            assert!(run(value).is_empty());
        }
    }
    assert_eq!(
        ops(r#"new HttpClient().GetAsync(url); new Other().GetAsync(url);"#),
        ["remote API"]
    );
}

#[test]
fn process_start_info_comes_after_invocations_and_uses_only_constructor_and_argument_list() {
    let hits = method(
        r#"var p=new System.Diagnostics.ProcessStartInfo("git"){WorkingDirectory=checkout};
        other.ArgumentList.Add("log");
        p.ArgumentList.Add("fetch");
        var q=new ProcessStartInfo("git","diff"){WorkingDirectory=checkout};
        q.ArgumentList.Add(x);
        RunGit(checkout,"pull");
        var ignored=new ProcessStartInfo("git");
        ignored.WorkingDirectory=checkout;
        ignored.ArgumentList.Add("fetch");"#,
    );
    assert_eq!(
        hits.iter()
            .map(|f| (f.line, f.operation.as_str()))
            .collect::<Vec<_>>(),
        [
            (8, "git pull"),
            (3, "git fetch"),
            (6, "disallowed revision")
        ]
    );
}

#[test]
fn inactive_arms_comments_and_remote_shaped_strings_are_inert() {
    let source = r####"
        // RunGit(checkout, "fetch");
        string x = """RunGit(checkout,"fetch")""";
        var y=@"RunGit(checkout,""pull"")";
        /* new HttpClient().GetAsync(url); */
        #if false
        RunGit(checkout,"fetch");
        #elif true
        RunGit(checkout,"pull");
        #else
        RunGit(checkout,"ls-remote");
        #endif
    "####;
    assert_eq!(ops(source), ["git pull"]);
    assert_eq!(ops(r#"@RunGit(checkout,"fetch");"#), ["git fetch"]);
}

#[test]
fn syntax_errors_precede_later_shape_matches() {
    let hits = method("#error Invalid\nRunGit(checkout,\"fetch\");");
    assert_eq!(hits[0].operation, "unrecognized C#");
    assert_eq!(hits[0].line, 3);
    assert_eq!(hits[1].operation, "git fetch");
    assert!(!inspect("X.cs", "class T { void M() {").is_empty());
}

#[test]
fn conditional_symbols_escapes_and_nested_inactive_code() {
    let selected = inspect(
        "T.cs",
        r#"#define ALLOWED
class C { void M(){
var r=RepositoryLayout.FindRoot();
#if ALLOWED && !UNKNOWN
#if false
RunGit(r,"pull");
#else
R\u0075nGit(r, "fetch");
#endif
#else
RunGit(r,"ls-remote");
#endif
} }"#,
    );
    assert_eq!(selected.len(), 1, "{selected:?}");
    assert_eq!(selected[0].operation, "git fetch");
    assert_eq!(selected[0].line, 8);
    assert!(ops("#if false\nRunGit(checkout,\"pull\");\n#endif").is_empty());
    assert_eq!(
        ops("#if false\nno-syntax !!!\n#else\nRunGit(checkout,\"pull\");\n#endif"),
        ["git pull"]
    );
}

#[test]
fn a_real_checkout_requires_a_direct_find_root_or_an_initializer_chain() {
    assert_eq!(
        ops(r#"
    var x=checkout;
    var y=x;
    var git=new GitRepositoryGateway(y);
    (git).ReadRevisionFile("HEAD^1", "file");
    (git).ReadRevisionFile("origin/dev", "file");
    RunGit(FixtureLayout.FindRoot(), "pull");
    RunGit(TestRepositoryLayout.FindRoot, "fetch");
    RunGit(FindRoot(), "pull");
    RunGit(y, "fetch");
    "#),
        ["disallowed revision", "git fetch"]
    );
    assert!(
        ops(r#"var client=new HttpClient(); var alias=client; alias.SendAsync(req);"#).is_empty()
    );
    assert!(ops(r#"var a=RepositoryLayout.FindRoot(); var x=new GitRepositoryGateway(a); x.ReadRevision("""
        HEAD
        """);"#).is_empty());
}

#[test]
fn format_units_in_identifiers_and_nonliteral_array_heads() {
    assert_eq!(ops("Run\u{200b}Git(checkout,\"pull\");"), ["git pull"]);
    assert_eq!(
        ops("RunGit(checkout,\"log\",\"HE\u{200b}AD\");"),
        ["disallowed revision"]
    );
    assert_eq!(
        ops(r#"BoundedProcessRunner.Run("git",new object[]{this,"fetch"},checkout);"#),
        ["git command"]
    );
    assert_eq!(ops("#endif"), ["unrecognized C#"]);
}

#[test]
fn mixed_findings_preserve_count_order_and_witnesses() {
    let rows = method(
        r#"
        var p=new ProcessStartInfo("git","fetch"){WorkingDirectory=checkout};
        RunGit(checkout,"show","refs/heads/dev");
        new HttpClient().SendAsync(request);
        RunGit(checkout,"show","refs/heads/dev");"#,
    );
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.iter().map(|f| f.line).collect::<Vec<_>>(),
        [5, 6, 7, 4]
    );
    assert_eq!(
        rows[0].message,
        "git show resolves a revision that is not head or base (HEAD or HEAD^1)"
    );
    assert_eq!(
        rows[1].message,
        "test HTTP query is not proven independent of live repository state"
    );
    assert_eq!(rows[2].operation, "disallowed revision");
    assert_eq!(
        rows[3].to_string(),
        "Test.cs:4: git fetch: early-feedback shape match, not a remote-unreachability proof: real checkout command contacts a repository remote"
    );
}

const FETCH: &str = r#"class C { void M(){ RunGit(TestRepositoryLayout.FindRoot(), "fetch"); } }"#;

#[test]
fn adjacent_symbol_comments_keep_the_same_active_arm() {
    for gap in ["", " ", "\t"] {
        let source = format!("#define LIVE{gap}//active\n#if LIVE\n{FETCH}\n#endif\n");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{source}");
        assert_eq!((hits[0].line, hits[0].operation.as_str()), (3, "git fetch"));
    }
}

#[test]
fn undef_stops_at_the_comment_delimiter() {
    for gap in ["", " ", "\t"] {
        let source =
            format!("#define LIVE\n#undef LIVE{gap}//inactive\n#if LIVE\n{FETCH}\n#endif\n");
        assert!(inspect(WORKTREE, &source).is_empty(), "{source}");
    }
}

#[test]
fn padded_elif_evaluates_its_condition_instead_of_becoming_else() {
    for gap in [" ", "\t", "", " \t "] {
        let source = format!("#if false\n#{gap}elif false\n{FETCH}\n#endif\n");
        assert!(inspect(WORKTREE, &source).is_empty(), "{source}");
        let chained = format!(
            "#define LIVE\n#if false\n#{gap}elif !LIVE\n{FETCH}\n#{gap}elif LIVE\n{FETCH}\n#else\n{FETCH}\n#endif\n"
        );
        let hits = inspect(WORKTREE, &chained);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!((hits[0].line, hits[0].operation.as_str()), (6, "git fetch"));
    }
}

#[test]
fn unmatched_regions_are_syntax_findings_before_invocations() {
    for text in [
        "#region unused\nclass C {}\n",
        "#endregion\nclass C {}\n",
        "#if false\n#region unclosed\n#endif\nclass C {}\n",
        "#region outer\n#region inner\n#endregion\nclass C {}\n",
        "#if true\n#region open\n#endif\n#endregion\n",
    ] {
        let hits = inspect(WORKTREE, text);
        assert!(
            hits.first()
                .is_some_and(|f| f.operation == "unrecognized C#"),
            "{text}"
        );
    }
    let hits = inspect(WORKTREE, &format!("#region open\n{FETCH}\n"));
    assert_eq!(
        hits.iter()
            .map(|f| f.operation.as_str())
            .collect::<Vec<_>>(),
        ["unrecognized C#", "git fetch"]
    );
    assert!(hits[0].message.contains("CS1038"));
    assert!(
        inspect(WORKTREE, "#endregion\n")[0]
            .message
            .contains("CS1028")
    );
}

#[test]
fn balanced_regions_and_inert_directive_text_do_not_create_findings() {
    for text in [
        "#region one\n#region two\nclass C {}\n#endregion\n#endregion\n",
        "#if false\n#region nested\n#endregion\n#else\nclass C {}\n#endif\n",
        "#region outer\n#if false\nclass C {}\n#endif\n#endregion\n",
        "/*\n#region comment\n*/\nclass C {}",
        "class C { const string S = \"\"\"\n#region text\n\"\"\"; }",
    ] {
        assert!(inspect(WORKTREE, text).is_empty(), "{text}");
    }
}

#[test]
fn direct_generics_differ_from_qualified_types_and_invocation_names() {
    for body in [
        r#"new HttpClient<int>().GetAsync("https://api.github.com");"#,
        r#"new GitRepositoryGateway<int>(checkout).ReadRevision("main");"#,
        "HttpClient<int> c=Make(); c.SendAsync(request);",
        r#"var p=new ProcessStartInfo<int>("git","fetch"){WorkingDirectory=checkout};"#,
        r#"RunGit(TestRepositoryLayout<int>.FindRoot(),"fetch");"#,
        r#"BoundedProcessRunner<int>.Run("git",["fetch"],checkout);"#,
    ] {
        assert!(ops(body).is_empty(), "{body}");
    }
    assert_eq!(
        ops(r#"
        RunGit<int>(checkout,"fetch");
        new N.GitRepositoryGateway<int>(checkout).ReadRevision<string>("main");
        new N.HttpClient<int>().GetAsync(uri);
        new global::HttpClient<int>().SendAsync(request);
    "#),
        [
            "git fetch",
            "disallowed revision",
            "remote API",
            "remote API"
        ]
    );
}

#[test]
fn file_row_rechecks_each_directive_and_recovers_in_place() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    for (text, witness) in [
        (
            format!("#define LIVE//now\n#if LIVE\n{FETCH}\n#endif\n"),
            Some(":3: git fetch"),
        ),
        (format!("#if false\n# elif false\n{FETCH}\n#endif\n"), None),
        ("#region open\nclass C {}\n".to_owned(), Some("CS1038")),
        ("#endregion\n".to_owned(), Some("CS1028")),
        (
            "class C {void M(){new HttpClient<int>().GetAsync(uri);}}".to_owned(),
            None,
        ),
    ] {
        fs::write(&path, &text)?;
        let rows = evaluate(&path);
        for (i, row) in rows.iter().enumerate() {
            if i == 5
                && let Some(needle) = witness
            {
                assert!(
                    matches!(&row.outcome,Outcome::Failed{kind:FailureKind::Assertion,message}
                    if message.contains(WORKTREE) && message.contains(needle)),
                    "{row:?}"
                );
            } else {
                assert_eq!(row.outcome, Outcome::Passed);
            }
        }
        assert_eq!(fs::read_to_string(&path)?, text);
    }
    Ok(())
}

#[test]
fn disabled_text_cannot_hide_the_live_arm_or_its_terminator() {
    for disabled in ["/*", "class D { string s = @\"unfinished", "var s = \"\"\""] {
        for (boundary, end) in [
            ("#else", "\n#endif"),
            ("# elif true", "\n#endif"),
            ("#endif", ""),
        ] {
            let source = format!("#if false\n{disabled}\n{boundary}\n{FETCH}{end}\n");
            let hits = inspect(WORKTREE, &source);
            assert_eq!(hits.len(), 1, "{source}: {hits:?}");
            assert_eq!((hits[0].line, hits[0].operation.as_str()), (4, "git fetch"));
        }
    }
    assert_eq!(
        ops("#if false\n/*\n#else\n*/\n#endif")[0],
        "unrecognized C#"
    );
}

#[test]
fn active_comments_and_literals_protect_directive_text_in_every_arm() {
    for open in ["#if true", "#if false\n#else", "#if false\n#elif true"] {
        for inert in [
            "/*\n#endif\n#else\n#region R\n*/",
            "class T { string s = \"\"\"\n#endif\n\"\"\"; }",
            "class T { string s = @\"\n#else\n#endif\n\"; }",
            "class T { string s = $@\"\n#define LIVE\n#endif\n\"; }",
        ] {
            let source = format!("{open}\n{inert}\n#endif\n");
            assert!(inspect(WORKTREE, &source).is_empty(), "{source}");
            let hits = inspect(WORKTREE, &format!("{source}{FETCH}"));
            assert_eq!(hits.len(), 1, "{hits:?}");
            assert_eq!(hits[0].operation, "git fetch");
            assert_eq!(hits[0].line, source.lines().count() + 1);
        }
    }
}

#[test]
fn regions_cannot_cross_an_alternative_or_consume_an_outer_region() {
    for source in [
        "#if false\n#else\n#region R\n#endif\n#endregion",
        "#region R\n#if false\n#else\n#endregion\n#endif",
        "#if false\n#else\n#region R\n#if true\n#endif\n#endif\n#endregion",
        "#if false\n/*\n#region X\n*/\n#endif",
        "#if true\n#else\n/*\n#region X\n*/\n#endif",
    ] {
        let hits = inspect(WORKTREE, source);
        assert!(
            hits.first()
                .is_some_and(|hit| hit.operation == "unrecognized C#"),
            "{source}"
        );
    }
    for source in [
        "#if false\n#else\n#region R\n#endregion\n#endif",
        "#region R\n#if false\n#else\n#region S\n#if true\n#endif\n#endregion\n#endif\n#endregion",
    ] {
        assert!(inspect(WORKTREE, source).is_empty(), "{source}");
    }
}

#[test]
fn malformed_alternatives_and_trailing_tokens_fail_even_after_a_selected_arm() {
    for source in [
        "#if true\n#else\n#else\n#endif",
        "#if false\n#else\n#elif true\n#endif",
        "#if true\n# elif !!!\n#endif",
        "#if false\n#else extra\n#endif",
        "#if true junk\n#endif",
        "#if false\n#endif extra",
        "#if false\n#if true\n#else\n#else\n#endif\n#endif",
    ] {
        assert!(
            inspect(WORKTREE, source)
                .first()
                .is_some_and(|h| h.operation == "unrecognized C#"),
            "{source}"
        );
    }
    assert!(
        inspect(
            WORKTREE,
            "#if false\n# elif false // ok\n#else//ok\n#endif // ok"
        )
        .is_empty()
    );
}

#[test]
fn symbols_require_one_identifier_before_the_first_active_token() {
    for source in [
        "#define LIVE TOO\nclass T {}",
        "#undef 12\n",
        "#define true\n",
        "#define\n",
        "class T {}\n#define LIVE\n",
        "class T {\n#undef LIVE\n}",
        "#if true\nclass T {}\n#endif\n#define LIVE\n",
    ] {
        assert!(
            inspect(WORKTREE, source)
                .first()
                .is_some_and(|h| h.operation == "unrecognized C#"),
            "{source}"
        );
    }
    let source = format!(
        "// header\n#if false\nclass T {{}}\n#else\n#define LIVE//ok\n#endif\n#if LIVE\n{FETCH}\n#endif"
    );
    let hits = inspect(WORKTREE, &source);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].line, hits[0].operation.as_str()), (8, "git fetch"));
}

#[test]
fn selected_file_distinguishes_active_and_disabled_text_and_recovers() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    for (body, expected) in [
        (
            format!("#if false\n/*\n#else\n{FETCH}\n#endif"),
            Some(":5: git fetch"),
        ),
        ("#if false\n#else\n/*\n#endif\n*/\n#endif".into(), None),
        (
            "#if false\n#else\n#region R\n#endif\n#endregion".into(),
            Some("unrecognized C#"),
        ),
        ("#define LIVE".into(), Some("unrecognized C#")),
        (
            "#if false\n#else\n#region R\n#endregion\n#endif".into(),
            None,
        ),
    ] {
        let source = format!("class Existing {{}}\n{body}\n");
        fs::write(&path, &source)?;
        for row in evaluate(&path) {
            if row.test_id == "f67f0615-6c77-bf42-d136-e4892be0764c"
                && let Some(witness) = expected
            {
                assert!(
                    matches!(&row.outcome, Outcome::Failed { kind: FailureKind::Assertion, message } if message.contains(WORKTREE) && message.contains(witness)),
                    "{row:?}"
                );
            } else {
                assert_eq!(row.outcome, Outcome::Passed);
            }
        }
        assert_eq!(fs::read_to_string(&path)?, source);
    }
    Ok(())
}

#[test]
fn incomplete_conditions_do_not_hide_behind_an_earlier_true_arm() {
    for condition in ["(false", "((false)", "LIVE &&", "@LIVE", "true && (true"] {
        let source = format!("#if true\nclass T {{}}\n#elif {condition}\n#endif");
        assert!(
            inspect(WORKTREE, &source)
                .first()
                .is_some_and(|h| h.operation == "unrecognized C#"),
            "{source}"
        );
    }
}

#[test]
fn nested_alternatives_never_enable_a_child_of_a_disabled_parent() {
    for test in ["true", "false", "LIVE", "!LIVE"] {
        let source = format!(
            "#if false\n#if {test}\n{FETCH}\n#else\n{FETCH}\n#endif\n#else\nclass T {{}}\n#endif"
        );
        assert!(inspect(WORKTREE, &source).is_empty(), "{source}");
    }
    let source = format!("#if true\nclass T {{}}\n#elif true\n{FETCH}\n#else\n{FETCH}\n#endif");
    assert!(inspect(WORKTREE, &source).is_empty());
}

#[test]
fn directives_and_comments_cannot_replace_initializer_values() {
    for (before, after) in [
        ("#region source\n#endregion", ""),
        ("#region source", "#endregion"),
        ("#pragma warning disable CS0168", ""),
        ("#nullable enable", ""),
        ("/* comment */", ""),
    ] {
        let body = format!(
            "var root =\n{before}\n TestRepositoryLayout.FindRoot();\n{after}\nRunGit(root, \"fetch\");"
        );
        let hits = method(&body);
        assert_eq!(hits.len(), 1, "{body}: {hits:?}");
        assert_eq!(hits[0].operation, "git fetch");
        assert_eq!(hits[0].line, body.lines().count() + 2);
        assert!(
            method(&body.replace("TestRepositoryLayout.FindRoot()", "fixture.Path")).is_empty()
        );
    }
}

#[test]
fn directive_trivia_is_ignored_across_receivers_arrays_and_process_creation() {
    assert_eq!(
        ops(r#"
var repo =
#region setup
new GitRepositoryGateway(checkout);
#endregion
repo.ReadRevision("main");
var http =
#nullable enable
new HttpClient();
http.GetAsync(uri);
var start =
#pragma warning disable CS0168
new ProcessStartInfo("git", "fetch") { WorkingDirectory = checkout };
"#),
        ["disallowed revision", "remote API", "git fetch"]
    );
    for cmd in ["fetch", "diff"] {
        let body = format!(
            "BoundedProcessRunner.Run(\"git\", new string[] {{\n#region command\n\"{cmd}\"\n#endregion\n}}, checkout);"
        );
        let hits = ops(&body);
        if cmd == "fetch" {
            assert_eq!(hits, ["git fetch"]);
        } else {
            assert!(hits.is_empty(), "{hits:?}");
        }
    }
}

#[test]
fn decoded_boolean_values_take_precedence_over_defined_symbols() {
    for (prefix, condition, enabled) in [
        ("", r"\u0074rue", true),
        ("", r"\U00000074rue", true),
        ("", "tr\u{200d}ue", true),
        (r"#define \u0066alse", r"\u0066alse", false),
        (r"#define \u0066alse", r"!\u0066alse && \u0074rue", true),
        (r"#define \u0041", "A", true),
        ("#define A", r"\u0041", true),
        ("", r"\u0054rue", false),
    ] {
        let source = format!("{prefix}\n#if {condition}\n{FETCH}\n#endif\n");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), usize::from(enabled), "{source}: {hits:?}");
        if enabled {
            assert_eq!((hits[0].operation.as_str(), hits[0].line), ("git fetch", 3));
        }
    }
}

#[test]
fn disabled_directives_are_checked_without_applying_their_effects() {
    for (directive, code) in [
        ("#define X Y", "CS1025"),
        ("#undef", "CS1001"),
        ("#invalid", "CS1024"),
        ("#undef X Y", "CS1025"),
        ("#define //empty", "CS1001"),
    ] {
        let source = format!("class Existing {{}}\n#if false\n{directive}\n#endif");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{directive}: {hits:?}");
        assert_eq!(
            (hits[0].line, hits[0].operation.as_str()),
            (3, "unrecognized C#")
        );
        assert!(hits[0].message.contains(code), "{hits:?}");
    }
    let source = format!(
        "#define KEEP\nclass Existing {{}}\n#if false\n#define LIVE//ignored\n#undef KEEP\n#error ignored\n#warning ignored\n/* unterminated\n#endif\n#if LIVE || !KEEP\n{FETCH}\n#endif"
    );
    assert!(inspect(WORKTREE, &source).is_empty());
}

#[test]
fn the_selected_case_treats_trivia_as_syntax_and_recovers_on_the_same_path() -> std::io::Result<()>
{
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    let clean = "class Test {}";
    let selected = CASES
        .iter()
        .find(|c| c.required_path() == Some(WORKTREE))
        .unwrap();
    let initializer = r#"class C {void M(){
var root =
#region source
#endregion
TestRepositoryLayout.FindRoot();
RunGit(root, "fetch");
}}"#;
    let escaped = format!("#if \\u0074rue\n{FETCH}\n#endif");
    for (source, witness) in [
        (initializer, ":6: git fetch"),
        (escaped.as_str(), ":2: git fetch"),
        ("#if false\n#define A B\n#endif", ":2: unrecognized C#"),
    ] {
        fs::write(&path, source)?;
        let row = selected.execute(&path);
        assert!(
            matches!(&row.outcome, Outcome::Failed { kind: FailureKind::Assertion, message }
                if message.contains(WORKTREE) && message.contains(witness)),
            "{row:?}"
        );
        assert_eq!(fs::read_to_string(&path)?, source);
        fs::write(&path, clean)?;
        assert_eq!(selected.execute(&path).outcome, Outcome::Passed);
    }
    Ok(())
}

#[test]
fn escaped_directive_identifiers_reject_invalid_starts_and_parts_in_both_arms() {
    for (name, first) in [
        (r"A\u0020B", false),
        (r"\u0031A", true),
        (r"\u0301A", true),
        (r"\u203FA", true),
        (r"\u200DA", true),
        (r"A\u002DB", false),
        (r"A\u002fB", false),
        (r"A\u000AB", false),
        (r"A\U00000020B", false),
        (r"A\u00B7B", false),
        (r"\uD800", true),
        (r"A\uDC00", false),
        (r"\U00110000", true),
        (r"\U0001F600", true),
        (r"A\U00010400", false),
    ] {
        for directive in ["define", "undef"] {
            let code = if first { "CS1001" } else { "CS1025" };
            for guard in ["true", "false"] {
                let source = format!("#if {guard}\n#{directive} {name}\n#endif\nclass T {{}}\n");
                let hits = inspect(WORKTREE, &source);
                assert_eq!(hits.len(), 1, "{source}: {hits:?}");
                assert_eq!(hits[0].line, 2);
                assert_eq!(hits[0].operation, "unrecognized C#");
                assert!(hits[0].message.contains(code), "{source}: {hits:?}");
            }
        }
    }
}

#[test]
fn escaped_names_in_conditions_are_checked_even_when_the_value_is_unused() {
    for (name, code) in [
        (r"\u0031A", "CS1517"),
        (r"\u0000", "CS1517"),
        (r"A\u003dB", "CS1025"),
        (r"A\u00A0B", "CS1025"),
    ] {
        for (source, line) in [
            (format!("#if {name}\n#endif"), 1),
            (format!("#if true\n#elif {name}\n#endif"), 2),
            (format!("#if false\n#if !({name})\n#endif\n#endif"), 2),
            (format!("#if true || (false && {name})\n#endif"), 1),
        ] {
            let hits = inspect(WORKTREE, &source);
            assert_eq!(hits.len(), 1, "{source}: {hits:?}");
            assert_eq!(hits[0].line, line);
            assert_eq!(hits[0].operation, "unrecognized C#");
            assert!(hits[0].message.contains(code), "{source}: {hits:?}");
        }
    }
}

#[test]
fn escaped_identifier_categories_preserve_lookup_and_removal() {
    for (escaped, equivalent) in [
        (r"A\u0031", "A1"),
        (r"\U0000005F1", "_1"),
        (r"\u4E00", "一"),
        (r"\u2160", "Ⅰ"),
        (r"\u03B1\u0663", "α٣"),
        (r"A\u0301", "A\u{0301}"),
        (r"A\u093E", "A\u{093e}"),
        (r"A\u203F", "A\u{203f}"),
        (r"X\u200DY", "XY"),
        (r"A\uFEFFB", "AB"),
    ] {
        for (defined, tested) in [(escaped, equivalent), (equivalent, escaped)] {
            let source = format!("#define {defined}\n#if {tested}\n{FETCH}\n#endif");
            let hits = inspect(WORKTREE, &source);
            assert_eq!(hits.len(), 1, "{source}: {hits:?}");
            assert_eq!(
                (hits[0].line, hits[0].operation.as_str()),
                (3, "git fetch"),
                "{source}"
            );
            let removed =
                format!("#define {defined}\n#undef {tested}\n#if {defined}\n{FETCH}\n#endif");
            assert!(inspect(WORKTREE, &removed).is_empty(), "{removed}");
        }
    }
}

#[test]
fn invalid_escaped_symbol_fails_only_the_selected_row_and_recovers() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    let clean = "class T {}\n";
    for (prefix, witness) in [
        (
            "#if false\n#define A\\u0020B\n#endif\n",
            ":2: unrecognized C#",
        ),
        ("#undef \\u0031A\n", ":1: unrecognized C#"),
        ("#if true\n#elif A\\u0020B\n#endif\n", ":2: unrecognized C#"),
    ] {
        let source = format!("{prefix}{clean}");
        fs::write(&path, &source)?;
        for row in evaluate(&path) {
            if row.test_id == "f67f0615-6c77-bf42-d136-e4892be0764c" {
                assert!(
                    matches!(row.outcome, Outcome::Failed {kind: FailureKind::Assertion, ref message}
                    if message.contains(witness) && message.contains(WORKTREE)),
                    "{row:?}"
                );
            } else {
                assert_eq!(row.outcome, Outcome::Passed);
            }
        }
        assert_eq!(fs::read_to_string(&path)?, source);
        fs::write(&path, clean)?;
        assert!(evaluate(&path).iter().all(|o| o.outcome == Outcome::Passed));
    }
    Ok(())
}

#[test]
fn literal_format_continuations_match_escapes_in_live_and_excluded_directives() {
    for (literal, escaped, name) in [
        ("a\u{00ad}b", r"a\u00adb", "ab"),
        ("A\u{200b}", r"A\u200b", "A"),
        ("A\u{feff}B", r"A\uFEFFB", "AB"),
        ("X\u{200d}Y", r"X\u200dY", "XY"),
        ("π\u{00ad}\u{200b}2", r"π\u00ad\u200b2", "π2"),
    ] {
        for (defined, tested) in [
            (literal, escaped),
            (escaped, literal),
            (literal, name),
            (name, literal),
        ] {
            let active = format!("#define {defined}\n#if {tested}\n{FETCH}\n#endif");
            let hits = inspect(WORKTREE, &active);
            assert_eq!(hits.len(), 1, "{active}: {hits:?}");
            assert_eq!(
                (hits[0].line, hits[0].operation.as_str()),
                (3, "git fetch"),
                "{active}"
            );
            for source in [
                format!("#define {defined}\n#undef {tested}\n#if {defined}\n{FETCH}\n#endif"),
                format!("#if false\n#define {defined}\n#undef {tested}\n#endif\nclass T {{}}"),
                format!("#if true\n#elif {tested}\n{FETCH}\n#endif"),
            ] {
                let hits = inspect(WORKTREE, &source);
                assert!(hits.is_empty(), "{source}: {hits:?}");
            }
        }
    }
}

#[test]
fn condition_nodes_keep_original_spelling_and_offsets_across_format_characters() {
    for condition in [
        "tr\u{00ad}ue && !fa\u{200b}lse",
        "false || (a\u{00ad}b && !Missing)",
        r"tr\u00ADue && A\u200B",
        "a\u{00ad}b && (A\u{200b} || false)",
        "true && !a\u{00ad}c && A\u{200b}",
    ] {
        let source =
            format!("#define ab\n#define A\n#if false\n#elif {condition}\n{FETCH}\n#endif");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{condition}: {hits:?}");
        assert_eq!(
            (hits[0].line, hits[0].operation.as_str()),
            (5, "git fetch"),
            "{condition}"
        );
    }
}

#[test]
fn format_masks_keep_following_syntax_at_the_original_byte_offset() {
    for format in ['\u{00ad}', '\u{200b}', '\u{e0001}'] {
        let source = format!("// {format}\n#if true\n{FETCH}\n#endif");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{source}: {hits:?}");
        assert_eq!((hits[0].line, hits[0].operation.as_str()), (3, "git fetch"));
    }
}

#[test]
fn format_characters_cannot_start_directive_identifiers_or_hide_invalid_parts() {
    for name in [
        "\u{00ad}X",
        r"\u00adX",
        "\u{200b}A",
        r"\u200bA",
        "a\u{00ad}-b",
        "A\u{200b}\\u0020B",
        "a \u{00ad}b",
        "\u{200b}",
        "A\u{e0001}B",
    ] {
        for source in [
            format!("#define {name}\nclass T {{}}"),
            format!("#if false\n#undef {name}\n#endif\nclass T {{}}"),
            format!("#if true || {name}\n#endif"),
        ] {
            let hits = inspect(WORKTREE, &source);
            assert_eq!(hits.len(), 1, "{source}: {hits:?}");
            assert_eq!(hits[0].operation, "unrecognized C#", "{source}");
        }
    }
}

#[test]
fn selected_file_accepts_literal_format_parts_and_recovers_from_invalid_names()
-> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    for name in ["a\u{00ad}b", "A\u{200b}", r"a\u00adb", r"A\u200b"] {
        let valid = format!("#if false\n#define {name}\n#endif\nclass T {{}}\n");
        fs::write(&path, &valid)?;
        let rows = evaluate(&path);
        assert!(
            rows.iter().all(|row| row.outcome == Outcome::Passed),
            "{name:?}: {rows:?}"
        );
        fs::write(&path, "#if false\n#define \u{00ad}b\n#endif\nclass T {}\n")?;
        for (row, original) in evaluate(&path).iter().zip(&rows) {
            if row.test_id == "f67f0615-6c77-bf42-d136-e4892be0764c" {
                assert!(
                    matches!(&row.outcome, Outcome::Failed {kind: FailureKind::Assertion, message}
                    if message.contains(":2: unrecognized C#")),
                    "{row:?}"
                );
            } else {
                assert_eq!(row, original);
            }
        }
        fs::write(&path, &valid)?;
        assert_eq!(evaluate(&path), rows);
        assert_eq!(fs::read_to_string(&path)?, valid);
    }
    Ok(())
}

#[test]
fn literal_feff_separates_tokens_but_escaped_feff_cannot_start_a_name() {
    for prefix in [
        "#define {gap}A\n",
        "#if false\n#define {gap}A\n#endif\n",
        "#undef {gap}A\n",
        "#if {gap}A\n#endif\n",
        "#define A {gap}\n",
        "#if false || ({gap}true)\n#endif\n",
        "#if !A {gap}// marker\n#endif\n",
        "#if false && {gap}true\n#endif\n",
        "#if false\n#else {gap}// marker\n#endif {gap}\n",
    ] {
        for gap in [" ", "\u{feff}", "\u{feff}\u{feff}\t\u{feff}"] {
            let source = prefix.replace("{gap}", gap) + "class T {}\n";
            let hits = inspect(WORKTREE, &source);
            assert!(hits.is_empty(), "{source:?}: {hits:?}");
        }
        for gap in [r"\uFEFF", r"\U0000feff", "\u{00ad}", "\u{200b}"] {
            let source = prefix.replace("{gap}", gap) + "class T {}\n";
            let hits = inspect(WORKTREE, &source);
            assert_eq!(hits.len(), 1, "{source:?}: {hits:?}");
            assert_eq!(hits[0].operation, "unrecognized C#");
        }
    }
}

#[test]
fn literal_feff_preserves_branch_selection_on_both_sides_of_operators() {
    for condition in [
        "\u{feff}!\u{feff}false",
        "!\u{feff}(\u{feff}false\u{feff})\u{feff}",
        "false\u{feff}||\u{feff}true",
        "false\u{feff}||\u{feff}\u{feff}true",
        "true \u{feff}&&\u{feff} A\u{feff}B",
        "A\u{feff}B\u{feff}==\u{feff}true",
        "false\u{feff}!=\u{feff}A\\uFEFFB",
        "(\u{feff}AB) \u{feff}// \u{feff}",
    ] {
        let source = format!("#define AB\n#if false\n#elif {condition}\n{FETCH}\n#endif");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{condition:?}: {hits:?}");
        assert_eq!(
            (hits[0].line, hits[0].operation.as_str()),
            (4, "git fetch"),
            "{condition:?}"
        );
    }
}

#[test]
fn feff_after_a_name_unit_is_a_continuation_even_after_escapes() {
    for (spelling, name) in [
        ("A\u{feff}\u{feff}B", "AB"),
        ("A\\uFEFF\u{feff}B", "AB"),
        ("\\u0041\u{feff}B", "AB"),
        ("α\u{0301}\u{feff}2", "α\u{0301}2"),
        ("A\u{200b}\u{feff}B", "AB"),
    ] {
        let source = format!("#define \u{feff}{spelling}\n#if {name}\n{FETCH}\n#endif");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{spelling:?}: {hits:?}");
        assert_eq!(hits[0].operation, "git fetch");
        let removed =
            format!("#define {name}\n#undef \u{feff}{spelling}\n#if {name}\n{FETCH}\n#endif");
        assert!(inspect(WORKTREE, &removed).is_empty(), "{removed:?}");
    }
    for broken in [
        "A \u{feff} B",
        "A\u{feff} B",
        "\u{feff}1A",
        "\u{feff}\\uFEFFA",
    ] {
        let hits = inspect(WORKTREE, &format!("#define {broken}\nclass T {{}}"));
        assert_eq!(hits.len(), 1, "{broken:?}");
        assert_eq!(hits[0].operation, "unrecognized C#");
    }
}

#[test]
fn selected_file_distinguishes_literal_and_escaped_feff_and_recovers() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    let input = "#if false\n#define \u{feff}A\n#endif\nclass T {}\n";
    fs::write(&path, input)?;
    let expected = evaluate(&path);
    assert!(expected.iter().all(|o| o.outcome == Outcome::Passed));
    fs::write(&path, input.replace('\u{feff}', r"\uFEFF"))?;
    let rows = evaluate(&path);
    let selected = rows
        .iter()
        .position(|o| o.test_id == "f67f0615-6c77-bf42-d136-e4892be0764c")
        .unwrap();
    for (index, row) in rows.iter().enumerate() {
        if index == selected {
            assert!(
                matches!(&row.outcome, Outcome::Failed {kind: FailureKind::Assertion, message}
                if message.contains(":2: unrecognized C#") && message.contains("CS1001")),
                "{row:?}"
            );
        } else {
            assert_eq!(*row, expected[index]);
        }
    }
    fs::write(&path, input)?;
    assert_eq!(evaluate(&path), expected);
    assert_eq!(fs::read_to_string(&path)?, input);
    Ok(())
}

#[test]
fn directive_words_must_end_before_their_arguments_in_both_arms() {
    for join in [
        "\u{feff}",
        "\u{feff} ",
        "\u{feff}\u{feff}",
        "\u{ad}",
        "\u{200d}",
        "\u{301}",
        "\u{903}",
        "\u{203f}",
        "π",
        "Ⅰ",
        "०",
        "0",
        "_",
        r"\uFEFF",
        r"\U0000feff",
        r"\u0041",
        r"\u0020",
    ] {
        for (source, line) in [
            (format!("#define{join}A\nclass T {{}}"), 1),
            (format!("#if false\n#undef{join}A\n#endif"), 2),
            (format!("#if{join}false\n{FETCH}\n#endif"), 1),
            (format!("#if false\n#elif{join}true\n{FETCH}\n#endif"), 2),
            (format!("#if true\n#else{join}\n{FETCH}\n#endif"), 2),
            (format!("#if true\n#endif{join}// done"), 2),
            (format!("#region{join}title\n#endregion"), 1),
            (format!("#if false\n#warning{join}text\n#endif"), 2),
            (format!("#pragma{join}warning disable"), 1),
        ] {
            let hits = inspect(WORKTREE, &source);
            let first = hits
                .first()
                .unwrap_or_else(|| panic!("accepted {source:?}"));
            assert_eq!(
                (first.line, first.operation.as_str()),
                (line, "unrecognized C#"),
                "{source:?}: {hits:?}"
            );
        }
    }
}

#[test]
fn directive_words_preserve_separators_operators_and_symbol_continuations() {
    for gap in [
        " ",
        "\t",
        " \u{feff}",
        "\t\u{feff}",
        "\u{a0}",
        "\u{2003}",
        "\u{3000}",
    ] {
        let source = format!(
            "#\u{feff}define{gap}A\u{feff}B\n#if!true\n#elif{gap}(A\\uFEFFB)\n{FETCH}\n#else{gap}// tail\n#endif{gap}"
        );
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{source:?}: {hits:?}");
        assert_eq!(
            (hits[0].line, hits[0].operation.as_str()),
            (4, "git fetch"),
            "{source:?}"
        );
        let disabled = format!("#define{gap}AB\n#undef{gap}A\\uFEFFB\n#if(AB)\n{FETCH}\n#endif");
        assert!(inspect(WORKTREE, &disabled).is_empty(), "{disabled:?}");
    }
    for separator in ["!", "㊿", "²", "🙂", r"\x"] {
        let source = format!("#if false\n#warning{separator}text\n#endif\nclass T {{}}");
        assert!(inspect(WORKTREE, &source).is_empty(), "{source:?}");
    }
}

#[test]
fn directive_words_cannot_be_normalized_into_keywords_or_split_at_an_escape() {
    for word in [
        "i\u{feff}f",
        r"i\u0066",
        r"\u0069f",
        "i\u{200b}f",
        "ifA",
        "ifα",
        r"if\u0041",
    ] {
        let source = format!("#{word} false\n{FETCH}\n#endif");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(
            hits.first().map(|f| (f.line, f.operation.as_str())),
            Some((1, "unrecognized C#")),
            "{source:?}: {hits:?}"
        );
    }
}

#[test]
fn joined_directive_words_fail_the_selected_case_and_recover_with_real_whitespace()
-> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    let id = "f67f0615-6c77-bf42-d136-e4892be0764c";
    for (prefix, line) in [
        ("#define\u{feff}A\nclass T {}".to_owned(), 1),
        (
            "#if false\n#define\u{feff}A\n#endif\nclass T {}".to_owned(),
            2,
        ),
        (format!("#if\u{feff}false\n{FETCH}\n#endif"), 1),
    ] {
        let clean = prefix.replace('\u{feff}', " \u{feff}");
        fs::write(&path, &clean)?;
        let expected = evaluate(&path);
        assert!(expected.iter().all(|row| row.outcome == Outcome::Passed));
        fs::write(&path, &prefix)?;
        let rows = evaluate(&path);
        let selected = rows.iter().position(|row| row.test_id == id).unwrap();
        assert_eq!(CASES[selected].execute(&path), rows[selected]);
        assert!(
            matches!(&rows[selected].outcome,
                Outcome::Failed {kind: FailureKind::Assertion, message}
                    if message.contains(&format!(":{line}: unrecognized C#")) && message.contains("CS1024")
            ),
            "{prefix:?}: {:?}",
            rows[selected]
        );
        for (index, row) in rows.iter().enumerate() {
            if index != selected {
                assert_eq!(*row, expected[index]);
            }
        }
        assert_eq!(fs::read_to_string(&path)?, prefix);
        fs::write(&path, &clean)?;
        assert_eq!(evaluate(&path), expected);
    }
    Ok(())
}

#[test]
fn directive_text_can_begin_with_a_non_identifier_immediately_after_the_word() {
    for first in ["፩", "㊿", "𝙰", "·", "🙂", "\u{e0001}", "!", r"\x"] {
        let source = format!(
            "#warning{first} text\n#pragma{first} text\n#region{first} name\n{FETCH}\n#endregion{first} name"
        );
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{source:?}: {hits:?}");
        assert_eq!(
            (hits[0].operation.as_str(), hits[0].line),
            ("git fetch", 4),
            "{source:?}"
        );
    }
}

#[test]
fn unicode_letter_starts_a_symbol_only_after_a_real_boundary() {
    for letter in ["\u{ff9e}", "π", "Ⅰ"] {
        let symbol = format!("{letter}B");
        let source = format!("#define {symbol}\n#if {symbol}\n{FETCH}\n#endif");
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{source:?}: {hits:?}");
        assert_eq!((hits[0].operation.as_str(), hits[0].line), ("git fetch", 3));
        for directive in ["define", "if", "undef"] {
            let joined = format!("#{directive}{symbol}\nclass T {{}}");
            let hits = inspect(WORKTREE, &joined);
            assert_eq!(hits[0].operation, "unrecognized C#", "{joined:?}");
            assert!(hits[0].message.contains("CS1024"), "{hits:?}");
        }
    }
}

#[test]
fn file_directive_requires_an_adjacent_colon_in_excluded_text() {
    let inert = format!("#if false\n#:package example\n{FETCH}\n#endif\nclass T {{}}");
    assert!(inspect(WORKTREE, &inert).is_empty());
    for source in [
        "#if false\n# :package example\n#endif",
        "#:package example\nclass T {}",
    ] {
        assert_eq!(inspect(WORKTREE, source)[0].operation, "unrecognized C#");
    }
}

#[test]
fn literal_sub_separates_directive_tokens_in_live_and_excluded_text() {
    for gap in [" ", "\t", "\u{1a}", "\u{1a}\u{1a}", " \u{1a}\t"] {
        for source in [
            format!("#if false\n#if{gap}true\n#endif\n#endif\nclass T {{}}"),
            format!("#if false\n#define{gap}A\n#endif\nclass T {{}}"),
            format!("{gap}#{gap}if{gap}false\n{FETCH}\n#endif{gap}"),
            format!("#define{gap}A\n#undef{gap}A\n#if A\n{FETCH}\n#endif"),
            format!("#if true\n#elif{gap}true\n{FETCH}\n#else{gap}// tail\n#endif"),
            format!("#if false{gap}||{gap}false\n{FETCH}\n#endif"),
        ] {
            assert!(inspect(WORKTREE, &source).is_empty(), "{source:?}");
        }
        let source = format!(
            "#define{gap}\u{feff}AB\n#nullable{gap}enable\n#if{gap}!false{gap}&&{gap}A\u{feff}B{gap}// live\n{FETCH}\n#endif"
        );
        let hits = inspect(WORKTREE, &source);
        assert_eq!(hits.len(), 1, "{source:?}: {hits:?}");
        assert_eq!(
            (hits[0].operation.as_str(), hits[0].line),
            ("git fetch", 4),
            "{source:?}"
        );
    }
}

#[test]
fn sub_is_a_separator_and_cannot_join_names_or_be_supplied_by_an_escape() {
    for gap in [r"\u001a", r"\U0000001A", "\u{19}", "\u{1b}", "\u{feff}"] {
        for source in [
            format!("#if false\n#if{gap}true\n#endif\n#endif"),
            format!("#define{gap}A\nclass T {{}}"),
            format!("#if true\n#else{gap}\n#endif"),
        ] {
            let hits = inspect(WORKTREE, &source);
            assert_eq!(
                hits.first().map(|f| f.operation.as_str()),
                Some("unrecognized C#"),
                "{source:?}"
            );
        }
    }
    for source in [
        "#if\x1afalse\n#if\x1btrue\n#endif\n#endif\nclass T {}",
        "#define\x1aA\n#if A\x1b&& true\n#endif\nclass T {}",
        "#define A\u{1a}B\nclass T {}",
        "#if false\n#def\u{1a}ine A\n#endif",
        "#if tr\u{1a}ue\n#endif",
    ] {
        assert_eq!(inspect(WORKTREE, source)[0].operation, "unrecognized C#");
    }
}

#[test]
fn sub_in_a_directive_preserves_subsequent_literal_values_and_lines() {
    let source = format!(
        "#if\u{1a}true\nclass T {{ void M() {{\nRunGit(TestRepositoryLayout.FindRoot(), \"fe\u{1a}tch\");\n}} }}\n{FETCH}\n#endif"
    );
    let hits = inspect(WORKTREE, &source);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!((hits[0].line, hits[0].operation.as_str()), (5, "git fetch"));
}

#[test]
fn selected_file_reloads_literal_sub_after_an_invalid_escape() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    let input = "#if false\n#if\u{1a}true\n#endif\n#endif\nclass T {}\n";
    fs::write(&path, input)?;
    let expected = evaluate(&path);
    assert!(expected.iter().all(|row| row.outcome == Outcome::Passed));
    let id = "f67f0615-6c77-bf42-d136-e4892be0764c";
    let selected = CASES.iter().position(|case| case.test_id == id).unwrap();
    for gap in [r"\u001A", "\u{feff}", "\u{1b}"] {
        let invalid = input.replace('\u{1a}', gap);
        fs::write(&path, &invalid)?;
        let rows = evaluate(&path);
        assert_eq!(rows[selected], CASES[selected].execute(&path));
        assert!(matches!(&rows[selected].outcome,
            Outcome::Failed { kind: FailureKind::Assertion, message }
                if message.contains(":2: unrecognized C#")
        ));
        for (i, row) in rows.iter().enumerate() {
            if i != selected {
                assert_eq!(*row, expected[i]);
            }
        }
        assert_eq!(fs::read_to_string(&path)?, invalid);
        fs::write(&path, input)?;
        assert_eq!(evaluate(&path), expected);
        assert_eq!(fs::read_to_string(&path)?, input);
    }
    Ok(())
}

#[test]
fn raw_indentation_uses_the_original_prefix_even_in_unused_constants() {
    for (body, closing) in [
        ("\x1a", " "),
        (" ", "\x1a"),
        ("\t", " "),
        (" \t", "  "),
        ("\u{feff}", "\u{2003}"),
    ] {
        let literal = format!("\"\"\"\n{body}fetch\n{closing}\"\"\"");
        for statement in [
            format!("const string V = {literal};"),
            format!("var bytes = {literal}u8;"),
            format!("RunGit(checkout, {literal});"),
        ] {
            let hits = method(&statement);
            assert_eq!(hits.len(), 1, "{statement:?}: {hits:?}");
            assert_eq!(hits[0].operation, "unrecognized C#", "{statement:?}");
            assert!(hits[0].message.contains("CS9003"));
            assert_eq!(hits[0].line, 4);
        }
    }
}

#[test]
fn raw_blank_lines_can_be_short_only_when_the_prefix_matches() {
    for line in ["", " ", " \t", " \t  ", " \tcontent"] {
        let input = format!("var s = \"\"\"\n{line}\n \t\"\"\";");
        assert!(method(&input).is_empty(), "{input:?}");
    }
    for (line, code) in [("\t", "CS9003"), ("  ", "CS9003"), (" x", "CS8999")] {
        let input = format!("var s = \"\"\"\n{line}\n \t\"\"\";");
        assert!(method(&input)[0].message.contains(code), "{input:?}");
    }
}

#[test]
fn raw_delimiters_require_separate_lines_and_at_least_one_body_line() {
    for (raw, code) in [
        ("\"\"\"x\n \"\"\"", "CS8997"),
        ("\"\"\"\n \"\"\"", "CS9002"),
        ("\"\"\"\n x\n y\"\"\"", "CS9000"),
    ] {
        assert!(method(&format!("var s = {raw};"))[0].message.contains(code));
    }
    assert!(method("var s = \"\"\"one line\"\"\";").is_empty());
}

#[test]
fn raw_interpolation_checks_text_and_skips_expression_continuation_lines() {
    assert!(method("var s = $$\"\"\"\n x {{1 +\n2}} y\n \"\"\";").is_empty());
    assert!(method("var s = $\"\"\"x{1 +\n2}y\"\"\";").is_empty());
    for body in ["\t{1}", " {1}\n\x1ay", "{1}"] {
        let input = format!("var s = $\"\"\"\n{body}\n \"\"\";");
        assert_eq!(method(&input)[0].operation, "unrecognized C#");
    }
}

#[test]
fn raw_values_preserve_surplus_bytes_and_syntax_precedes_calls() {
    for indent in ["", " ", "\t", "\x1a", "\u{feff}", " \u{2003}"] {
        let call = |extra: &str| {
            format!("RunGit(checkout, \"\"\"\"\r\n{indent}{extra}fetch\r\n{indent}\"\"\"\");")
        };
        assert_eq!(ops(&call("")), ["git fetch"]);
        assert!(ops(&call("\x1a")).is_empty());
        let invalid = format!("{}\nvar s = \"\"\"\n\tx\n \"\"\";", call(""));
        assert_eq!(ops(&invalid), ["unrecognized C#", "git fetch"]);
    }
}

#[test]
fn raw_constant_in_active_and_excluded_arms_reloads_on_the_same_path() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("WorktreeCommandTests.cs");
    let source = |arm: &str, indent: &str| {
        format!(
            "#if\x1a{arm}\nclass T {{ const string V = \"\"\"\n{indent}fetch\n \"\"\"; }}\n#endif"
        )
    };
    let selected = CASES
        .iter()
        .position(|case| case.required_path() == Some(WORKTREE))
        .unwrap();
    fs::write(&path, source("true", " "))?;
    let clean = evaluate(&path);
    assert!(clean.iter().all(|row| row.outcome == Outcome::Passed));
    for indent in ["\x1a", "\t"] {
        let invalid = source("true", indent);
        fs::write(&path, &invalid)?;
        let rows = evaluate(&path);
        assert_eq!(rows[selected], CASES[selected].execute(&path));
        assert!(matches!(&rows[selected].outcome,
            Outcome::Failed { kind: FailureKind::Assertion, message }
                if message.contains(":3: unrecognized C#") && message.contains("CS9003")
        ));
        for (i, row) in rows.iter().enumerate() {
            if i != selected {
                assert_eq!(*row, clean[i]);
            }
        }
        assert_eq!(fs::read_to_string(&path)?, invalid);
        for valid in [source("false", indent), source("true", " ")] {
            fs::write(&path, &valid)?;
            assert_eq!(evaluate(&path), clean);
            assert_eq!(fs::read_to_string(&path)?, valid);
        }
    }
    Ok(())
}

#[test]
fn file_theory_requests_exactly_one_body_and_preserves_reader_errors() {
    let mut reads = 0;
    for case in CASES {
        let result = case.execute_with(|path| {
            assert_eq!(path, WORKTREE);
            reads += 1;
            Err(73)
        });
        if case.required_path().is_some() {
            assert_eq!(result, Err(73));
            let utf16: Vec<_> = [0xff, 0xfe]
                .into_iter()
                .chain("class C {}".encode_utf16().flat_map(u16::to_le_bytes))
                .collect();
            let recovered = case.execute_with::<()>(|_| Ok(utf16)).unwrap();
            assert_eq!(recovered.outcome, Outcome::Passed);
        } else {
            assert_eq!(result.unwrap().outcome, Outcome::Passed);
        }
    }
    assert_eq!(reads, 1);
}
