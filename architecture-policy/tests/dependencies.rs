//! Inert PE and metadata fixtures. No code or loader.
use architecture_policy::{
    FailureKind::{self, Assertion, InvalidOperation, UnsupportedSyntax},
    Observation, Outcome,
    dependencies::{Inputs, METHODS, assembly_metadata, evaluate, extract_metadata, metadata_only},
};
use std::{fs, path::PathBuf};

const CASES: [(&str, &str, &str, &[&str]); 5] = [
    (
        "StrataLint.Engine",
        "EngineReferencesExactlyDeclaredDependencies",
        "e0cc2785-0cea-9b68-e7ac-0f04e139ecaa",
        &[
            "YamlDotNet",
            "Trureturing.Truth",
            "Tomlyn",
            "StrataLint.Runtime",
            "StrataLint.Engineering",
            "Pidgin",
            "Microsoft.CodeAnalysis.CSharp",
            "Microsoft.CodeAnalysis",
            "Dunet",
        ],
    ),
    (
        "StrataLint",
        "CliReferencesExactlyConfigurationEngineScribeTestEvidenceTomlynAndTruth",
        "ce8d24ee-3c2d-d000-14d4-1a4c9051b676",
        &[
            "Trureturing.Truth",
            "Tomlyn",
            "StrataLint.TestEvidence",
            "StrataLint.Scribe",
            "StrataLint.Runtime",
            "StrataLint.Lean",
            "StrataLint.FileMap",
            "StrataLint.Engine",
            "StrataLint.Configuration",
        ],
    ),
    (
        "StrataLint.TestEvidence",
        "TestEvidenceReferencesOnlyIdentitySchemaAndProcessRuntime",
        "5e7c4204-3fac-4162-7873-6c630b9f48ea",
        &["StrataLint.Runtime", "StrataLint.Engineering"],
    ),
    (
        "StrataLint.Configuration",
        "ConfigurationReferencesExactlyEngineAndYamlDotNet",
        "8179203c-1324-7919-1500-47807a1e1977",
        &["YamlDotNet", "StrataLint.Engine"],
    ),
    (
        "StrataLint.Scribe",
        "ScribeReferencesExactlyEngineJintQuestPdfAndTruth",
        "06f651d0-3239-d35f-7157-d01df6046882",
        &[
            "Trureturing.Truth",
            "StrataLint.Engine",
            "QuestPDF",
            "Microsoft.CodeAnalysis.CSharp",
            "Microsoft.CodeAnalysis",
            "Jint",
        ],
    ),
];
const PROJECT: &str = r#"<Project xmlns:p="urn:p">
  <p:ProjectReference Include="../StrataLint.Runtime/StrataLint.Runtime.csproj"/>
  <ItemGroup><ProjectReference Include="../StrataLint.Engineering/StrataLint.Engineering.csproj"/>
  <ProjectReference p:Include="ignored"/><PackageReference Include="ignored"/></ItemGroup></Project>"#;

