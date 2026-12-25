//! In-process CLI and filesystem tests. Never invoke the SDK or a legacy reader.
use std::{fs, io, path::Path};
use trureturing_trx_evidence::{run, verify};

const SUMMARY: &str = "<ResultSummary outcome='Completed'/>";
const COUNTERS: &str = "<Counters executed='1'/>";
const ROW: &str = "<UnitTestResult testId='1' outcome='Passed'/>";
const DEF: &str =
    "<UnitTest id='1' storage='dir/A.dll'><TestMethod className='N.C' name='M'/></UnitTest>";
const SKIP: &str = "<UnitTestResult testId='2' testName='skip' outcome='NotExecuted'><Message>infrastructure-hang-guard expired &amp; retry</Message></UnitTestResult><UnitTest id='2'/>";
const OK: &str = "TEST_EVIDENCE_ACCEPTED evidence=trx executed=1\n";
const ASSEMBLY: &str = "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly=A evidence=trx executed=1\n";

fn doc(body: &str) -> String {
    format!("<TestRun>{SUMMARY}{COUNTERS}{body}</TestRun>")
}

fn valid() -> String {
    doc(&format!("{ROW}{DEF}"))
}

fn invoke(path: &Path, required: &[&str]) -> (u8, String, String) {
    let mut args = vec![
        "verify-trx".into(),
        "--results-directory".into(),
        path.to_str().unwrap().to_owned(),
    ];
    for name in required {
        args.extend(["--required-assembly".into(), name.to_string()]);
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&args, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn check(xml: &str, expected: &str) {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("canonical.trx");
    fs::write(&file, xml).unwrap();
    let expected = expected.replace("{file}", file.to_str().unwrap());
    let result = if expected.is_empty() {
        (0, OK.to_string(), String::new())
    } else {
        (
            2,
            String::new(),
            format!("TEST_EVIDENCE_FAILED {expected}\n"),
        )
    };
    assert_eq!(invoke(root.path(), &[]), result, "{xml}");
    assert_eq!(fs::read_to_string(&file).unwrap(), xml);
}

#[test]
fn acceptance_counts_rows_and_distinct_methods_separately() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    for (name, ns) in [("one.trx", "Alpha"), ("two.trx", "Beta")] {
        fs::write(dir.join(name), valid().replace("N.C", &format!("{ns}.C"))).unwrap();
    }
    assert_eq!(invoke(dir, &[]), (0, OK.replace("=1", "=2"), String::new()));
    assert_eq!(
        invoke(dir, &["A", "a", "missing", "A"]),
        (
            2,
            format!("{ASSEMBLY}{}", ASSEMBLY.replace("=A ", "=a ")),
            "TEST_EVIDENCE_FAILED TRX has no executed identity from required assembly missing\n"
                .into()
        )
    );
    fs::write(dir.join("three.trx"), valid().replace("A.dll", "a.dll")).unwrap();
    assert_eq!(
        invoke(dir, &["A"]),
        (0, ASSEMBLY.replace("=1", "=2"), String::new())
    );
}

#[test]
fn nonrecursive_case_sensitive_matching_and_retry() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::create_dir(dir.join("a.trx")).unwrap();
    fs::write(dir.join("a.trx/deeper.trx"), valid()).unwrap();
    fs::write(dir.join("ignored.TRX"), valid()).unwrap();
    assert_eq!(
        invoke(dir, &[]).2,
        "TEST_EVIDENCE_FAILED dotnet test produced no TRX evidence\n"
    );
    fs::write(dir.join(".trx"), "<TestRun>").unwrap();
    assert_eq!(
        invoke(dir, &[]).2,
        "TEST_EVIDENCE_FAILED Unexpected end of file has occurred. The following elements are not closed: TestRun. Line 1, position 10.\n"
    );
    fs::write(dir.join(".trx"), valid()).unwrap();
    assert_eq!(invoke(dir, &[]), (0, OK.into(), String::new()));
}

#[test]
fn summary_and_required_count_precede_result_identity() {
    check("<TestRun/>", "Sequence contains no matching element");
    check(
        &valid().replace(SUMMARY, &SUMMARY.repeat(2)),
        "Sequence contains more than one matching element",
    );
    let missing = doc("<UnitTestResult/>");
    check(
        &missing.replace("Completed", "completed"),
        "TRX run summary did not succeed: {file}",
    );
    for value in ["+", "--1", "1.0", "2147483648", "\u{a0}1", "１"] {
        check(
            &missing.replace("executed='1'", &format!("executed='{value}'")),
            "TRX has no executed count: {file}",
        );
    }
    check(&missing, "TRX result has no test identity");
    check(
        &valid().replace(
            COUNTERS,
            "<Counters executed=' +01 ' passed='1' failed='-0' total='anything'/>",
        ),
        "",
    );
}

