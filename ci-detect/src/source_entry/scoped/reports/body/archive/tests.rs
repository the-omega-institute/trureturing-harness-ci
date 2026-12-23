use super::{zip::tests::zip, *};
use crate::source_entry::scoped::Declaration;
use std::fs;
use tempfile::tempdir;

const PATH: &str = "Trureturing.lean";
const TEXT: &[u8] = b"statement-v1(test)";
const ADDRESS: &str = "sha256:5f53330fdefb1897242ca642a5528fb5eefbf7ae094afd313bb56570e981095a";
const ID: &str = "sha256:452d97f1469d85ac204ab83dbbb919e19289c28674b14ab9df96586c535b1763";

fn declaration() -> Declaration {
    Declaration {
        name: "probe".into(),
        name_key: "ns(n0,5:probe)".into(),
        kind: "axiom".into(),
        type_sha256: ADDRESS.into(),
        statement_id: ID.into(),
        axioms: vec![],
        include_in_statement: false,
    }
}

fn authenticate(
    path: &Path,
    name: &str,
    protected: bool,
    declarations: Vec<Declaration>,
) -> Result<AuthenticatedModule> {
    let module = Module {
        imports: vec![],
        declarations,
        refutation: None,
        information_templates: None,
        information_registration_errors: None,
        protected,
    };
    authenticate_module(path, name, module)
}

fn authenticate_module(path: &Path, name: &str, module: Module) -> Result<AuthenticatedModule> {
    let scope = ReportScope::create(
        [
            (PATH, Some("prelude\nimport D5.Other\n".as_bytes())),
            ("D5/Other.lean", Some("prelude\n".as_bytes())),
        ]
        .into(),
        &["Trureturing".into()],
    )
    .unwrap();
    let mut rows =
        AuthenticatedModule::authenticate(path, &scope, [(name.to_owned(), module)].into())?;
    Ok(rows.shift_remove(name).unwrap())
}

fn load(protected: bool, d: Declaration, bytes: &[u8], length: u32) -> Result<AuthenticatedModule> {
    let dir = tempdir().unwrap();
    let name = entry_name(&d.type_sha256);
    fs::write(
        dir.path().join("r.materials.zip"),
        zip(&[(&name, 0, bytes, length)]),
    )
    .unwrap();
    authenticate(&dir.path().join("r"), PATH, protected, vec![d])
}

#[test]
fn missing_precedes_extra_and_selection_only_relaxes_dependencies() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("r");
    let archive = dir.path().join("r.materials.zip");
    let check = |name| authenticate(&path, name, true, vec![declaration()]);
    assert!(
        check("D5/Other.lean")
            .err()
            .unwrap()
            .contains("archive is missing:")
    );
    let first = format!("sha256/{}", "0".repeat(64));
    let last = format!("sha256/{}", "f".repeat(64));
    fs::write(&archive, zip(&[(&last, 0, b"", 0), (&first, 0, b"", 0)])).unwrap();
    assert_eq!(
        check(PATH).err().unwrap(),
        format!(
            "Lean statement material archive is missing {}.",
            entry_name(ADDRESS)
        )
    );
    assert_eq!(
        check("D5/Other.lean").err().unwrap(),
        format!("Lean statement material archive has unreferenced entry {first}.")
    );
    fs::write(&archive, zip(&[])).unwrap();
    let protected = check("D5/Other.lean").unwrap();
    assert_eq!(
        protected.material(0).unwrap_err(),
        format!("Lean statement material is missing for {ADDRESS}.")
    );
    assert!(check(PATH).is_err());
}

#[test]
fn statement_identity_binds_path_and_key_even_when_excluded_from_statement() {
    let size = TEXT.len() as u32;
    let row = load(false, declaration(), TEXT, size).unwrap();
    assert_eq!(row.material(0).unwrap().as_bytes(), TEXT);
    assert!(!row.row().declarations[0].include_in_statement);
    let mut wrong = declaration();
    wrong.name_key.push('x');
    assert_eq!(
        load(false, wrong, TEXT, size).err().unwrap(),
        format!("Scoped Lean report statement identity does not match material: {PATH}:probe.")
    );
    let mut both = declaration();
    both.statement_id = ADDRESS.into();
    assert!(
        load(false, both, b"x", 1)
            .err()
            .unwrap()
            .contains("hash mismatch")
    );
}

#[test]
fn negative_zip64_output_stops_deflate_before_decoding_but_not_stored() {
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(TEXT).unwrap();
    let compressed = encoder.finish().unwrap();
    let dir = tempdir().unwrap();
    let path = dir.path().join("r");
    let name = entry_name(ADDRESS);
    let size = TEXT.len() as u64;
    let negative = (1 << 63) | size;
    let write = |method, data: &[u8], length| {
        let zip = zip::tests::zip64_entry(&name, method, data, length);
        fs::write(dir.path().join("r.materials.zip"), zip).unwrap();
    };
    for (method, data, length) in [(0, TEXT, negative), (8, &compressed[..], size)] {
        write(method, data, length);
        let row = authenticate(&path, PATH, false, vec![declaration()]).unwrap();
        assert_eq!(row.material(0).unwrap().as_bytes(), TEXT);
    }
    for data in [&compressed[..], &[7][..]] {
        write(8, data, negative);
        let short = "Unable to read beyond the end of the stream.";
        assert_eq!(
            authenticate(&path, PATH, false, vec![declaration()])
                .err()
                .as_deref(),
            Some(short)
        );
        let row = authenticate(&path, "D5/Other.lean", true, vec![declaration()]).unwrap();
        assert_eq!(row.material(0).unwrap_err(), short);
    }
}