fn image(owner: &str, references: &[&str]) -> Vec<u8> {
    // PE32, one section at RVA 0x2000. CLI header at its start, BSJB at +72.
    let mut bytes = vec![0u8; 0x600];
    let mut word = |at: usize, value: u32| bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    word(0, 0x5a4d);
    word(0x3c, 0x80);
    word(0x80, 0x4550);
    word(0x84, 0x0001_014c);
    word(0x94, 0xe0);
    word(0x98, 0x10b);
    word(0x98 + 92, 16);
    word(0x98 + 96 + 14 * 8, 0x2000);
    word(0x98 + 96 + 14 * 8 + 4, 72);
    word(0x178 + 8, 0x400);
    word(0x178 + 12, 0x2000);
    word(0x178 + 16, 0x400);
    word(0x178 + 20, 0x200);
    word(0x200, 72);
    word(0x208, 0x2048);
    word(0x20c, 0x3b8);
    let root = 0x248;
    word(root, 0x424a5342);
    word(root + 12, 4);
    word(root + 20, 2 << 16);
    word(root + 24, 0x40);
    word(root + 28, 0x180);
    word(root + 32, 0x7e23); // #~
    word(root + 36, 0x1c0);
    word(root + 40, 0x1f8);
    let tables = root + 0x40;
    word(tables + 4, 0x0100_0002);
    word(tables + 12, 9); // Assembly and AssemblyRef
    word(tables + 24, 1);
    word(tables + 28, references.len() as u32);
    bytes[root + 44..root + 52].copy_from_slice(b"#Strings");
    let heap = root + 0x1c0;
    let mut next = 1u16;
    let mut name = |field: usize, value: &str| {
        bytes[field..field + 2].copy_from_slice(&next.to_le_bytes());
        let start = heap + usize::from(next);
        bytes[start..start + value.len()].copy_from_slice(value.as_bytes());
        next += value.len() as u16 + 1;
    };
    name(tables + 32 + 18, owner);
    for (i, reference) in references.iter().enumerate() {
        name(tables + 32 + 22 + 20 * i + 14, reference);
    }
    bytes
}

struct Fixture {
    root: tempfile::TempDir,
    project: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("selected.csproj");
        fs::write(&project, PROJECT).unwrap();
        let fixture = Self { root, project };
        for (index, (_, _, _, refs)) in CASES.iter().enumerate() {
            fixture.write(index, refs);
        }
        fixture
    }
    fn path(&self, index: usize) -> PathBuf {
        self.root.path().join(format!("{}.dll", CASES[index].0))
    }
    fn write(&self, index: usize, refs: &[&str]) {
        fs::write(self.path(index), image(CASES[index].0, refs)).unwrap();
    }
    fn inputs(&self) -> Inputs<'_> {
        Inputs {
            assemblies: self.root.path(),
            test_evidence_project: &self.project,
        }
    }
    fn run(&self, index: usize) -> Outcome {
        METHODS[index].execute(self.inputs()).outcome
    }
}
fn failure(outcome: Outcome, expected: FailureKind) -> String {
    let Outcome::Failed { kind, message } = outcome else {
        panic!("unexpected pass")
    };
    assert_eq!(kind, expected);
    message
}

#[test]
fn all_five_identities_and_observations_match_the_project() {
    let fixture = Fixture::new();
    let class = "StrataLint.ArchitectureTests.DependencyDirectionTests";
    for (index, row) in evaluate(fixture.inputs()).into_iter().enumerate() {
        let (_, method, id, _) = CASES[index];
        assert_eq!(
            row,
            Observation {
                assembly: "StrataLint.ArchitectureTests",
                class_name: class,
                method_name: method,
                test_id: id,
                display_name: format!("{class}.{method}"),
                outcome: Outcome::Passed
            }
        );
        assert!(
            !architecture_policy::METHODS
                .iter()
                .any(|m| m.test_id == id || m.method_name == method)
        );
        assert!(
            !architecture_policy::registration::METHODS
                .iter()
                .any(|m| m.test_id == id || m.method_name == method)
        );
    }
}

#[test]
fn direct_references_are_exact_including_tail_and_multiplicity() {
    let fixture = Fixture::new();
    for (index, (_, _, _, references)) in CASES.iter().enumerate() {
        for i in 0..references.len() {
            let mut names = references.to_vec();
            names.remove(i);
            fixture.write(index, &names);
            let pos = references.len() - 1 - i;
            assert!(failure(fixture.run(index), Assertion).contains(&format!("↓ (pos {pos})")));
        }
        let mut duplicate = references.to_vec();
        duplicate.push(references[0]);
        fixture.write(index, &duplicate);
        assert!(
            failure(fixture.run(index), Assertion)
                .ends_with(&format!("↑ (pos {})", references.len()))
        );
        fixture.write(index, references);
        assert_eq!(fixture.run(index), Outcome::Passed);
    }
}