#[test]
fn duplicate_precedes_outcomes_then_counts_then_definitions() {
    let failed = ROW.replace("Passed", "Failed");
    check(
        &doc(&format!("{failed}{ROW}")),
        "An item with the same key has already been added. Key: 1",
    );
    check(
        &doc(&failed).replace(COUNTERS, "<Counters executed='-1' failed='2'/>"),
        "TRX contains a failed or unknown test outcome: {file}",
    );
    check(
        &doc(ROW).replace(COUNTERS, "<Counters executed='2' passed='1'/>"),
        "TRX executed count disagrees with successful results: {file}",
    );
    for name in ["passed", "failed", "error", "timeout", "aborted"] {
        check(
            &doc(ROW).replace(COUNTERS, &format!("<Counters executed='1' {name}='2'/>")),
            &format!("TRX {name} counter disagrees with successful results: {{file}}"),
        );
    }
    check(&doc(ROW), "TRX result has no matching definition");
}

#[test]
fn guard_only_defers_matching_skips_until_after_local_errors() {
    let skip = doc(SKIP).replace(COUNTERS, "<Counters executed='0'/>");
    check(
        &skip,
        "INFRASTRUCTURE_UNRESOLVED count=1 tests=skip: infrastructure-hang-guard expired & retry",
    );
    check(
        &skip.replace("infrastructure", "Infrastructure"),
        "dotnet test executed zero tests",
    );
    check(
        &doc(&format!("{ROW}{SKIP}<UnitTest id='1'/>")),
        "Sequence contains no matching element",
    );
    check(
        &doc(&format!("{ROW}{DEF}{SKIP}")).replace("<Message>", "<Message/><Message>"),
        "Sequence contains more than one matching element",
    );
    check(
        &doc(&format!("{ROW}{DEF}{SKIP}"))
            .replace("infrastructure-hang", "infrastructure-<b>hang</b>"),
        "INFRASTRUCTURE_UNRESOLVED count=1 tests=skip: infrastructure-hang-guard expired & retry",
    );
}

#[test]
fn immediate_method_and_identity_precedence() {
    let no_storage = valid().replace("storage='dir/A.dll'", "");
    let no_name = no_storage.replace("name='M'", "");
    check(
        &no_name.replace("className='N.C'", ""),
        "TRX test has no class identity",
    );
    check(&no_name, "TRX test has no method identity");
    check(&no_storage, "TRX test has no assembly identity");
    check(
        &valid()
            .replace("<TestMethod", "<nested><TestMethod")
            .replace("</UnitTest>", "</nested></UnitTest>"),
        "Sequence contains no matching element",
    );
}

#[test]
fn local_elements_and_unqualified_attributes_are_distinct() {
    let xml = valid()
        .replace("<TestRun>", "<TestRun xmlns='urn:root' xmlns:p='urn:test'>")
        .replace("<Counters", "<p:Counters p:executed='0'");
    check(&xml, "");
    check(
        &xml.replace(" executed='1'", ""),
        "TRX has no executed count: {file}",
    );
    check(
        &xml.replace(" testId=", " p:testId="),
        "TRX result has no test identity",
    );
    check(
        &xml.replace(" storage=", " p:storage="),
        "TRX test has no assembly identity",
    );
}

#[test]
fn internal_defaults_and_diagnostics_survive_the_command_path() {
    let decl = "<!DOCTYPE TestRun [<!ATTLIST Counters executed CDATA '1'>]>";
    check(
        &format!("{decl}{}", valid().replace(" executed='1'", "")),
        "",
    );
    check(
        "<TestRun>𐐀</Bad>",
        "The 'TestRun' start tag on line 1 position 2 does not match the end tag of 'Bad'. Line 1, position 14.",
    );
    check(
        "<TestRun>&#xD800;</TestRun>",
        "'�', hexadecimal value 0xD800, is an invalid character. Line 1, position 13.",
    );
    check(
        "<TestRun xmlns:x=''/>",
        "Invalid namespace declaration. Line 1, position 18.",
    );
    check(
        &valid().replace(
            "</TestRun>",
            "<!-- &#xD800; --><![CDATA[&#xD800;]]></TestRun>",
        ),
        "",
    );
}

#[test]
fn options_reject_bad_pairs_before_reading() {
    for (args, why) in [
        (vec![], "--results-directory is required"),
        (
            vec!["--results-directory"],
            "verify-trx options must be --name value pairs",
        ),
        (
            vec!["--results-directory", "no", "--results-directory", "yes"],
            "unknown verify-trx option: --results-directory",
        ),
        (
            vec!["--required-assembly", "  "],
            "unknown verify-trx option: --required-assembly",
        ),
    ] {
        let args: Vec<_> = std::iter::once("verify-trx")
            .chain(args)
            .map(str::to_string)
            .collect();
        let mut error = Vec::new();
        assert_eq!(run(&args, &mut Vec::new(), &mut error), 2);
        assert_eq!(error, format!("TEST_EVIDENCE_FAILED {why}\n").as_bytes());
    }
}