#[test]
fn unrelated_io_errors_do_not_become_zip_count_failures() {
    for kind in [
        std::io::ErrorKind::InvalidInput,
        std::io::ErrorKind::InvalidData,
    ] {
        let error = std::io::Error::new(
            kind,
            "Specified argument was out of the range of valid values.",
        );
        assert_eq!(ReadError::from(error).0, MaterialFault::Other);
    }
}

#[test]
fn late_read_keeps_zip64_failure_class_in_the_report_cache() {
    use MaterialFault::{InvalidCount, InvalidOffset, Other};
    let dir = tempdir().unwrap();
    let path = dir.path().join("r");
    let archive = dir.path().join("r.materials.zip");
    let name = entry_name(ADDRESS);
    for (method, field, fault, expected) in [
        (
            0,
            12,
            InvalidCount,
            "Specified argument was out of the range",
        ),
        (8, 12, InvalidCount, "Offset and length were out of bounds"),
        (0, 20, InvalidOffset, "Invalid argument"),
        (0, 4, Other, "Arithmetic operation resulted in an overflow."),
    ] {
        // The ZIP64 extra field holds length, compressed length and offset.
        let mut data = zip::tests::zip64_entry(&name, method, TEXT, TEXT.len() as u64);
        let header = data.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        let start = header + 46 + name.len() + field;
        data[start..start + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        fs::write(&archive, data).unwrap();
        let row = authenticate(&path, "D5/Other.lean", true, vec![declaration()]).unwrap();
        let message = row.material(0).unwrap_err();
        assert!(message.starts_with(expected), "{message}");
        assert_eq!(row.material_with_fault(0).unwrap_err(), (fault, message));
    }
}

#[test]
fn late_read_distinguishes_short_data_from_invalid_or_mismatched_data() {
    let name = entry_name(ADDRESS);
    let dir = tempdir().unwrap();
    for (body, size, expected) in [
        (b"x".as_slice(), 2, MaterialFault::ShortRead),
        (b"\xff", 1, MaterialFault::Other),
        (b"x", 1, MaterialFault::Other),
    ] {
        fs::write(
            dir.path().join("r.materials.zip"),
            zip(&[(&name, 0, body, size)]),
        )
        .unwrap();
        let row = authenticate(
            &dir.path().join("r"),
            "D5/Other.lean",
            true,
            vec![declaration()],
        )
        .unwrap();
        let (fault, message) = row.material_with_fault(0).unwrap_err();
        assert_eq!(fault, expected);
        assert_eq!(row.material(0).unwrap_err(), message);
    }
    assert_eq!(
        load(true, declaration(), TEXT, TEXT.len() as u32)
            .unwrap()
            .material(0)
            .unwrap()
            .as_bytes(),
        TEXT
    );
}

#[test]
fn exact_read_then_utf8_then_hash() {
    let failure = |raw: &[u8], size| load(false, declaration(), raw, size).err().unwrap();
    assert_eq!(
        failure(b"\xff", 2),
        "Unable to read beyond the end of the stream."
    );
    assert_eq!(
        failure(b"\xf0\x90", 2),
        format!("Lean statement material is not strict UTF-8 for {ADDRESS}.")
    );
    assert!(failure(b"", i32::MAX as u32 + 1).contains("too large"));
    assert!(failure(b"", i32::MAX as u32).contains("beyond the end"));
    assert!(failure(&vec![255; 65536], 65537).contains("not strict UTF-8"));
    assert!(failure(b"x", 1).contains("hash mismatch"));
}

#[test]
fn escaped_statement_crosses_a_complete_block() {
    // Recorded independently from the frozen writer and the original report reader.
    let mut d = declaration();
    d.name_key = "probe".into();
    d.kind = "theorem".into();
    d.type_sha256 =
        "sha256:3cdd30574536b626b0249c7638474a4d41ba3bfd617814a3a140c18f6a2cf29e".into();
    d.statement_id =
        "sha256:fc0e5104ec81f83d7fe659661a3777bce062359242da96ff4b626ff93872b863".into();
    let value = "a".repeat(65535) + "🌍\x08\x0c\r\n\t\\\"<>&\u{2028}\u{2029}";
    let row = load(false, d, value.as_bytes(), value.len() as u32).unwrap();
    assert_eq!(&*row.material(0).unwrap(), value);
}

#[test]
fn exclusive_access_failure_recovers_and_late_reads_keep_shared_access() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("r");
    let archive = dir.path().join("r.materials.zip");
    let name = entry_name(ADDRESS);
    fs::write(&path, b"report").unwrap();
    fs::write(&archive, zip(&[(&name, 0, TEXT, TEXT.len() as u32)])).unwrap();
    let report_lock = fs::File::open(&path).unwrap();
    report_lock.try_lock().unwrap();
    assert_eq!(
        super::super::read(&path).unwrap_err(),
        format!(
            "The process cannot access the file '{}' because it is being used by another process.",
            path.display()
        )
    );
    // A concurrent fork may retain a duplicate until exec.
    let duplicate = report_lock.try_clone().unwrap();
    report_lock.unlock().unwrap();
    drop(report_lock);
    assert_eq!(super::super::read(&path).unwrap(), b"report");
    drop(duplicate);
    let get = || authenticate(&path, PATH, true, vec![declaration()]);
    let lock = fs::File::open(&archive).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(
        get().err().unwrap(),
        format!(
            "Lean statement material archive cannot be read: {}",
            archive.display()
        )
    );
    lock.unlock().unwrap();
    let row = get().unwrap();
    assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
    assert_eq!(row.material(0).unwrap().as_bytes(), TEXT);
    drop(row);
    lock.try_lock().unwrap();
}

