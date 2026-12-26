//! Drive the same method and file reader as the project runner.
use architecture_entries::{METHODS, Observation, Outcome};
use architecture_policy::{FailureKind, File};
use std::{fs, path::PathBuf};

fn references() -> Vec<&'static str> {
    include_str!("references.txt").lines().collect()
}

const APP: &str = "<Project><OutputType>Exe</OutputType></Project>";
const CLI: &str = "tools/StrataLint.Cli/StrataLint.Cli.csproj";
const MAIN: &str = "tools/StrataLint.Cli/Program.cs";
const PROGRAM: &str =
    "namespace StrataLint.Cli; static class Program { static void Main(string[] args) {} }";

struct Repository {
    dir: tempfile::TempDir,
    files: Vec<(String, PathBuf)>,
}

impl Repository {
    fn new() -> Self {
        let mut repo = Self {
            dir: tempfile::tempdir().unwrap(),
            files: Vec::new(),
        };
        for (project, namespace, class) in [
            ("TestEvidence", "TestEvidence", "Program"),
            ("Scribe", "Scribe", "ScribeProgram"),
            ("Lean", "EngineeringScope", "LeanProgram"),
            ("FileMap", "FileMap", "FileMapProgram"),
            ("Cli", "Cli", "Program"),
        ] {
            let base = format!("tools/StrataLint.{project}");
            repo.put(&format!("{base}/StrataLint.{project}.csproj"), APP);
            repo.put(&format!("{base}/Program.cs"), &format!(
                "namespace StrataLint.{namespace}; static class {class} {{ public static int Main(string[] args) => 0; }}"
            ));
        }
        repo
    }

    fn put(&mut self, name: &str, text: &str) {
        if let Some((_, path)) = self.files.iter().find(|(n, _)| n == name) {
            fs::write(path, text).unwrap();
        } else {
            // Physical names in an authenticated source catalog need not match the logical paths.
            let path = self.dir.path().join(format!("blob-{}", self.files.len()));
            fs::write(&path, text).unwrap();
            self.files.push((name.to_owned(), path));
        }
    }

    fn run(&self) -> Observation {
        self.run_with(&references())
    }

    fn run_with(&self, refs: &[&str]) -> Observation {
        let files: Vec<_> = self
            .files
            .iter()
            .map(|(name, path)| File {
                relative_path: name,
                full_path: path,
            })
            .collect();
        METHODS[0].execute(&files, refs)
    }

    fn pass(&self) {
        assert_eq!(self.run().outcome, Outcome::Passed);
    }

    fn errors(&self, witness: &str) {
        let row = self.run();
        let Outcome::Error { message } = row.outcome else {
            panic!(
                "expected binding error for {witness}, got {:?}",
                row.outcome
            )
        };
        assert!(message.contains(witness), "{message}");
    }

    fn fails(&self, expected: FailureKind, witness: &str) {
        let observed = self.run();
        let Outcome::Failed { kind, message } = observed.outcome else {
            panic!("expected failure for {witness}, got {:?}", observed.outcome)
        };
        assert_eq!(kind, expected, "{message}");
        assert!(message.contains(witness), "{message}");
    }
}

#[test]
fn original_identity_and_fresh_call_after_xml_and_source_failures() {
    let mut repo = Repository::new();
    let observed = repo.run();
    assert_eq!(observed.assembly, "StrataLint.ArchitectureTests");
    assert_eq!(
        observed.class_name,
        "StrataLint.ArchitectureTests.RetiredLedgerSurfaceTests"
    );
    assert_eq!(
        observed.method_name,
        "TrackedDotnetExecutableEntryPointsAreEnumerated"
    );
    assert_eq!(observed.test_id, "48be99a4-083d-6755-88ed-37b7be6a4b44");
    assert_eq!(
        observed.display_name,
        format!("{}.{}", observed.class_name, observed.method_name)
    );
    assert_eq!(observed.outcome, Outcome::Passed);
    repo.put(CLI, "<invalid");
    repo.fails(FailureKind::UnsupportedSyntax, "blob-8");
    repo.put(
        CLI,
        r#"<Project><Compile Include="../../../out.cs"/></Project>"#,
    );
    repo.fails(
        FailureKind::InvalidOperation,
        "compile include escapes repository root: ../../../out.cs",
    );
    repo.put(CLI, APP);
    fs::remove_file(&repo.files[9].1).unwrap();
    repo.fails(FailureKind::InvalidOperation, "blob-9");
    repo.put(MAIN, PROGRAM);
    assert_eq!(repo.run(), observed);
}