#[test]
fn platform_names_are_ordinal_and_only_system_dot_is_a_prefix() {
    let fixture = Fixture::new();
    let mut names = vec![
        "YamlDotNet",
        "System",
        "System.Collections",
        "System.",
        "StrataLint.Engine",
        "mscorlib",
        "netstandard",
        "Microsoft.CSharp",
        "Microsoft.Win32.Primitives",
    ];
    fixture.write(3, &names);
    assert_eq!(fixture.run(3), Outcome::Passed);
    for extra in [
        "system.IO",
        "SystemX",
        "Microsoft.Win32.Registry",
        "Microsoft.Win32.Primitives.IO",
        "Microsoft.CSharpX",
        "netstandard.X",
        "Mscorlib",
        "Systematic",
    ] {
        names.push(extra);
        fixture.write(3, &names);
        assert!(failure(fixture.run(3), Assertion).contains(extra));
        names.pop();
    }
    fixture.write(3, &["\u{e000}", "\u{10000}", "a", "A"]);
    assert_eq!(
        failure(fixture.run(3), Assertion),
        concat!(
            "Assert.Equal() Failure: Collections differ\n",
            "           ↓ (pos 0)\n",
            "Expected: [\"StrataLint.Engine\", \"YamlDotNet\"]\n",
            "Actual:   [\"A\", \"a\", \"\u{10000}\", \"\u{e000}\"]\n",
            "           ↑ (pos 0)"
        )
    );
}

#[test]
fn test_evidence_checks_the_assembly_before_opening_the_selected_project() {
    let fixture = Fixture::new();
    fs::remove_file(&fixture.project).unwrap();
    fixture.write(2, &["StrataLint.Runtime", "StrataLint.Engine"]);
    assert_eq!(
        failure(fixture.run(2), Assertion),
        concat!(
            "Assert.Equal() Failure: Collections differ\n",
            "           ↓ (pos 0)\n",
            "Expected: [\"StrataLint.Engineering\", \"StrataLint.Runtime\"]\n",
            "Actual:   [\"StrataLint.Engine\", \"StrataLint.Runtime\"]\n",
            "           ↑ (pos 0)"
        )
    );
    fixture.write(2, CASES[2].3);
    assert!(failure(fixture.run(2), InvalidOperation).contains("selected.csproj"));
    fs::write(&fixture.project, "<Project/>").unwrap();
    let mismatch = failure(fixture.run(2), Assertion);
    assert!(mismatch.contains("../StrataLint.Engineering/StrataLint.Engineering."));
    assert!(mismatch.ends_with("Actual:   []"));
    fs::write(
        &fixture.project,
        PROJECT.replace(
            "</Project>",
            "<ProjectReference Include=\"other\"/></Project>",
        ),
    )
    .unwrap();
    assert!(failure(fixture.run(2), Assertion).ends_with("↑ (pos 2)"));
    fs::write(&fixture.project, format!("{PROJECT}<tail")).unwrap();
    failure(fixture.run(2), UnsupportedSyntax);
    fs::write(&fixture.project, PROJECT).unwrap();
    assert_eq!(fixture.run(2), Outcome::Passed);
}

#[test]
fn files_are_read_only_for_the_selected_method_and_failures_do_not_leak() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.path(0)).unwrap();
    fs::write(fixture.path(1), b"not an assembly").unwrap();
    fixture.write(2, &[]);
    fs::write(&fixture.project, "<bad").unwrap();
    fs::write(fixture.path(3), image("Other", CASES[3].3)).unwrap();
    let [a, b, c, d, e] = evaluate(fixture.inputs());
    assert!(failure(a.outcome, InvalidOperation).contains("StrataLint.Engine.dll"));
    failure(b.outcome, UnsupportedSyntax);
    failure(c.outcome, Assertion);
    assert!(
        failure(d.outcome, UnsupportedSyntax)
            .contains("Expected assembly StrataLint.Configuration.")
    );
    assert_eq!(e.outcome, Outcome::Passed);
    assert_eq!(fixture.run(4), Outcome::Passed);
    for (i, (_, _, _, refs)) in CASES.iter().enumerate() {
        fixture.write(i, refs);
    }
    fs::write(&fixture.project, PROJECT).unwrap();
    assert!(
        evaluate(fixture.inputs())
            .iter()
            .all(|r| r.outcome == Outcome::Passed)
    );
}

