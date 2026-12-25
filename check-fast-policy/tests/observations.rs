use check_fast_policy::{
    FailureKind, Inputs, Observation, Outcome, architecture, evaluate, make_filter,
};

const WRAPPERS: &str = include_str!("data/wrappers.txt");
const SYMBOLS: &str = include_str!("data/symbols.txt");
const FILTER: &str = include_str!("data/selection.txt");
const MARKER: &str = "// banned-api-proof";

fn run(wrappers: &str, symbols: &str, proof: &str, makefile: &str) -> [Observation; 5] {
    evaluate(Inputs {
        temporary_file_system: wrappers,
        banned_symbols: symbols,
        banned_api_violations: proof,
        makefile,
    })
}

fn failed(row: &Observation, kind: FailureKind) -> &str {
    let Outcome::Failed {
        kind: actual,
        message,
    } = &row.outcome
    else {
        panic!("expected failure in {}", row.display_name)
    };
    assert_eq!(*actual, kind);
    assert!(!message.is_empty());
    message
}

fn wrapper(source: &str) -> Observation {
    let [first, ..] = architecture(source, SYMBOLS, MARKER);
    first
}

#[test]
fn original_identities_are_emitted_in_execution_order() {
    let proof = format!("{MARKER}\n").repeat(27);
    let rows = run(WRAPPERS, SYMBOLS, &proof, FILTER);
    let expected = include_str!("data/identities.tsv")
        .lines()
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), expected.len());
    for (row, line) in rows.iter().zip(expected) {
        assert_eq!(
            [
                row.assembly,
                row.class_name,
                row.method_name,
                row.display_name.as_str(),
                row.test_id
            ]
            .join("\t"),
            line
        );
        assert_eq!(row.outcome, Outcome::Passed, "{}", row.display_name);
    }
    assert_eq!(architecture(WRAPPERS, SYMBOLS, &proof), rows[..4]);
    assert_eq!(make_filter(FILTER), rows[4]);
}

#[test]
fn an_early_failure_does_not_skip_other_cases_or_carry_over() {
    let bad = WRAPPERS.replace("EnsureTemporaryPath(path)", "path");
    let rows = run(&bad, "", "", "CHECK_FAST_FILTER := ");
    let errors = rows
        .iter()
        .map(|r| failed(r, FailureKind::Assertion))
        .collect::<Vec<_>>();
    assert_eq!(
        errors[0],
        "Assert.IsType() Failure: Value is not the exact type\nExpected: typeof(Microsoft.CodeAnalysis.CSharp.Syntax.InvocationExpressionSyntax)\nActual:   typeof(Microsoft.CodeAnalysis.CSharp.Syntax.IdentifierNameSyntax)"
    );
    assert_eq!(
        errors[1],
        "Assert.True() Failure\nExpected: True\nActual:   False"
    );
    assert!(errors[2].starts_with("Assert.All() Failure: 8 out of 8"));
    assert_eq!(
        errors[3],
        "Assert.Equal() Failure: Values differ\nExpected: 27\nActual:   0"
    );
    assert_eq!(
        errors[4],
        "Assert.False() Failure\nExpected: False\nActual:   True"
    );
    let recovered = run(WRAPPERS, SYMBOLS, &format!("{MARKER}\n").repeat(27), FILTER);
    assert!(recovered.iter().all(|r| r.outcome == Outcome::Passed));
}