#[test]
fn default_and_explicit_compilation_control_the_actual_method() {
    let mut repo = Repository::new();
    repo.put("tools/tests/a.csproj", "<invalid");
    repo.put(
        "tools/tests/a.cs",
        "static class Extra { static void Main(System.String[] args) {} }",
    );
    repo.put("tools/Library/p.csproj", "<Project/>");
    repo.put(
        "tools/Library/Lib.cs",
        "static class Extra { static void Main(System.String[] args) {} }",
    );
    repo.pass();
    repo.put(
        CLI,
        r#"<Project><OutputType>Exe</OutputType>
        <EnableDefaultCompileItems>false</EnableDefaultCompileItems>
        <EnableDefaultCompileItems>true</EnableDefaultCompileItems>
        <Compile Include="../Linked/**/Ma?n.cs"/></Project>"#,
    );
    repo.fails(
        FailureKind::InvalidOperation,
        &format!("tracked executable project has no discovered C# entry point: {CLI}"),
    );
    repo.put("tools/Linked/sub/Main.cs", PROGRAM);
    repo.put(MAIN, "class Wrong { public static void Main() {} }");
    repo.pass();
    repo.put(
        "tools/Linked/Main.cs",
        "class Another { static int Main() => 0; }",
    );
    repo.fails(
        FailureKind::Assertion,
        "Assert.Equal() Failure: Collections differ",
    );
    repo.put("tools/Linked/Main.cs", "// no entry");
    repo.pass();
}

#[test]
fn ordinary_static_declarations_belong_to_their_own_source() {
    let mut repo = Repository::new();
    repo.put(
        MAIN,
        r#"namespace StrataLint.Cli;
class Program {
    const string S = "public static void Main(string[] args) {}";
    // static void Main() {}
    public int Main() => 1;
    public void Run() { static void Main() {} Main(); }
}"#,
    );
    repo.fails(FailureKind::InvalidOperation, CLI);
    repo.put(
        MAIN,
        r#"namespace StrataLint.Cli {
    class Program { private static int @Main(string[] argv) => 0; }
}"#,
    );
    repo.pass();
    repo.put(
        MAIN,
        r#"namespace StrataLint.Cli;
class Program { static long M\u0061in(string[] argv) => 0; }"#,
    );
    repo.pass();
    repo.put(
        MAIN,
        "namespace StrataLint.Cli; class Program { static string Main(int argc) => null; }",
    );
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(MAIN, PROGRAM);
    repo.pass();
}

#[test]
fn global_statements_reach_comparison_and_empty_executables_fail_first() {
    let mut repo = Repository::new();
    repo.put(
        MAIN,
        "System.Console.WriteLine(1); System.Console.WriteLine(2);",
    );
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(MAIN, PROGRAM);
    repo.put("tools/StrataLint.Cli/Extra.cs", "return 0;");
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put("tools/StrataLint.Cli/Extra.cs", "/* return 0; */");
    repo.pass();
    repo.put("tools/z/P.csproj", APP);
    repo.put("tools/a/P.csproj", APP);
    repo.fails(FailureKind::InvalidOperation, "tools/a/P.csproj");
    repo.put("tools/a/P.csproj", "<P/>");
    repo.put("tools/z/P.csproj", "<P/>");
    repo.pass();
}

#[test]
fn aliases_and_qualified_names_use_the_shared_entry_sites() {
    let mut repo = Repository::new();
    for (using, ty) in [("", "System.String"), ("using S = System.String;", "S")] {
        repo.put(MAIN, &format!("{using} namespace StrataLint.Cli; class Program {{ static void Main({ty}[] args) {{}} }}"));
        repo.pass();
        repo.put(MAIN, PROGRAM);
        repo.pass();
    }
}