#[test]
fn reject_incomplete_tables_and_invalid_names_without_dropping_rows() {
    let fixture = Fixture::new();
    let original = image(CASES[3].0, CASES[3].3);
    let tables = 0x248 + 0x40;
    let first_name = tables + 32 + 22 + 14;
    for (at, bad) in [
        (0, &b"XX"[..]),
        (0x248, &b"TSJB"[..]),
        (tables + 24, &[0, 0, 0, 0]),
        (tables + 28, &[255, 255, 255, 255]),
        (first_name, &[255, 255]),
        (first_name, &[0, 0]),
        (0x248 + 0x1c0, &[1]),
        (0x248 + 0x1c0 + 2 + CASES[3].0.len(), &[255]),
    ] {
        let mut bytes = original.clone();
        bytes[at..at + bad.len()].copy_from_slice(bad);
        fs::write(fixture.path(3), bytes).unwrap();
        failure(fixture.run(3), UnsupportedSyntax);
    }
    for i in [0, 63, 128, 0x200, 0x248, 0x300, original.len() - 1] {
        fs::write(fixture.path(3), &original[..i]).unwrap();
        failure(fixture.run(3), UnsupportedSyntax);
    }
    fs::write(fixture.path(3), original).unwrap();
    assert_eq!(fixture.run(3), Outcome::Passed);
}

#[test]
fn reject_an_oversized_directory_even_with_complete_reference_rows() {
    let fixture = Fixture::new();
    let mut bytes = image(CASES[3].0, CASES[3].3);
    bytes[0x20c..0x210].copy_from_slice(&0x3b9u32.to_le_bytes());
    fs::write(fixture.path(3), bytes).unwrap();
    failure(fixture.run(3), UnsupportedSyntax);
}

#[test]
fn reject_competing_table_streams() {
    let fixture = Fixture::new();
    let mut bytes = image(CASES[3].0, CASES[3].3);
    let root = 0x248;
    bytes[root + 33] = b'-';
    fs::write(fixture.path(3), &bytes).unwrap();
    assert_eq!(fixture.run(3), Outcome::Passed);
    bytes[root + 33] = b'~';
    bytes[root + 22] = 3;
    // Add a #- stream after the #Strings header. Move tables four bytes
    // forward to leave space for the third stream header.
    bytes.copy_within(root + 64..root + 64 + 0x17c, root + 68);
    bytes[root + 24] = 68;
    bytes[root + 28] = 0x7c;
    bytes.copy_within(root + 24..root + 36, root + 56);
    bytes[root + 65] = b'-';
    fs::write(fixture.path(3), bytes).unwrap();
    failure(fixture.run(3), UnsupportedSyntax);
}