#[test]
fn write_failures_do_not_panic_or_report_success() {
    struct Closed;
    impl io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("result.trx"), valid()).unwrap();
    assert!(verify(root.path(), &[], &mut Closed).is_err());
    assert_eq!(run(&["verify-trx".into()], &mut Closed, &mut Closed), 2);
}

#[test]
fn message_whitespace_preserves_cdata_and_inherited_space() {
    let text = "infrastructure-hang-guard expired";
    let pending = format!("INFRASTRUCTURE_UNRESOLVED count=1 tests=skip: {text}");
    let xml = doc(&format!("{ROW}{DEF}{SKIP}"));
    let render = |value: &str| xml.replace("infrastructure-hang-guard expired &amp; retry", value);
    for prefix in [" ", "\r\n  ", "&#x20;", "<b> </b>"] {
        check(&render(&format!("{prefix}<![CDATA[{text}]]>  ")), &pending);
    }
    check(
        &render(" <![CDATA[infrastructure-hang-guard]]> expired"),
        &pending,
    );
    check(
        &render("<![CDATA[infrastructure-hang-guard]]> <![CDATA[expired]]>"),
        "",
    );
    for prefix in ["\u{a0}", "<![CDATA[ ]]>", "<b xml:space=' preserve '> </b>"] {
        check(&render(&format!("{prefix}<![CDATA[{text}]]>")), "");
    }
    let indented = render(&format!(" <![CDATA[{text}]]>"))
        .replace("<TestRun>", "<TestRun xml:space='preserve'>");
    check(&indented, "");
    check(
        &indented.replace("<Message>", "<Message xml:space='default'>"),
        &pending,
    );
    check(&render(&format!(" {text}")), "");
}

#[test]
fn every_matching_definition_contributes_its_distinct_pair() {
    let root = tempfile::tempdir().unwrap();
    let b = DEF.replace("A.dll", "B.dll");
    let other = DEF.replace("N.C", "N.D");
    let body = format!("{ROW}{DEF}{other}{b}{DEF}");
    fs::write(root.path().join("one.trx"), doc(&body)).unwrap();
    assert_eq!(invoke(root.path(), &[]), (0, OK.into(), String::new()));
    assert_eq!(
        invoke(root.path(), &["B", "A"]),
        (
            0,
            format!(
                "{}{}",
                ASSEMBLY.replace("=A ", "=B "),
                ASSEMBLY.replace("=1", "=2")
            ),
            String::new()
        )
    );
    check(
        &valid()
            .replace("='1'", "=''")
            .replace("executed=''", "executed='1'")
            .replace("name='M'", "name=''"),
        "",
    );
}

#[test]
fn decoder_retains_first_complete_error_and_checks_closing_name_lookahead() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("error.trx");
    for (prefix, expected) in [
        (
            "<TestRun a=\"1\" a=\"2\"/>",
            "'a' is a duplicate attribute name. Line 1, position 16.",
        ),
        (
            "<TestRun>&oops;</TestRun>",
            "Reference to undeclared entity 'oops'. Line 1, position 11.",
        ),
        (
            "<TestRun></Bad>",
            "Invalid character in the given encoding. Line 1, position 16.",
        ),
        (
            "<TestRun></Bad>    ",
            "The 'TestRun' start tag on line 1 position 2 does not match the end tag of 'Bad'. Line 1, position 12.",
        ),
    ] {
        fs::write(&path, [prefix.as_bytes(), b"\xff"].concat()).unwrap();
        assert_eq!(
            invoke(root.path(), &[]),
            (
                2,
                String::new(),
                format!("TEST_EVIDENCE_FAILED {expected}\n")
            )
        );
    }
    fs::write(&path, b"<TestRun a=\"x\xe2\x82").unwrap();
    assert_eq!(
        invoke(root.path(), &[]).2,
        "TEST_EVIDENCE_FAILED There is an unclosed literal string. Line 1, position 14.\n"
    );
}

#[test]
fn qualified_element_defaults_match_the_lexical_name() {
    for element in ["Counters", "xml:Counters", "xmlns:Counters"] {
        for decl in ["Counters", "xml:Counters", "xmlns:Counters"] {
            let xml = format!(
                "<!DOCTYPE TestRun [<!ATTLIST {decl} executed CDATA '1'>]>{}",
                valid().replace(COUNTERS, &format!("<{element}/>"))
            );
            check(
                &xml,
                if decl == element {
                    ""
                } else {
                    "TRX has no executed count: {file}"
                },
            );
        }
    }
}