#[test]
fn select_direct_nested_methods_and_one_real_qualified_invocation() {
    for (source, reason) in [
        ("class Missing {}", "no matching element"),
        (
            "class TemporaryFileSystem {} class TemporaryFileSystem {}",
            "more than one matching element",
        ),
    ] {
        assert_eq!(
            failed(&wrapper(source), FailureKind::InvalidOperation),
            format!("System.InvalidOperationException : Sequence contains {reason}")
        );
    }
    let empty = wrapper("class TemporaryFileSystem { class A { class B { void M(){} } } }");
    assert_eq!(
        failed(&empty, FailureKind::Assertion),
        "Assert.NotEmpty() Failure: Collection was empty"
    );
    let operation = "System.IO.File.Exists(EnsureTemporaryPath(path))";
    for changed in [
        "false",
        "Other.File.Exists(path)",
        "global::System.IO.File.Exists(path)",
        "System  .IO.File.Exists(path)",
    ] {
        let row = wrapper(&WRAPPERS.replace(operation, changed));
        assert!(
            failed(&row, FailureKind::Assertion).contains("did not contain any matching items")
        );
    }
    let duplicate = wrapper(&WRAPPERS.replace(operation, &format!("{operation} || {operation}")));
    assert!(failed(&duplicate, FailureKind::Assertion).ends_with("Match indices: 0, 2"));
}

#[test]
fn guard_expression_parameter_and_error_precedence() {
    let change = |s: &str| wrapper(&WRAPPERS.replace("EnsureTemporaryPath(path)", s));
    assert_eq!(
        failed(&change("Wrong(abc, def)"), FailureKind::Assertion),
        "Assert.Equal() Failure: Strings differ\n           ↓ (pos 0)\nExpected: \"EnsureTemporaryPath\"\nActual:   \"Wrong\"\n           ↑ (pos 0)"
    );
    assert_eq!(
        failed(&change("EnsureTemporaryPath()"), FailureKind::Assertion),
        "Assert.Single() Failure: The collection was empty"
    );
    assert_eq!(
        failed(
            &change("EnsureTemporaryPath(path, other)"),
            FailureKind::Assertion
        ),
        "Assert.Single() Failure: The collection contained 2 items\nCollection: [path, other]"
    );
    assert_eq!(
        failed(
            &change("EnsureTemporaryPath(paths)"),
            FailureKind::Assertion
        ),
        "Assert.Equal() Failure: Strings differ\nExpected: \"path\"\nActual:   \"paths\"\n               ↑ (pos 4)"
    );
    assert!(
        failed(
            &change("(EnsureTemporaryPath(path))"),
            FailureKind::Assertion
        )
        .contains("ParenthesizedExpressionSyntax")
    );
    assert!(failed(&change(""), FailureKind::ArgumentOutOfRange).contains("Parameter 'index'"));
    for expr in [
        "EnsureTemporaryPath(/* comment */ path)",
        "path: EnsureTemporaryPath(path)",
        "EnsureTemporaryPath(path: path)",
    ] {
        assert_eq!(change(expr).outcome, Outcome::Passed);
    }
    for (expression, kind) in [
        ("this", "ThisExpressionSyntax"),
        ("default(string)", "DefaultExpressionSyntax"),
        ("new[] {path}", "ImplicitArrayCreationExpressionSyntax"),
        ("await f(path)", "AwaitExpressionSyntax"),
        ("path switch { _ => path }", "SwitchExpressionSyntax"),
    ] {
        assert!(
            failed(&change(expression), FailureKind::Assertion).ends_with(&format!(".{kind})"))
        );
    }
    let raw = wrapper(
        &WRAPPERS
            .replace("string path", "string @path")
            .replace("TemporaryPath(path)", "TemporaryPath(@path)"),
    );
    assert!(failed(&raw, FailureKind::Assertion).contains("Actual:   \"@path\""));
}

#[test]
fn active_branches_and_syntax_boundaries() {
    let branch = |cond: &str| {
        wrapper(&format!(
            "{WRAPPERS}\n#if {cond}\nclass TemporaryFileSystem {{}}\n#else\nclass Other {{}}\n#endif\n"
        ))
    };
    assert_eq!(branch("false").outcome, Outcome::Passed);
    assert_eq!(branch("DEBUG").outcome, Outcome::Passed);
    failed(&branch("true"), FailureKind::InvalidOperation);
    assert_eq!(branch("DEBUG || TRACE").outcome, Outcome::Passed);
    failed(
        &branch("(false == !true) && (true || NO)"),
        FailureKind::InvalidOperation,
    );
    let duplicate = "class TemporaryFileSystem {}";
    let source = format!(
        "#define FLAG\n{WRAPPERS}\n#if false\n#if true\n{duplicate}\n#endif\n#elif FLAG && !DEBUG\n{duplicate}\n#else\nclass B {{}}\n#endif\n"
    );
    failed(&wrapper(&source), FailureKind::InvalidOperation);
    assert_eq!(
        wrapper(&source.replace("#define FLAG", "#define FLAG\n#undef FLAG")).outcome,
        Outcome::Passed
    );
    assert_eq!(
        wrapper(WRAPPERS.trim_end().strip_suffix('}').unwrap()).outcome,
        Outcome::Passed
    );
    failed(
        &wrapper("class TemporaryFileSystem { { = "),
        FailureKind::UnsupportedSyntax,
    );
}