// Add one Module row, MVID, public key token, user strings and an external
// resource to the inert Assembly and AssemblyRef records used above.
fn complete_image(owner: &str, refs: &[&str], kind: &[u8]) -> Vec<u8> {
    let mut pe = image(owner, refs);
    let root = 0x248;
    let old = root + 0x40;
    let mut tables = pe[old..old + 24].to_vec();
    tables[8] = 1;
    tables.extend_from_slice(&1u32.to_le_bytes());
    tables.extend_from_slice(&pe[old + 24..old + 32]);
    let len = 2 + owner.len() + refs.iter().map(|s| s.len() + 1).sum::<usize>();
    let mut strings = pe[root + 0x1c0..][..len].to_vec();
    tables.extend_from_slice(&[0, 0]);
    tables.extend_from_slice(&(len as u16).to_le_bytes());
    tables.extend_from_slice(&[1, 0, 0, 0, 0, 0]);
    tables.extend_from_slice(&pe[old + 32..][..22 + 20 * refs.len()]);
    tables[68 + 12] = 1; // First AssemblyRef.PublicKeyOrToken
    tables.extend_from_slice(&[0; 4]);
    strings.extend_from_slice(b"fixture.dll\0");
    strings.resize(strings.len().next_multiple_of(4), 0);

    let streams: [(&[u8], &[u8]); 5] = [
        (kind, &tables),
        (b"#Strings", &strings),
        (b"#US", &[0, 7, b'U', 0, b'S', 0, b'R', 0, 0, 0, 0, 0]),
        (b"#GUID", &[1; 16]),
        (b"#Blob", &[0, 8, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0]),
    ];
    let mut data = b"BSJB\x01\0\x01\0\0\0\0\0\x0c\0\0\0v4.0.30319\0\0\0\0\x05\0".to_vec();
    let mut offset = 108u32;
    for (name, bytes) in streams {
        data.extend_from_slice(&offset.to_le_bytes());
        data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        data.extend_from_slice(name);
        data.resize((data.len() + 1).next_multiple_of(4), 0);
        offset += bytes.len() as u32;
    }
    assert_eq!(data.len(), 108);
    for (_, bytes) in streams {
        data.extend_from_slice(bytes);
    }
    pe[0x20c..0x210].copy_from_slice(&offset.to_le_bytes());
    pe[0x218..0x21c].copy_from_slice(&0x23e0u32.to_le_bytes());
    pe[0x21c] = 8;
    pe[root..].fill(0);
    pe[root..root + data.len()].copy_from_slice(&data);
    pe[0x5e0..0x5e8].copy_from_slice(b"resource");
    pe
}

#[test]
fn projection_keeps_exact_streams_and_separates_inputs() {
    let (owner, _, _, refs) = CASES[0];
    for kind in ["#~", "#-"] {
        let pe = complete_image(owner, refs, kind.as_bytes());
        let source = assembly_metadata(&pe, owner).unwrap();
        let bytes = extract_metadata(&pe, owner).unwrap();
        let view = metadata_only(&bytes, owner).unwrap();
        assert_eq!(view.streams().len(), 4);
        assert!(view.stream("#US").is_none());
        let mut end = 96;
        for name in [kind, "#Strings", "#GUID", "#Blob"] {
            let stream = view.stream(name).unwrap();
            assert_eq!(stream.offset, end);
            assert_eq!(stream.data, source.stream(name).unwrap().data);
            end += stream.size;
        }
        assert_eq!(bytes.len(), end as usize);
        assert_eq!(source.bytes().len(), bytes.len() + 12 + 12);
        assert!(metadata_only(source.bytes(), owner).is_err());
        assert!(metadata_only(&pe, owner).is_err());
        assert!(assembly_metadata(&bytes, owner).is_err());
        assert!(extract_metadata(&bytes, owner).is_err());
        assert!(metadata_only(&bytes, "Other").is_err());
        assert!(extract_metadata(&pe, "Other").is_err());

        let mut no_users = pe.clone();
        no_users[0x20c..0x210].copy_from_slice(&end.to_le_bytes());
        no_users[0x248..0x248 + bytes.len()].copy_from_slice(&bytes);
        assert_eq!(extract_metadata(&no_users, owner).unwrap(), bytes);
    }
    // A PE with only the old reader's required streams remains a PE input.
    assert!(assembly_metadata(&image(owner, refs), owner).is_ok());
    assert!(extract_metadata(&image(owner, refs), owner).is_err());
}