#[test]
fn distinct_is_per_description_and_includes_the_owning_project() {
    let mut repo = Repository::new();
    let second = "tools/StrataLint.Cli/Other.cs";
    repo.put(second, PROGRAM);
    repo.pass();
    repo.put(second, &PROGRAM.replace("string[] args", "int value"));
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(second, &PROGRAM.replace("static class", "struct"));
    let Outcome::Error { message } = repo.run().outcome else {
        panic!("incompatible declaring kinds must fail binding");
    };
    assert!(message.contains("conflicting declarations of StrataLint.Cli.Program"));
    assert!(message.contains(MAIN) && message.contains(second));
    repo.put(second, "// no entry");
    repo.pass();
    let partial = PROGRAM.replace("static class", "static partial class");
    repo.put(MAIN, &partial);
    repo.put(second, &partial);
    repo.pass();
    repo.put(
        second,
        "namespace StrataLint.Cli; static partial class Program { static int Main() => 1; }",
    );
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(second, "// no entry");
    repo.put("tools/other/Other.csproj",
        r#"<P><OutputType>WinExe</OutputType><Compile Include="../StrataLint.Cli/Program.cs"/></P>"#);
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put("tools/other/Other.csproj", "<P/>");
    repo.pass();
}

#[test]
fn declaration_names_and_static_interface_implementations() {
    let mut repo = Repository::new();
    repo.put(
        MAIN,
        r#"namespace StrataLint { namespace Cli {
        interface I { static abstract int Main(); }
        class Program : I {
            static int I.Main() => 0;
            static int Ma\u200Cin(string[] args) => 0;
            public int 运行() => 0;
        }
    }}"#,
    );
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(
        MAIN,
        r#"namespace StrataLint { namespace Cli {
        class Program {
            static int I.Main() => 0;
            static int Ma\u200Cin(string[] args) => 0;
            public int 运行() => 0;
        }
    }}"#,
    );
    repo.pass();
}

#[test]
fn incomplete_or_conditional_declarations_report_the_source_and_recover() {
    let mut repo = Repository::new();
    repo.put(MAIN, "class Program<T> {static void Main(){}}");
    repo.fails(FailureKind::Assertion, "Collections differ");
    for broken in [
        "class Program { static void Main(",
        "#if DEBUG\nclass P {static void Main(){}}\n#endif",
        "class Program {static void Main<T>(){}}",
    ] {
        repo.put(MAIN, broken);
        repo.errors(MAIN);
        repo.put(MAIN, PROGRAM);
        repo.pass();
    }
}

#[test]
fn project_values_respect_xml_reader_whitespace_boundaries() {
    let mut repo = Repository::new();
    for (attrs, text, executable) in [
        ("", "E<!--x--> <!--y-->xe", true),
        ("", "E<a/> <b/>xe", true),
        ("", "E<!--x-->\t\r\n<?pi x?>xe", true),
        ("", "E<!--x-->  xe", false),
        ("", "E x<!--y-->e", false),
        ("", "E<!--x-->\u{a0}<!--y-->xe", false),
        ("", "E<![CDATA[ ]]>xe", false),
        ("", "E<![CDATA[x]]>e", true),
        ("", "E<!--x--> <![CDATA[x]]> <!--y-->e", true),
        ("", "E<!--x-->&#x78;<!--y-->e", true),
        ("xml:space='preserve'", "E<!--x--> <!--y-->xe", false),
        (
            "xml:space='preserve'",
            "E<a xml:space='default'> </a>xe",
            true,
        ),
        (
            "xml:space='default'",
            "E<a xml:space='preserve'> </a>xe",
            false,
        ),
    ] {
        repo.put(
            CLI,
            &format!("<P {attrs}><OutputType>{text}</OutputType></P>"),
        );
        if executable {
            repo.pass();
        } else {
            repo.fails(FailureKind::Assertion, "Collections differ");
        }
    }
    for (attrs, disabled) in [("", true), ("xml:space='preserve'", false)] {
        repo.put(CLI,&format!("<P><OutputType>Exe</OutputType><EnableDefaultCompileItems {attrs}>fal<!--x--> \n<!--y-->se</EnableDefaultCompileItems></P>"));
        if disabled {
            repo.fails(FailureKind::InvalidOperation, CLI);
        } else {
            repo.pass();
        }
    }
    repo.put(CLI, APP);
    repo.pass();
}