#[test]
fn each_symbol_is_required_verbatim_in_set_order_independent_of_duplicates() {
    for line in SYMBOLS.lines().skip(7) {
        let replaced = SYMBOLS.replace(line, &format!("{line} "));
        let [_, _, time, _] = architecture(WRAPPERS, &replaced, MARKER);
        let msg = failed(&time, FailureKind::Assertion);
        if line.starts_with("T:System.Diagnostics.Stopwatch;") {
            assert!(msg.starts_with("Assert.Contains() Failure: Item not found in set"));
        } else {
            assert!(msg.starts_with("Assert.All() Failure: 1 out of 8"));
        }
    }
    let mut lines = SYMBOLS.lines().rev().collect::<Vec<_>>();
    lines.push(lines[0]);
    let [_, _, time, _] = architecture(WRAPPERS, &lines.join("\r\n"), MARKER);
    assert_eq!(time.outcome, Outcome::Passed);
}

#[test]
fn marker_count_is_independent_of_the_diagnostic_probe() {
    for separator in ["\n", "\r\n", "\r"] {
        let proof = format!("{MARKER} {MARKER}{separator}").repeat(27);
        let [_, probe, _, count] = architecture(WRAPPERS, SYMBOLS, &proof);
        assert_eq!(probe.outcome, Outcome::Passed);
        assert_eq!(count.outcome, Outcome::Passed);
    }
    for n in [1, 26, 28] {
        let [_, probe, _, count] =
            architecture(WRAPPERS, SYMBOLS, &format!("{MARKER}\n").repeat(n));
        assert_eq!(probe.outcome, Outcome::Passed);
        assert_eq!(
            failed(&count, FailureKind::Assertion),
            format!("Assert.Equal() Failure: Values differ\nExpected: 27\nActual:   {n}")
        );
    }
}

#[test]
fn filter_selection_preserves_exact_prefix_and_removes_only_empty_segments() {
    let duplicate = make_filter(&FILTER.repeat(2));
    assert!(failed(&duplicate, FailureKind::Assertion).ends_with("Match indices: 0, 1"));
    let absent = make_filter("all:\n");
    assert_eq!(
        failed(&absent, FailureKind::Assertion),
        "Assert.Single() Failure: The collection did not contain any matching items\nExpected:   (predicate expression)\nCollection: [\"all:\", \"\"]"
    );
    for input in [
        format!(" {FILTER}"),
        FILTER.replace('|', "| |"),
        FILTER.replace("ArchitectureTests", "Other"),
        format!("{}|Extra", FILTER.trim_end()),
        FILTER.split('|').next().unwrap().to_owned(),
    ] {
        failed(&make_filter(&input), FailureKind::Assertion);
    }
    assert_eq!(
        make_filter(&FILTER.replace('|', "||")).outcome,
        Outcome::Passed
    );
}

#[test]
fn preprocessor_symbols_use_identifier_values_in_both_directions() {
    for (name, test) in [(r"\u0041", "A"), ("A", r"\u0041"), (r"\U00000041", "A")] {
        let source = format!(
            "#define {name}\n{}",
            WRAPPERS.replace(
                "EnsureTemporaryPath(path)",
                &format!("\n#if {test}\npath\n#else\nEnsureTemporaryPath(path)\n#endif\n")
            )
        );
        assert!(
            failed(&wrapper(&source), FailureKind::Assertion).ends_with(".IdentifierNameSyntax)")
        );
        let disabled = source.replacen('\n', &format!("\n#undef {test}\n"), 1);
        assert_eq!(wrapper(&disabled).outcome, Outcome::Passed);
    }
}

