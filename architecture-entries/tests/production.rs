//! Drive the same method and file reader as the project runner.
use architecture_entries::METHODS;
use architecture_policy::{FailureKind, File, Observation, Outcome};
use std::{fs, path::PathBuf};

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
        let files: Vec<_> = self
            .files
            .iter()
            .map(|(name, path)| File {
                relative_path: name,
                full_path: path,
            })
            .collect();
        METHODS[0].execute(&files)
    }

    fn pass(&self) {
        assert_eq!(self.run().outcome, Outcome::Passed);
    }

    fn fails(&self, expected: FailureKind, witness: &str) {
        let observed = self.run();
        let Outcome::Failed { kind, message } = observed.outcome else {
            panic!("accepted {witness}")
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
fn aliases_and_qualified_names_need_the_shared_semantic_graph() {
    let mut repo = Repository::new();
    for (using, ty) in [("", "System.String"), ("using S = System.String;", "S")] {
        repo.put(MAIN, &format!("{using} namespace StrataLint.Cli; class Program {{ static void Main({ty}[] args) {{}} }}"));
        repo.fails(
            FailureKind::UnsupportedSyntax,
            "named type requires semantic facts",
        );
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
    repo.put(
        second,
        "namespace StrataLint.Cli; class Program { static int Main() => 1; }",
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
    for broken in [
        "class Program { static void Main(",
        "#if DEBUG\nclass P {static void Main(){}}\n#endif",
        "class Program<T> {static void Main(){}}",
        "class Program {static void Main<T>(){}}",
    ] {
        repo.put(MAIN, broken);
        repo.fails(FailureKind::UnsupportedSyntax, MAIN);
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