#[test]
fn extension_and_conditional_modifiers_use_the_bound_static_flag() {
    let mut repo = Repository::new();
    let extra = "tools/StrataLint.Cli/Extra.cs";
    let extension = "namespace N; public static class Extensions {
        extension(string s) { public static int Main(int a) => 42; }
    }";
    repo.put(extra, extension);
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(extra, &extension.replace("static int", "int"));
    repo.pass();

    let conditional = "namespace StrataLint.Cli; public class Program {
        public
#if false
        static
#endif
        int Main(string[] args) => 0;
    }";
    repo.put(MAIN, conditional);
    repo.fails(FailureKind::InvalidOperation, CLI);
    repo.put(MAIN, &conditional.replace("false", "true"));
    repo.pass();
    repo.put(MAIN, PROGRAM);
    let other = conditional.replace("Program", "Other");
    repo.put(extra, &other);
    repo.pass();
    repo.put(extra, &other.replace("false", "true"));
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(extra, &other.replace("false", "UNKNOWN"));
    repo.errors(extra);
    repo.put(extra, &other);
    repo.pass();
}

#[test]
fn shadowed_names_and_unrelated_parameter_types_cannot_supply_the_expected_entry() {
    let mut repo = Repository::new();
    let other = "tools/StrataLint.Cli/Other.cs";
    repo.put(
        other,
        "namespace StrataLint.Cli.System; public class String {}",
    );
    repo.pass();
    repo.put(MAIN, &PROGRAM.replace("string", "System.String"));
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(MAIN, &PROGRAM.replace("string", "global::System.String"));
    repo.pass();
    repo.put(other, "namespace Example; public class Value {}");
    for bound in ["Example.Value", "System.Int32"] {
        repo.put(
            MAIN,
            &format!("using S = {bound}; {}", PROGRAM.replace("string", "S")),
        );
        repo.fails(FailureKind::Assertion, "Collections differ");
    }
    repo.put(
        MAIN,
        &PROGRAM.replace("string", "\n/// documentation\nstring"),
    );
    repo.pass();
    repo.put(MAIN, &PROGRAM.replace("Main", "Ma\u{200c}in"));
    repo.pass();
}

#[test]
fn metadata_errors_preserve_identity_and_all_diagnostics_across_recovery() {
    let mut repo = Repository::new();
    let expected = repo.run();
    let mut refs = references();
    refs.retain(|name| *name != "System.String");
    let missing = repo.run_with(&refs);
    let Outcome::Error { message } = &missing.outcome else {
        panic!("{missing:?}")
    };
    assert!(message.contains(MAIN), "{message}");
    assert!(message.contains("System.String"), "{message}");
    assert!(
        message.contains("tools/StrataLint.FileMap/Program.cs"),
        "{message}"
    );
    assert_eq!(missing.assembly, expected.assembly);
    assert_eq!(missing.class_name, expected.class_name);
    assert_eq!(missing.method_name, expected.method_name);
    assert_eq!(missing.test_id, expected.test_id);
    assert_eq!(missing.display_name, expected.display_name);
    repo.pass();
    refs.extend(["System.String", "System.Int32"]);
    let duplicate = repo.run_with(&refs);
    let Outcome::Error { message } = &duplicate.outcome else {
        panic!("{duplicate:?}")
    };
    assert!(message.contains("<references>"), "{message}");
    assert!(message.contains("System.Int32"), "{message}");
    repo.pass();
    repo.put(
        "tools/StrataLint.Cli/Other.cs",
        "namespace X { public class Value {} } namespace Y { public class Value {} }",
    );
    repo.put(
        MAIN,
        &format!("using X; using Y; {}", PROGRAM.replace("string", "Value")),
    );
    repo.errors("ambiguous imported type Value");
    repo.put(MAIN, PROGRAM);
    assert_eq!(repo.run(), expected);
}