#[test]
fn format_characters_affect_raw_expressions_but_not_identifier_values() {
    for name in ["Temporary\u{200c}FileSystem", r"Temporary\u200CFileSystem"] {
        let duplicate = wrapper(&format!("{WRAPPERS}\nclass {name} {{}}"));
        assert_eq!(
            failed(&duplicate, FailureKind::InvalidOperation),
            "System.InvalidOperationException : Sequence contains more than one matching element"
        );
    }
    assert_eq!(
        wrapper(&WRAPPERS.replace("string path", r"string pa\u200cth")).outcome,
        Outcome::Passed
    );
    failed(
        &wrapper(&WRAPPERS.replace(
            "EnsureTemporaryPath(path)",
            "EnsureTempor\u{200c}aryPath(path)",
        )),
        FailureKind::Assertion,
    );
}

#[test]
fn parameter_arrays_supply_the_first_parameter_only_when_alone() {
    let with = |s: &str| wrapper(&WRAPPERS.replace("string path", s));
    assert_eq!(with("params string[] path").outcome, Outcome::Passed);
    assert_eq!(
        with("string path, params string[] remaining").outcome,
        Outcome::Passed
    );
    assert!(
        failed(&with("params string[] other"), FailureKind::Assertion)
            .contains("Expected: \"other\"")
    );
}

#[test]
fn collection_differences_show_the_window_around_the_mismatch() {
    for (extra, width, start) in [
        ("|X|Y", 187, "ArchitectureTests.Re"),
        ("|X|Y|Z", 130, "ArchitectureTests.Ba"),
    ] {
        let row = make_filter(&format!("{}{extra}\n", FILTER.trim_end()));
        let message = failed(&row, FailureKind::Assertion);
        let lines = message.lines().collect::<Vec<_>>();
        assert!(lines[1].starts_with("Expected: [···, "));
        assert!(lines[1].contains(start));
        assert!(lines[2].contains("\"X\", \"Y\""));
        assert_eq!(lines[3], format!("{}↑ (pos 4)", " ".repeat(width)));
    }
}

#[test]
fn collection_strings_limit_the_escaped_utf16_text() {
    for (value, rendered) in [
        (
            format!("{}\tZX", "a".repeat(47)),
            format!("\"{}\\tZ\"···", "a".repeat(47)),
        ),
        (
            format!("{}😀", "a".repeat(49)),
            format!("\"{}�\"···", "a".repeat(49)),
        ),
        ("\u{1}".to_string(), "\"\\x01\"".to_string()),
    ] {
        let make = make_filter(&format!("CHECK_FAST_FILTER := ABC|{value}\n"));
        assert!(failed(&make, FailureKind::Assertion).contains(&format!("\"ABC\", {rendered}]")));
        let [_, _, time, _] = architecture(
            WRAPPERS,
            &format!("{value}\n{}", SYMBOLS.replace("Stopwatch", "wat")),
            MARKER,
        );
        assert!(
            failed(&time, FailureKind::Assertion).contains(&format!("Set:       [{rendered}, "))
        );
    }
}

#[test]
fn conditional_literals_are_classified_after_decoding() {
    for symbol in [r"tr\u0075e", r"\u0074rue", "tr\u{200c}ue"] {
        let conditional = WRAPPERS.replace(
            "EnsureTemporaryPath(path)",
            &format!("\n#if {symbol}\npath\n#else\nEnsureTemporaryPath(path)\n#endif\n"),
        );
        assert!(
            failed(&wrapper(&conditional), FailureKind::Assertion)
                .ends_with(".IdentifierNameSyntax)")
        );
    }
    let disabled = WRAPPERS.replace(
        "EnsureTemporaryPath(path)",
        "\n#if false\n/*open\n#else\npath\n#endif\n",
    );
    assert!(
        failed(&wrapper(&disabled), FailureKind::Assertion).ends_with(".IdentifierNameSyntax)")
    );
}