#[test]
fn first_late_read_uses_original_handle_and_shares_cached_result() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("r");
    let archive = dir.path().join("r.materials.zip");
    let name = entry_name(ADDRESS);
    fs::write(&archive, zip(&[(&name, 0, TEXT, TEXT.len() as u32)])).unwrap();
    let row = authenticate(&path, PATH, true, vec![declaration()]).unwrap();
    fs::rename(&archive, dir.path().join("old")).unwrap();
    fs::write(&archive, zip(&[(&name, 0, b"X", 1)])).unwrap();
    let bad = authenticate(&path, PATH, true, vec![declaration()]).unwrap();
    drop(dir);
    let original = row.material(0).unwrap();
    assert_eq!(original.as_bytes(), TEXT);
    assert!(Arc::ptr_eq(&original, &row.material(0).unwrap()));
    let error = bad.material(0).unwrap_err();
    assert!(error.contains("hash mismatch"));
    assert_eq!(bad.material(0).unwrap_err(), error);
    assert_eq!(bad.materials.lock().unwrap().cache.len(), 1);
}

// A protected dependency may have no material. The advisory only needs
// its authenticated declaration metadata, even for eligible declarations.
impl AuthenticatedModule {
    pub(in crate::source_entry::scoped) fn utility_fixture(
        name: &str,
        imports: &[&str],
        refutation: Option<crate::source_entry::scoped::Refutation>,
    ) -> Self {
        let mut included = declaration();
        included.include_in_statement = true;
        included.name = "Carrier.goldenRing".into();
        included.kind = "theorem".into();
        included.axioms = vec!["propext".into()];
        let module = Module {
            imports: imports.iter().map(|s| (*s).into()).collect(),
            declarations: vec![included, declaration()],
            refutation,
            information_templates: None,
            information_registration_errors: Some(vec!["registration-marker".into()]),
            protected: true,
        };
        Self::with_empty_materials(name, module)
    }

    pub(in crate::source_entry::scoped) fn first_freeze_fixture(
        name: &str,
        imports: Vec<String>,
        refuted: bool,
    ) -> Self {
        use crate::source_entry::scoped::Refutation;
        let declared = |name: &str, kind: &str| Declaration {
            name: name.into(),
            kind: kind.into(),
            include_in_statement: true,
            ..declaration()
        };
        let mut declarations = match name {
            "D5/S0/Carrier/Ring.lean" => vec![declared("goldenRing", "def")],
            "D5/S0/Carrier/ValuesBinding.lean" => vec![Declaration {
                axioms: vec![
                    "Classical.choice".into(),
                    "Quot.sound".into(),
                    "propext".into(),
                ],
                ..declared("fixtureValue", "def")
            }],
            "D5/S0/Carrier/Intermediate.lean" => vec![],
            _ => panic!("unexpected report: {name}"),
        };
        let refutation = refuted.then(|| {
            declarations.push(declared("proposed_law", "def"));
            declarations.push(declared("refuted_law", "theorem"));
            Refutation {
                claim: "D5/S0/Carrier/Ring.proposed_law".into(),
                result: "D5/S0/Carrier/Ring.refuted_law".into(),
                is_closed_negation: true,
            }
        });
        let module = Module {
            imports,
            declarations,
            refutation,
            information_templates: None,
            information_registration_errors: None,
            protected: true,
        };
        Self::with_empty_materials(name, module)
    }

    fn with_empty_materials(name: &str, module: Module) -> Self {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("r.materials.zip"), zip(&[])).unwrap();
        authenticate_module(&dir.path().join("r"), name, module).unwrap()
    }

    pub(in crate::source_entry::scoped) fn duplicate_fixture(
        name: &str,
        rows: Vec<Declaration>,
    ) -> Self {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("r.materials.zip"), zip(&[])).unwrap();
        authenticate(&dir.path().join("r"), name, true, rows).unwrap()
    }

    pub(in crate::source_entry::scoped) fn duplicate_materials_unread(&self) -> bool {
        self.materials.lock().unwrap().cache.is_empty()
    }
}