#[test]
fn conclusive_missing_entry_follows_all_reads_and_precedes_unrelated_binding() {
    let mut repo = Repository::new();
    repo.put("tools/A/a.csproj", APP);
    repo.put("tools/Lib/lib.csproj", "<P/>");
    repo.put(
        "tools/Lib/File.cs",
        "global using Missing.Namespace; class T {}",
    );
    repo.fails(FailureKind::InvalidOperation, "tools/A/a.csproj");
    fs::remove_file(&repo.files.last().unwrap().1).unwrap();
    repo.fails(FailureKind::InvalidOperation, "blob-12");
    repo.put("tools/Lib/File.cs", "using Missing.Namespace; class T {}");
    repo.put("tools/A/a.csproj", "<P/>");
    repo.put("tools/Z/z.csproj", APP);
    repo.fails(FailureKind::InvalidOperation, "tools/Z/z.csproj");
    repo.put(
        "tools/Lib/File.cs",
        "global using Missing.Namespace; class T {}",
    );
    repo.errors("tools/Lib/File.cs");
    repo.put("tools/Lib/File.cs", "class T {}");
    repo.fails(FailureKind::InvalidOperation, "tools/Z/z.csproj");
    repo.put("tools/Z/z.csproj", "<P/>");
    repo.pass();
}

#[test]
fn escaped_global_requires_a_namespace_alias() {
    let mut repo = Repository::new();
    let body = PROGRAM.replace("string", "@global::System.String");
    repo.put(MAIN, &body);
    repo.errors("unknown alias global");
    repo.put(MAIN, PROGRAM);
    repo.pass();
}

#[test]
fn escaped_global_uses_the_declared_alias_target() {
    let mut repo = Repository::new();
    let body = PROGRAM.replace("string", "@global::System.String");
    repo.put(
        "tools/StrataLint.Cli/Other.cs",
        "namespace Example.System; public class String {}",
    );
    repo.put(MAIN, &format!("using @global = Example; {body}"));
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(MAIN, &PROGRAM.replace("string", "global::System.String"));
    repo.pass();
}

#[test]
fn local_imports_in_an_unrelated_library_do_not_determine_executable_entries() {
    let mut repo = Repository::new();
    let support = "tools/Library/Support.cs";
    let other = "tools/StrataLint.Scribe/Program.cs";
    let scribe =
        "namespace StrataLint.Scribe; class ScribeProgram { static void Main(string[] args) {} }";
    repo.put("tools/Library/Library.csproj", "<Project/>");
    repo.put(support, "using StrataLint.Cli; class Support {}");
    repo.pass();
    repo.put(
        CLI,
        r#"<P>
        <OutputType>Exe</OutputType>
        <EnableDefaultCompileItems>false</EnableDefaultCompileItems>
        <Compile Include="../StrataLint.Scribe/**/*.cs"/>
    </P>"#,
    );
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(other, &scribe.replace("Main(", "Run("));
    repo.fails(FailureKind::InvalidOperation, CLI);
    repo.put(other, scribe);
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(CLI, APP);
    repo.pass();
}

#[test]
fn global_and_signature_imports_still_affect_entry_binding() {
    let mut repo = Repository::new();
    let support = "tools/Library/Support.cs";
    repo.put("tools/Library/Library.csproj", "<Project/>");
    repo.put(support, "global using S = System.String;");
    repo.put(MAIN, &PROGRAM.replace("string", "S"));
    repo.pass();
    repo.put(support, "global using S = System.Int32;");
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(support, "global using S = Missing.Type;");
    repo.errors(support);
    repo.put(support, "using StrataLint.Unrelated; class Support {}");
    repo.put(
        MAIN,
        &format!("using S = Missing.Type; {}", PROGRAM.replace("string", "S")),
    );
    repo.errors(MAIN);
    repo.put(MAIN, PROGRAM);
    repo.pass();
}