#[test]
fn diagnostics_keep_original_spans_and_clip_strings_before_escaping() {
    let path = WRAPPERS.replace(
        "TemporaryPath(path)",
        "TemporaryPath(path\n#if true\n+ \"suffix\"\n#endif\n)",
    );
    assert!(
        failed(&wrapper(&path), FailureKind::Assertion)
            .contains(r#"Actual:   "path\n#if true\n+ "suffix"""#)
    );
    let receiver = WRAPPERS.replace(
        "System.IO.File.Exists",
        "System.\n#if true\nIO.\n#endif\nFile.Exists",
    );
    assert!(
        failed(&wrapper(&receiver), FailureKind::Assertion)
            .contains("System.\n#if true\nIO.\n#endif\nFile.Exists")
    );
    let text = WRAPPERS.replace(
        "TemporaryPath(path)",
        &format!(r#"TemporaryPath(path + "abc\\{}")"#, "x".repeat(44)),
    );
    assert!(
        failed(&wrapper(&text), FailureKind::Assertion).contains(&format!(
            r#"Actual:   "path + "abc\\\\{}"···"#,
            "x".repeat(28)
        ))
    );
}

#[test]
fn disabled_text_cannot_hide_unprotected_methods() {
    for junk in ["/*open", "var multi = @\"", "var text = \"\"\""] {
        for alternative in ["#else", "#elif true"] {
            let method = format!(
                "\n#if false\n{junk}\n{alternative}\nbool Other(string path) => System.IO.File.Exists(path);\n#endif\n"
            );
            let source = WRAPPERS.replace("void Delete", &format!("{method}void Delete"));
            assert!(
                failed(&wrapper(&source), FailureKind::Assertion)
                    .ends_with(".IdentifierNameSyntax)")
            );
        }
    }
}

#[test]
fn as_expression_preserves_the_original_argument_type() {
    let source = WRAPPERS.replace("EnsureTemporaryPath(path)", "path as string");
    assert!(
        failed(&wrapper(&source), FailureKind::Assertion).ends_with(".BinaryExpressionSyntax)")
    );
}

#[test]
fn all_csharp_line_terminators_preserve_directive_boundaries() {
    for newline in ["\n", "\r\n", "\r", "\u{85}", "\u{2028}", "\u{2029}"] {
        for directive in ["else", "elif true"] {
            let source=WRAPPERS.replace("void Delete", &format!("#if false\n// unused{newline}#{directive}{newline}bool Other(string path) => System.IO.File.Exists(path);\n#endif{newline}void Delete"));
            assert!(
                failed(&wrapper(&source), FailureKind::Assertion)
                    .ends_with(".IdentifierNameSyntax)")
            );
            let guarded = source.replace(
                "File.Exists(path);",
                "File.Exists(EnsureTemporaryPath(path));",
            );
            assert_eq!(wrapper(&guarded).outcome, Outcome::Passed);
            assert_eq!(
                wrapper(&guarded.replace('\n', newline)).outcome,
                Outcome::Passed
            );
        }
    }
}

#[test]
fn directive_whitespace_and_nested_disabled_comments_keep_live_methods() {
    for prefix in ["\u{feff}#", "\u{1a}#", "#\u{feff}", "#\u{1a}"] {
        let conditional = format!(
            "#if false\n// ignored\n{prefix}else\nbool Other(string path) => System.IO.File.Exists(path);\n#endif\n"
        );
        let source = WRAPPERS.replace("void Delete", &format!("{conditional}void Delete"));
        assert!(
            failed(&wrapper(&source), FailureKind::Assertion).ends_with(".IdentifierNameSyntax)")
        );
    }
    let nested = "#if true\n#if false\n/*\n#endif\nbool Other(string path) => System.IO.File.Exists(path);\n#endif\n";
    let source = WRAPPERS.replace("void Delete", &format!("{nested}void Delete"));
    assert!(failed(&wrapper(&source), FailureKind::Assertion).ends_with(".IdentifierNameSyntax)"));
}

#[test]
fn string_diff_positions_are_independent_for_each_side() {
    let common = "p".repeat(28);
    let expected = format!("{common}a");
    let actual = format!("{common}b{}", "p".repeat(64));
    let source = WRAPPERS
        .replace("string path", &format!("string {expected}"))
        .replace("TemporaryPath(path)", &format!("TemporaryPath({actual})"));
    let row = wrapper(&source);
    let message = failed(&row, FailureKind::Assertion);
    assert!(message.contains(&format!(
        "Expected: \"{expected}\"\nActual:   ···\"{}b{}\"···",
        "p".repeat(20),
        "p".repeat(20)
    )));
    assert!(message.ends_with(&format!("\n{}↑ (pos 28)", " ".repeat(34))));
    let source = WRAPPERS.replace("TemporaryPath(path)", "TemporaryPath(path + \"🪄\")");
    assert!(failed(&wrapper(&source), FailureKind::Assertion).contains(r#""🪄""#));
}

#[test]
fn directive_spacing_applies_to_definitions_and_both_conditional_arms() {
    let guarded = "System.IO.File.Exists(EnsureTemporaryPath(path))";
    let unguarded = "System.IO.File.Exists(path)";
    let method = |arg| format!("bool Other(string path) => {arg};");
    for w in ["\u{1a}", "\u{feff}", "\u{a0}", "\t"] {
        for name in [format!("{w}ON"), format!("ON{w}")] {
            for (definitions, condition) in [
                (format!("#define {name}"), "ON"),
                (format!("#define ON\n#undef {name}"), "!ON"),
            ] {
                let body = format!(
                    "#if {condition}\n{}\n#else\n{}\n#endif\n",
                    method(unguarded),
                    method(guarded)
                );
                let source = format!(
                    "{definitions}\n{}",
                    WRAPPERS.replace("void Delete", &format!("{body}void Delete"))
                );
                assert!(
                    failed(&wrapper(&source), FailureKind::Assertion)
                        .ends_with(".IdentifierNameSyntax)")
                );
            }
        }
        for arm in ["else", "elif tr\\u0075e"] {
            for (test, first, second) in
                [("false", guarded, unguarded), ("true", unguarded, guarded)]
            {
                let body = format!(
                    "{w}#{w}if {test}\r{}\u{85}{w}#{w}{arm} {w}\u{2028}{}\u{2029}#{w}endif\r\n",
                    method(first),
                    method(second)
                );
                let source = WRAPPERS.replace("void Delete", &format!("{body}void Delete"));
                assert!(
                    failed(&wrapper(&source), FailureKind::Assertion)
                        .ends_with(".IdentifierNameSyntax)")
                );
                assert_eq!(
                    wrapper(&source.replace(unguarded, guarded)).outcome,
                    Outcome::Passed
                );
            }
        }
    }
}

#[test]
fn string_diff_repositions_only_the_long_side_at_the_window_boundary() {
    for common in [20, 21, 23, 24, 28, 40, 56] {
        let prefix = "p".repeat(common);
        let short = format!("{prefix}a");
        let long = format!("{prefix}b{}", "y".repeat(52));
        let short_pad = if common > 40 { 54 } else { 11 + common };
        let long_pad = if common > 20 { 34 } else { 11 + common };
        for (left, right, down, up) in [
            (&short, &long, short_pad, long_pad),
            (&long, &short, long_pad, short_pad),
        ] {
            let source = WRAPPERS
                .replace("string path", &format!("string {left}"))
                .replace("TemporaryPath(path)", &format!("TemporaryPath({right})"));
            let row = wrapper(&source);
            let text = failed(&row, FailureKind::Assertion);
            assert_eq!(
                text.lines().nth(1).unwrap(),
                format!("{}↓ (pos {common})", " ".repeat(down))
            );
            assert_eq!(
                text.lines().last().unwrap(),
                format!("{}↑ (pos {common})", " ".repeat(up))
            );
        }
    }
}

#[test]
fn format_characters_inside_symbols_survive_tokenization_in_both_directions() {
    let good = "System.IO.File.Exists(EnsureTemporaryPath(path))";
    let bad = "System.IO.File.Exists(path)";
    for (definitions, condition) in [
        ("#define A\u{feff}B\n", "AB"),
        ("#define AB\n", "A\u{feff}B"),
        ("#define AB\n#undef A\u{feff}B\n", "!AB"),
        ("", "tr\u{feff}ue"),
        ("#define AB\n", "!fa\u{feff}lse && A\u{feff}\u{feff}B"),
        ("#define \u{feff}A\u{feff}B\u{feff}\n", "AB && !A"),
        ("#define AB\n", "A\u{feff}\\u0042"),
        ("#define AB\n", "\\u0041\u{feff}B"),
        ("#define A\u{200c}B\n", "A\u{feff}B"),
        ("#define AB\n", "A\\uFEFFB && tr\\uFEFFue"),
    ] {
        for (first, second) in [(bad, good), (good, bad)] {
            let arms = format!(
                "#if {condition}\nbool Other(string path) => {first};\n#else\nbool Other(string path) => {second};\n#endif\n"
            );
            let source = format!(
                "{definitions}{}",
                WRAPPERS.replace("void Delete", &format!("{arms}void Delete"))
            );
            let row = wrapper(&source);
            if first == good {
                assert_eq!(row.outcome, Outcome::Passed, "{definitions} {condition}");
            } else {
                assert!(failed(&row, FailureKind::Assertion).ends_with(".IdentifierNameSyntax)"));
            }
        }
    }
}

#[test]
fn format_character_attached_to_else_does_not_enable_a_disabled_arm() {
    // A malformed directive is inert in disabled text. Whitespace between
    // the keyword and the format character makes it a valid alternative.
    for (gap, selected) in [("", false), (" ", true)] {
        let arms = format!(
            "\u{feff}#\u{feff}if false\rbool Other(string path) => System.IO.File.Exists(EnsureTemporaryPath(path));\u{85}\u{feff}#\u{feff}else{gap}\u{feff}\u{2028}bool Other(string path) => System.IO.File.Exists(path);\u{2029}#\u{feff}endif\r\n"
        );
        let source = WRAPPERS.replace("void Delete", &format!("{arms}void Delete"));
        if selected {
            assert!(
                failed(&wrapper(&source), FailureKind::Assertion)
                    .ends_with(".IdentifierNameSyntax)")
            );
        } else {
            assert_eq!(wrapper(&source).outcome, Outcome::Passed);
        }
    }
}

#[test]
fn string_differences_escape_only_xunit_shorthands_and_read_through_nul() {
    for (input, shown) in [
        ("\0", r"\0"),
        ("\x07", r"\a"),
        ("\x08", r"\b"),
        ("\t", r"\t"),
        ("\x0b", r"\v"),
        ("\x0c", r"\f"),
        ("\x01", "\x01"),
        ("\x1a", "\x1a"),
        ("\x1b", "\x1b"),
        ("\x1f", "\x1f"),
        ("\x7f", "\x7f"),
        ("🪄", "🪄"),
        (r"\ud83e\ude84", r"\\ud83e\\ude84"),
        ("\u{feff}", "\u{feff}"),
    ] {
        let source = WRAPPERS.replace(
            "TemporaryPath(path)",
            &format!("TemporaryPath(path + \"abc{input}def\")"),
        );
        let row = wrapper(&source);
        assert_eq!(
            failed(&row, FailureKind::Assertion),
            format!(
                "Assert.Equal() Failure: Strings differ\nExpected: \"path\"\nActual:   \"path + \"abc{shown}def\"\"\n               ↑ (pos 4)"
            )
        );
    }
}

#[test]
fn unicode_format_continuations_are_one_token_but_raw_arguments_keep_their_spelling() {
    for mark in [
        "\u{ad}", "\u{61c}", "\u{180e}", "\u{200b}", "\u{200c}", "\u{200d}", "\u{202c}",
        "\u{2060}", "\u{2063}", "\u{2064}", "\u{2066}", "\u{feff}", "\u{fff9}", r"\u00ad",
        r"\u200B", r"\u2060",
    ] {
        let token = format!("A{mark}B");
        let definitions = format!(
            "#if true\n#define {token}\n#if !AB\n#undef AB\n#else\n#define CD\n#endif\n#else\n#undef CD\n#endif"
        );
        let good = "System.IO.File.Exists(EnsureTemporaryPath(path))";
        let bad = "System.IO.File.Exists(path)";
        for (yes, no) in [(bad, good), (good, bad)] {
            let branch = format!(
                "#if !CD\nbool Other(string path) => {no};\n#elif {token} && CD // both\nbool Other(string path) => {yes};\n#else\nbool Other(string path) => {no};\n#endif\n"
            );
            let source = format!(
                "{definitions}\n{}",
                WRAPPERS.replace("void Delete", &format!("{branch}void Delete"))
            );
            let row = wrapper(&source);
            if yes == good {
                assert_eq!(row.outcome, Outcome::Passed, "{mark:?}");
            } else {
                assert!(failed(&row, FailureKind::Assertion).ends_with(".IdentifierNameSyntax)"));
            }
        }
        let class = WRAPPERS
            .replace("TemporaryFileSystem", &format!("Temporary{mark}FileSystem"))
            .replace(good, bad);
        assert!(
            failed(&wrapper(&class), FailureKind::Assertion).ends_with(".IdentifierNameSyntax)")
        );
        let arg = WRAPPERS.replace("TemporaryPath(path)", &format!("TemporaryPath(pa{mark}th)"));
        let displayed = mark.replace('\\', "\\\\");
        assert!(
            failed(&wrapper(&arg), FailureKind::Assertion)
                .contains(&format!("Actual:   \"pa{displayed}th\""))
        );
    }
}

#[test]
fn conditional_prefixes_never_authorize_a_partial_expression() {
    let source = format!("#if true ignored\n{WRAPPERS}\n#endif\n");
    assert_eq!(
        failed(&wrapper(&source), FailureKind::UnsupportedSyntax),
        "incomplete C# preprocessor condition"
    );
    let source = format!("#if true // ignored\n{WRAPPERS}\n#endif\n");
    assert_eq!(wrapper(&source).outcome, Outcome::Passed);
    // Equal-length projected tokens still have distinct original names.
    let source =
        format!("#define A\u{ad}B\n#if A__B\nclass TemporaryFileSystem {{}}\n#endif\n{WRAPPERS}");
    assert_eq!(wrapper(&source).outcome, Outcome::Passed);
}

#[test]
fn disabled_text_scans_the_entire_directive_keyword_before_comparing_it() {
    let bad = "bool Other(string path) => System.IO.File.Exists(path);";
    for tail in [
        "\u{200c}", r"\u200c", "\u{feff}", "\u{200d}", "\u{ad}", "ß", r"\uFEFF",
    ] {
        let hidden = format!("#if false\n#else{tail}\n{bad}\n#endif\n");
        let live = format!("#if false\n#else{tail}\n// ignored\n#else\n{bad}\n#endif\n");
        let inject =
            |text: &str| wrapper(&WRAPPERS.replace("void Delete", &format!("{text}void Delete")));
        assert_eq!(inject(&hidden).outcome, Outcome::Passed, "{tail:?}");
        assert!(failed(&inject(&live), FailureKind::Assertion).ends_with(".IdentifierNameSyntax)"));
    }
    let repeated = format!("#if false\n#else \u{feff}\n// enabled\n#else\n{bad}\n#endif\n");
    let source = WRAPPERS.replace("void Delete", &format!("{repeated}void Delete"));
    assert!(failed(&wrapper(&source), FailureKind::Assertion).ends_with(".IdentifierNameSyntax)"));
}