#[test]
fn metadata_rejects_foreign_streams_gaps_overlaps_and_unclaimed_payload() {
    let (owner, _, _, refs) = CASES[2];
    let pe = complete_image(owner, refs, b"#~");
    let bytes = extract_metadata(&pe, owner).unwrap();
    for n in 0..bytes.len() {
        assert!(metadata_only(&bytes[..n], owner).is_err());
    }
    let mut extra = bytes.clone();
    extra.extend_from_slice(b"tail");
    assert!(metadata_only(&extra, owner).is_err());
    let table = 96;
    let strings = table + 68 + refs.len() * 20 + 4;
    for (at, bad) in [
        (8, &b"x"[..]),
        (30, &[3]),
        (32, &[92]),
        (32, &[100]),
        (36, &[111]),
        (43, &[1]),
        (52, b"#~\0"),
        (72, b"#US\0"),
        (88, b"#Pdb\0"),
        (84, &[255; 4]),
        (table + 6, &[64]),
        (table + 40, &[0]),
        (table + 38, &[255; 2]),
        (table + 80, &[2]),
        (table + 80, &[0]),
        (strings - 1, &[1]),
        (strings + 1, &[255]),
        (bytes.len() - 28, &[0; 16]),
        (bytes.len() - 11, &[127]),
        (bytes.len() - 1, &[1]),
    ] {
        let mut damaged = bytes.clone();
        damaged[at..at + bad.len()].copy_from_slice(bad);
        assert!(metadata_only(&damaged, owner).is_err(), "offset {at}");
    }
    for (at, bad) in [
        (0x218, &0x2048u32.to_le_bytes()[..]),
        (0x20c, &[255; 4]),
        (0x248 + 72, b"#XX"),
        (0x248 + 64, &[108, 0, 0, 0]),
        (0x248 + 108 + 40, &[0]),
    ] {
        let mut damaged = pe.clone();
        damaged[at..at + bad.len()].copy_from_slice(bad);
        assert!(extract_metadata(&damaged, owner).is_err(), "offset {at}");
    }
    assert_eq!(extract_metadata(&pe, owner).unwrap(), bytes);
}

#[test]
fn explicit_metadata_reuses_the_five_comparisons_and_project_order() {
    let fixture = Fixture::new();
    for (i, method) in METHODS.into_iter().enumerate() {
        let (owner, _, _, refs) = CASES[i];
        assert_eq!(method.owner(), owner);
        let mut names = refs.to_vec();
        names.push("System.IO");
        for duplicate in [false, true, false] {
            if duplicate {
                names.push(refs[0]);
            }
            let pe = complete_image(owner, &names, b"#~");
            fs::write(fixture.path(i), &pe).unwrap();
            let data = extract_metadata(&pe, owner).unwrap();
            let mut opened = false;
            let row = method
                .execute_metadata_with(&data, || {
                    opened = true;
                    Ok::<_, ()>(fixture.project.clone())
                })
                .unwrap();
            assert_eq!(opened, i == 2 && !duplicate);
            assert_eq!(row, method.execute(fixture.inputs()));
            if duplicate {
                failure(row.outcome, Assertion);
                names.pop();
            } else {
                assert_eq!(row.outcome, Outcome::Passed);
            }
        }
    }
    let method = METHODS[2];
    let pe = complete_image(method.owner(), CASES[2].3, b"#~");
    let data = extract_metadata(&pe, method.owner()).unwrap();
    for bad in [&pe[..], &data[1..]] {
        let row = method
            .execute_metadata_with::<()>(bad, || panic!("early lookup"))
            .unwrap();
        failure(row.outcome, UnsupportedSyntax);
    }
    assert_eq!(
        method.execute_metadata_with(&data, || Err("lookup")),
        Err("lookup")
    );
    fs::remove_file(&fixture.project).unwrap();
    let lookup = || Ok::<_, ()>(fixture.project.clone());
    failure(
        method.execute_metadata_with(&data, lookup).unwrap().outcome,
        InvalidOperation,
    );
    fs::write(&fixture.project, PROJECT).unwrap();
    assert_eq!(
        method.execute_metadata_with(&data, lookup).unwrap().outcome,
        Outcome::Passed
    );
}