#[test]
fn constructed_imports_and_a_real_escaped_alias_preserve_original_targets() {
    let mut repo = Repository::new();
    repo.put(MAIN, "global using @global = global::System;
        public class String {}
        namespace StrataLint.Cli { static class Program { static void Main(@global::String[] a) {} } }");
    repo.pass();
    let source = "using static X.Outer<int>; using static X.Outer<string>;
        namespace X { public class Outer<T> { public class Inner {} } }
        namespace StrataLint.Cli { class Program { static void Main(Inner[] args) {} } }";
    repo.put(MAIN, source);
    repo.errors("ambiguous");
    repo.put(MAIN, &source.replace("using static X.Outer<string>;", ""));
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(MAIN, PROGRAM);
    repo.pass();
}

#[test]
fn scoped_value_overloads_are_counted_only_for_their_executable_owner() {
    let mut repo = Repository::new();
    let library = "tools/Lib/Extra.cs";
    repo.put("tools/Lib/Lib.csproj", "<Project/>");
    let extra =
        "namespace N; ref struct V {} static class E { static int Main(this scoped V x) => 0; }";
    repo.put(library, extra);
    repo.pass();
    repo.put(library, "");
    let cli = "tools/StrataLint.Cli/Extra.cs";
    repo.put(cli, extra);
    repo.fails(FailureKind::Assertion, "Collections differ");
    repo.put(cli, &extra.replace("scoped V", "scoped Missing"));
    repo.errors("unresolved name Missing");
    repo.put(cli, "");
    repo.pass();
}

#[test]
fn unmarked_utf16_project_precedes_later_read_failures() {
    let repo = Repository::new();
    let path = |name: &str| &repo.files.iter().find(|(n, _)| n == name).unwrap().1;
    let xml = path(CLI);
    let main = path(MAIN);
    let source = fs::read(main).unwrap();
    let original = repo.run();
    assert_eq!(original.outcome, Outcome::Passed);
    for encode in [u16::to_le_bytes, u16::to_be_bytes] {
        let bytes: Vec<u8> = APP.encode_utf16().flat_map(encode).collect();
        fs::write(xml, &bytes).unwrap();
        assert_eq!(repo.run(), original);
        fs::remove_file(main).unwrap();
        repo.fails(FailureKind::InvalidOperation, main.to_str().unwrap());
        fs::write(xml, &bytes[..bytes.len() - 1]).unwrap();
        repo.fails(FailureKind::UnsupportedSyntax, xml.to_str().unwrap());
        fs::write(main, &source).unwrap();
        fs::write(xml, APP).unwrap();
        assert_eq!(repo.run(), original);
    }
}

#[test]
fn reference_acquisition_is_after_all_selected_reads_and_before_binding() {
    let mut repo = Repository::new();
    let execute = |repo: &Repository, expected, error: Option<&str>| {
        let files: Vec<_> = repo
            .files
            .iter()
            .map(|(name, path)| File {
                relative_path: name,
                full_path: path,
            })
            .collect();
        let mut calls = 0;
        let result = METHODS[0].execute_with(&files, || {
            calls += 1;
            match error {
                Some(message) => Err(message.to_owned()),
                None => Ok(references().into_iter().map(str::to_owned).collect()),
            }
        });
        assert_eq!(calls, expected);
        result
    };
    assert_eq!(execute(&repo, 1, None), repo.run());
    let problem = "reference scope unavailable";
    assert_eq!(
        execute(&repo, 1, Some(problem)).outcome,
        Outcome::Error {
            message: problem.into()
        }
    );
    let path = repo
        .files
        .iter()
        .find(|(s, _)| s == MAIN)
        .unwrap()
        .1
        .clone();
    let original = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let failed = execute(&repo, 0, Some(problem));
    assert!(matches!(failed.outcome, Outcome::Failed { .. }));
    assert_eq!(failed, repo.run());
    repo.put(CLI, "<Project>");
    let failed = execute(&repo, 0, Some(problem));
    assert!(matches!(
        failed.outcome,
        Outcome::Failed {
            kind: FailureKind::UnsupportedSyntax,
            ..
        }
    ));
    assert_eq!(failed, repo.run());
    repo.put(CLI, APP);
    fs::write(path, original).unwrap();
    assert_eq!(execute(&repo, 1, None).outcome, Outcome::Passed);
}
