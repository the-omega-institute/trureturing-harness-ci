//! The only substituted boundary is the Git process. All probes use real files.
use super::*;
use std::cell::Cell;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use tempfile::tempdir;

#[derive(Default)]
struct Listing {
    index: Vec<u8>,
    other: Vec<u8>,
    failure: Option<(usize, &'static [u8])>,
    calls: Cell<usize>,
    expected_root: Option<PathBuf>,
}

impl Listing {
    fn files(paths: &[&str]) -> Self {
        Self {
            index: paths
                .iter()
                .map(|p| format!("100644 oid 0\t{p}\0"))
                .collect::<String>()
                .into_bytes(),
            ..Self::default()
        }
    }
}

impl git::Git for Listing {
    fn run(
        &self,
        root: &Path,
        args: &[&str],
        receive: &mut git::Sink<'_>,
    ) -> Result<(bool, Vec<u8>)> {
        if let Some(expected) = &self.expected_root {
            assert_eq!(root.as_os_str(), expected.as_os_str());
        }
        let call = self.calls.get();
        self.calls.set(call + 1);
        let data = match call {
            0 => {
                assert_eq!(args, ["ls-files", "--stage", "-z"]);
                &self.index
            }
            1 => {
                assert_eq!(args, ["ls-files", "--others", "--exclude-standard", "-z"]);
                &self.other
            }
            _ => panic!("unexpected Git call"),
        };
        for byte in data.chunks(1) {
            receive(byte)?;
        }
        match self.failure {
            Some((n, error)) if n == call => Ok((false, error.to_vec())),
            _ => Ok((true, vec![])),
        }
    }
}

fn file(root: &Path, name: &str) -> File {
    File {
        relative_path: name.into(),
        full_path: root.join(name),
    }
}
fn write(root: &Path, name: &str, contents: &[u8]) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}
fn project(root: &Path, listing: &Listing) -> Result<Vec<File>> {
    current(root, root, &[], listing)
}

#[test]
fn lookup_is_exact_registered_first_and_independent_of_existence() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let invalid = Path::new("relative");
    let issued = [
        file(Path::new("/issued"), "Src/X"),
        file(Path::new("/other"), "src/x"),
    ];
    assert_eq!(
        file_path(invalid, &issued, "src/x").unwrap(),
        Path::new("/other/src/x")
    );
    assert_eq!(
        file_path(invalid, &issued, "src/X").unwrap_err().kind,
        FailureKind::DirectoryNotFound
    );
    assert_eq!(
        file_path(root, &issued, "src/X").unwrap(),
        root.join("src/X")
    );
    assert_eq!(
        find_root(&root.join("missing")).unwrap_err().kind,
        FailureKind::DirectoryNotFound
    );
    assert_eq!(
        project(Path::new("  "), &Listing::default())
            .unwrap_err()
            .kind,
        FailureKind::Argument
    );
}

#[test]
fn live_first_with_ordinal_names_and_ordered_registration_only_for_exact_checkout() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let indexed = [
        "src/\u{e000}",
        "src/\u{10000}",
        "src/a",
        "src/removed",
        "srcx/a",
    ];
    let input = || Listing {
        other: b"src/A\0src/a\0\0src/tab\tx\n".to_vec(),
        ..Listing::files(&indexed)
    };
    for name in [
        "src/A",
        "src/a",
        "src/tab\tx\n",
        "src/\u{10000}",
        "src/\u{e000}",
        "srcx/a",
        "ignored",
    ] {
        write(root, name, b"");
    }
    let issued = ["z", "src/a", "src/z", "src/removed", "a"].map(|n| file(Path::new("/zip"), n));
    let live = [
        "src/A",
        "src/a",
        "src/tab\tx\n",
        "src/\u{10000}",
        "src/\u{e000}",
        "srcx/a",
    ]
    .map(|n| file(root, n));
    let mut all = live.to_vec();
    all.extend([0, 2, 3, 4].map(|i| issued[i].clone()));
    assert_eq!(current(root, root, &issued, &input()).unwrap(), all);
    for checkout in [root.join("."), root.join(""), root.join("other")] {
        assert_eq!(current(root, &checkout, &issued, &input()).unwrap(), live);
    }
    let filtered = declared(root, root, &issued, "src", &input()).unwrap();
    assert_eq!(
        filtered,
        all[..5]
            .iter()
            .chain(&all[7..9])
            .cloned()
            .collect::<Vec<_>>()
    );
    for prefix in ["", "src/", "Src", "src/a"] {
        assert!(
            declared(root, root, &issued, prefix, &input())
                .unwrap()
                .is_empty()
        );
    }
    // The two logical Git names can share a physical file on a case-insensitive volume.
    fs::remove_file(root.join("src/a")).unwrap();
    if root.join("src/A").try_exists().unwrap() {
        fs::remove_file(root.join("src/A")).unwrap();
    }
    assert_eq!(
        declared(root, root, &issued, "src", &input()).unwrap(),
        live[2..5]
            .iter()
            .chain(&issued[1..4])
            .cloned()
            .collect::<Vec<_>>()
    );
    let git = input();
    assert_eq!(tracked(root, &git).unwrap(), live[3..]);
    assert_eq!(git.calls.get(), 1);
}

#[test]
fn inventory_failure_precedes_filter_and_registration_without_a_cached_result() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let issued = [file(root, "src/real")];
    let list = || Listing::files(&["unrelated", "src/missing"]);
    assert_eq!(
        declared(root, root, &issued, "src", &list()).unwrap(),
        issued
    );
    fs::create_dir(root.join("unrelated")).unwrap();
    assert_eq!(
        declared(root, root, &issued, "src", &list()).unwrap_err(),
        Failure::invalid("non-regular repository entry unrelated is a directory")
    );
    fs::remove_dir(root.join("unrelated")).unwrap();
    assert_eq!(
        declared(root, root, &issued, "src", &list()).unwrap(),
        issued
    );
}

#[test]
fn stream_boundaries_stage_and_diagnostic_precedence() {
    let dir = tempdir().unwrap();
    for (row, kind, context) in [
        (
            &b"bad\0"[..],
            FailureKind::InvalidOperation,
            "invalid metadata",
        ),
        (
            b"100644 oid 0\tx",
            FailureKind::InvalidOperation,
            "unterminated",
        ),
        (
            b"100644 oid 1\tx\0",
            FailureKind::InvalidOperation,
            "unmerged or duplicate repository entry: x",
        ),
        (
            b"100644  id 0\tx\0",
            FailureKind::InvalidOperation,
            "unmerged or duplicate",
        ),
        (
            b"100644 x 0\tx\x00100644 y 0\tx\0",
            FailureKind::InvalidOperation,
            "duplicate",
        ),
        (b"100644 x 0\t\xff\0", FailureKind::DecoderFallback, "[FF]"),
        (b"\xff x 0\tx\0", FailureKind::DecoderFallback, "[FF]"),
        (
            b"",
            FailureKind::InvalidOperation,
            "git ls-files --stage failed",
        ),
    ] {
        let git = Listing {
            index: row.to_vec(),
            failure: Some((0, b"\n")),
            ..Listing::default()
        };
        let error = project(dir.path(), &git).unwrap_err();
        assert_eq!(error.kind, kind);
        assert!(error.message.contains(context), "{error}");
        assert_eq!(git.calls.get(), 1);
    }
    for (call, error) in [(0, &b" fatal: denied \n"[..]), (1, b" fatal: denied \n")] {
        let git = Listing {
            other: vec![255],
            failure: Some((call, error)),
            ..Listing::default()
        };
        assert_eq!(
            project(dir.path(), &git).unwrap_err(),
            Failure::invalid("fatal: denied")
        );
    }
    let git = Listing {
        other: vec![255],
        ..Listing::default()
    };
    assert_eq!(
        project(dir.path(), &git).unwrap_err().kind,
        FailureKind::DecoderFallback
    );
    let long = Listing::files(&[&"x".repeat(66000)]);
    assert_eq!(git::index(dir.path(), &long).unwrap().len(), 1);
}

#[test]
fn projection_validates_paths_and_modes_in_ordinal_order() {
    let dir = tempdir().unwrap();
    for path in ["", "/root", "a/", "a//b", "a/../b", "./x", r"a\b"] {
        assert_eq!(
            project(dir.path(), &Listing::files(&[path])).unwrap_err(),
            Failure::invalid(format!("git emitted an invalid repository path: {path}"))
        );
    }
    let input = || Listing {
        index: b"160000 x 0\tz\x00160000 y 0\ta\0".to_vec(),
        ..Listing::default()
    };
    assert_eq!(
        project(dir.path(), &input()).unwrap_err(),
        Failure::invalid("non-regular repository entry a has git mode 160000")
    );
    write(dir.path(), "z", b"");
    assert_eq!(
        tracked(dir.path(), &input()).unwrap(),
        [file(dir.path(), "z")]
    );
}

const MAP: &str = "Meta/FILEMAP.toml";
const PART: &str = "Meta/FILEMAP.links.toml";
fn declaration(alias: &str, target: &str, kind: &str) -> String {
    format!(
        "[[files]]\npattern='{alias}'\nruntime_disposition='committed-source'\nsymlink={{target='{target}', kind='{kind}'}}\n"
    )
}

#[test]
fn links_require_the_live_documents_and_unique_coverage() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(root, "src/x", b"data");
    symlink("../src/x", root.join("src/alias")).unwrap();
    let entries = ["src/alias", "src/x", MAP, PART];
    let check = || project(root, &Listing::files(&entries));
    assert!(check().unwrap_err().message.contains("plain FILEMAP"));
    write(
        root,
        MAP,
        b"schema_version=6\ninclude=['FILEMAP.links.toml']\n",
    );
    assert!(
        check()
            .unwrap_err()
            .message
            .contains("plain included FILEMAP")
    );
    let policy = format!(
        "schema_version=6\n{}",
        declaration("src/alias", "../src/x", "file")
    );
    write(root, PART, policy.as_bytes());
    assert_eq!(
        check().unwrap(),
        [
            file(root, PART),
            file(root, MAP),
            file(root, "src/alias"),
            file(root, "src/x")
        ]
    );
    for (bad, context) in [
        (policy.replace("../src/x", "x"), "exactly match"),
        (
            policy.replace("../src/x", "../../src/x"),
            "canonical relative",
        ),
        (
            policy.replace("../src/x", "../.git/config"),
            "Git/cache state",
        ),
        (
            policy.replace("../src/x", "../Meta/FILEMAP.toml"),
            "FILEMAP, itself",
        ),
        (policy.replace("version=6", "version=4"), "schema_version"),
        (
            policy.replace("kind='file'", "kind='link'"),
            "exactly target and kind",
        ),
        (policy.replace("\n", "\r\n"), "BOM/CR"),
        (format!("\u{feff}{policy}"), "UTF-8 BOM"),
        (
            format!("{policy}[[files]]\npattern='**/a*'\n"),
            "exactly one",
        ),
        (
            format!("{policy}[[files]]\npattern='**'\nexclude=['src/z','src/a']\n"),
            "ordinally sorted",
        ),
    ] {
        write(root, PART, bad.as_bytes());
        let error = check().unwrap_err();
        assert!(error.message.contains(context), "{error}");
        assert_eq!(error.kind, FailureKind::InvalidOperation);
    }
    write(
        root,
        PART,
        format!("{policy}[[files]]\npattern='**'\nexclude=['src/alias']\n").as_bytes(),
    );
    assert_eq!(check().unwrap().len(), 4);
    assert!(
        project(root, &Listing::files(&["src/alias", MAP, PART]))
            .unwrap_err()
            .message
            .contains("plain target file")
    );
    fs::remove_file(root.join("src/x")).unwrap();
    assert!(check().unwrap_err().message.contains("plain target file"));
    assert_eq!(
        tracked(root, &Listing::files(&[PART, MAP])).unwrap().len(),
        2
    );
}

#[test]
fn directory_aliases_are_validated_then_filtered_without_traversal() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(root, "src/x", b"");
    symlink("src", root.join("alias")).unwrap();
    let policy = format!(
        "schema_version=2\n{}",
        declaration("alias", "src", "directory")
    );
    write(root, MAP, policy.as_bytes());
    let check = || {
        project(
            root,
            &Listing::files(&[MAP, "src/x", "src/missing", "alias"]),
        )
    };
    assert_eq!(check().unwrap(), [file(root, MAP), file(root, "src/x")]);
    assert!(
        project(root, &Listing::files(&["alias/x"]))
            .unwrap_err()
            .message
            .contains("symlink ancestor")
    );
    fs::remove_file(root.join("src/x")).unwrap();
    assert!(check().unwrap_err().message.contains("target directory"));
    symlink("../target", root.join("src/x")).unwrap();
    assert!(check().unwrap_err().message.contains("target directory"));
    fs::remove_file(root.join("src/x")).unwrap();
    write(root, "src/x", b"");
    symlink("alias/x", root.join("a")).unwrap();
    write(
        root,
        MAP,
        format!("{policy}{}", declaration("a", "alias/x", "file")).as_bytes(),
    );
    let err = project(root, &Listing::files(&[MAP, "src/x", "alias", "a"])).unwrap_err();
    assert!(err.message.contains("ancestors or chains"));
}

#[test]
fn malformed_link_bytes_are_rejected() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempdir().unwrap();
    let root = dir.path();
    let check = || project(root, &Listing::files(&["name"]));
    symlink(std::ffi::OsStr::from_bytes(b"\xff"), root.join("name")).unwrap();
    assert!(check().unwrap_err().message.contains("strict UTF-8"));
}

fn fifo(path: &Path) {
    rustix::fs::mkfifoat(rustix::fs::CWD, path, rustix::fs::Mode::RUSR).unwrap();
}

#[test]
fn ordinary_fifo_contributes_metadata_without_a_reader_or_writer() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let files = ["D5/input.lean", "ordinary.txt"];
    write(root, files[0], b"");
    let input = || Listing::files(&files);
    let full = files.map(|p| file(root, p));
    let path = root.join(files[1]);
    fifo(&path);
    assert_eq!(
        declared(root, root, &[], "D5", &input()).unwrap(),
        full[..1]
    );
    assert_eq!(project(root, &input()).unwrap(), full);
    assert_eq!(tracked(root, &input()).unwrap(), full);
    fs::remove_file(&path).unwrap();
    assert_eq!(project(root, &input()).unwrap(), full[..1]);
    write(root, files[1], b"restored");
    assert_eq!(project(root, &input()).unwrap(), full);
}

#[test]
fn policy_documents_require_regular_bodies_even_outside_the_prefix() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Meta")).unwrap();
    fifo(&root.join(MAP));
    let err = declared(root, root, &[], "D5", &Listing::files(&[MAP])).unwrap_err();
    assert_eq!(
        err,
        Failure::invalid(format!(
            "non-regular repository entry {MAP} is not a plain file"
        ))
    );
}

const PIN: &str = "Meta/tools-release.json";
fn archive(root: &Path, paths: &[&str]) -> PathBuf {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for path in paths {
        let mut h = tar::Header::new_gnu();
        h.set_mode(0o755);
        h.set_size(4);
        h.set_cksum();
        builder.append_data(&mut h, path, &b"body"[..]).unwrap();
    }
    let bytes = builder.into_inner().unwrap().finish().unwrap();
    pin_archive(root, &bytes)
}

fn pin_archive(root: &Path, bytes: &[u8]) -> PathBuf {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    write(root, PIN, format!(r#"{{"sha256":"{digest}"}}"#).as_bytes());
    let path = format!("build/tools-releases/{digest}.tar.gz");
    write(root, &path, bytes);
    root.join(path)
}

#[test]
fn release_projection_reauthenticates_and_topology_preserves_duplicates() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let name = "tools/run";
    let path = archive(root, &[name]);
    let check = || project(root, &Listing::default());
    assert_eq!(check().unwrap_err().kind, FailureKind::InvalidData);
    assert!(tracked(root, &Listing::default()).unwrap().is_empty());
    write(root, name, b"different bytes");
    fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        check()
            .unwrap_err()
            .message
            .contains("installed file differs")
    );
    fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o751)).unwrap();
    assert_eq!(check().unwrap(), [file(root, name)]);
    assert_eq!(
        project(root, &Listing::files(&[name])).unwrap_err(),
        Failure::data("candidate contains both tracked tools and a tools release pin")
    );
    assert_eq!(
        tracked(root, &Listing::files(&[name])).unwrap(),
        [file(root, name), file(root, name)]
    );
    let original = fs::read(&path).unwrap();
    fs::File::create(&path)
        .unwrap()
        .write_all(b"stale")
        .unwrap();
    assert!(check().unwrap_err().message.contains("digest mismatch"));
    fs::write(&path, original).unwrap();
    assert_eq!(check().unwrap(), [file(root, name)]);
    fs::remove_file(path).unwrap();
    assert_eq!(check().unwrap_err().kind, FailureKind::FileNotFound);
}

#[test]
fn release_pin_member_and_archive_failures_preserve_context() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let check = || tracked(root, &Listing::default()).unwrap_err();
    for (pin, kind) in [
        ("{", FailureKind::Json),
        ("{}", FailureKind::KeyNotFound),
        ("[]", FailureKind::InvalidOperation),
        (r#"{"sha256":0}"#, FailureKind::InvalidOperation),
        (r#"{"sha256":null}"#, FailureKind::InvalidData),
        (
            r#"{"sha256":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#,
            FailureKind::InvalidData,
        ),
    ] {
        write(root, PIN, pin.as_bytes());
        assert_eq!(check().kind, kind);
    }
    archive(root, &[]);
    assert_eq!(check(), Failure::data("empty tools release"));
    archive(root, &["src/x"]);
    assert_eq!(
        check(),
        Failure::data("invalid tools release member: src/x")
    );
    archive(root, &["tools/a", "tools/a"]);
    assert_eq!(check().kind, FailureKind::Argument);
}

#[test]
fn exclusion_cannot_hide_a_second_declaration_of_a_live_link() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(root, "target", b"");
    symlink("target", root.join("alias")).unwrap();
    let entry = declaration("alias", "target", "file");
    write(
        root,
        MAP,
        format!("schema_version=6\n{entry}{entry}exclude=['alias']\n").as_bytes(),
    );
    assert_eq!(
        project(root, &Listing::files(&[MAP, "target", "alias"])).unwrap_err(),
        Failure::invalid("Sequence contains more than one matching element")
    );
}

#[test]
fn authenticated_last_member_must_be_complete() {
    let dir = tempdir().unwrap();
    let mut header = tar::Header::new_gnu();
    header.set_path("tools/item").unwrap();
    header.set_mode(0o644);
    header.set_size(4096);
    header.set_cksum();
    let mut zip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    zip.write_all(header.as_bytes()).unwrap();
    zip.write_all(b"only part").unwrap();
    pin_archive(dir.path(), &zip.finish().unwrap());
    let error = tracked(dir.path(), &Listing::default()).unwrap_err();
    assert_eq!(error.kind, FailureKind::InvalidData);
    assert!(error.message.contains("tools/item") || error.message.contains(".tar.gz"));
}

#[test]
fn a_process_timeout_returns_no_fallback_or_partial_inventory() {
    struct Timeout;
    impl git::Git for Timeout {
        fn run(
            &self,
            _: &Path,
            args: &[&str],
            receive: &mut git::Sink<'_>,
        ) -> Result<(bool, Vec<u8>)> {
            assert_eq!(args, ["ls-files", "--stage", "-z"]);
            receive(b"100644 oid 0\tsrc/a\0")?;
            Err(Failure::new(
                FailureKind::Timeout,
                "git timed out after 120 seconds",
            ))
        }
    }
    let dir = tempdir().unwrap();
    let root = dir.path();
    let issued = [file(root, "src/a")];
    assert_eq!(
        current(root, root, &issued, &Timeout).unwrap_err().kind,
        FailureKind::Timeout
    );
    assert_eq!(
        tracked(root, &Timeout).unwrap_err().kind,
        FailureKind::Timeout
    );
}

#[test]
fn dangling_pin_precedes_projection_and_topology_for_ignored_and_indexed_paths() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let name = "D5/input.lean";
    write(root, name, b"");
    fs::create_dir(root.join("Meta")).unwrap();
    let pin = root.join(PIN);
    for paths in [vec![name], vec![name, PIN]] {
        let input = || Listing::files(&paths);
        let expected = [file(root, name)];
        assert_eq!(project(root, &input()).unwrap(), expected);
        symlink("missing", &pin).unwrap();
        for result in [
            project(root, &input()),
            declared(root, root, &[], "D5", &input()),
            tracked(root, &input()),
        ] {
            let error = result.unwrap_err();
            assert_eq!(error.kind, FailureKind::FileNotFound);
            assert!(error.message.contains(&pin.display().to_string()));
        }
        fs::remove_file(&pin).unwrap();
        assert_eq!(project(root, &input()).unwrap(), expected);
        assert_eq!(tracked(root, &input()).unwrap(), expected);
    }
}

#[test]
fn pipe_backed_pin_and_archive_cannot_supply_a_release_body() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Meta")).unwrap();
    let pin = root.join(PIN);
    let error = || tracked(root, &Listing::default()).unwrap_err();
    fifo(&pin);
    assert_eq!(error().kind, FailureKind::InvalidOperation);
    fs::remove_file(&pin).unwrap();
    fifo(&root.join("pipe"));
    symlink("../pipe", &pin).unwrap();
    assert_eq!(error().kind, FailureKind::InvalidOperation);
    fs::remove_file(&pin).unwrap();
    let path = archive(root, &["tools/x"]);
    fs::remove_file(&path).unwrap();
    fifo(&path);
    assert_eq!(error().kind, FailureKind::InvalidOperation);
    fs::remove_file(&path).unwrap();
    archive(root, &["tools/x"]);
    assert!(tracked(root, &Listing::default()).unwrap().is_empty());
}

#[test]
fn pin_depth_counts_containers_before_selection_and_archive_access() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let path = archive(root, &["tools/run"]);
    write(root, "tools/run", b"body");
    fs::set_permissions(root.join("tools/run"), fs::Permissions::from_mode(0o755)).unwrap();
    let digest = path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_suffix(".tar.gz")
        .unwrap();
    let body = fs::read(&path).unwrap();
    let routes = || {
        [
            project(root, &Listing::default()),
            declared(root, root, &[], "D5", &Listing::default()),
            tracked(root, &Listing::default()),
        ]
    };
    let normal = routes();
    assert!(normal.iter().all(Result::is_ok));
    // Duplicate property names still contribute to the depth of the original token stream.
    let pin = |prefix: &str, suffix: &str, n: usize| {
        let extra = format!("{}0{}", prefix.repeat(n), suffix.repeat(n));
        let escaped = serde_json::to_string(&r#"["\\\"{}]"#.repeat(100)).unwrap();
        write(
            root,
            PIN,
            format!(r#"{{"text":{escaped},"sha256":"{digest}","extra":{extra},"extra":null}}"#)
                .as_bytes(),
        );
    };
    for (open, close, kind) in [("[", "]", "array"), (r#"{"k":"#, "}", "object")] {
        pin(open, close, 63);
        assert_eq!(routes(), normal);
        pin(open, close, 64);
        for r in routes() {
            let error = r.unwrap_err();
            assert_eq!(error.kind, FailureKind::Json);
            assert!(error.message.contains("depth of 64"));
            assert!(error.message.contains(kind));
        }
        fs::remove_file(&path).unwrap();
        for r in routes() {
            assert_eq!(r.unwrap_err().kind, FailureKind::Json);
        }
        pin(open, close, 63);
        for r in routes() {
            assert_eq!(r.unwrap_err().kind, FailureKind::FileNotFound);
        }
        fs::write(&path, &body).unwrap();
        assert_eq!(routes(), normal);
    }
}

#[test]
fn dot_segments_are_lexical_for_probes_but_not_checkout_identity_or_returned_paths() {
    let dir = tempdir().unwrap();
    let alias = dir.path().join("alias");
    let other = dir.path().join("elsewhere");
    let name = "D5/input.lean";
    let extra = "D5/new.lean";
    write(&alias, name, b"");
    write(&other, name, b"");
    write(&other, extra, b"");
    fs::create_dir(other.join("sub")).unwrap();
    symlink("../elsewhere/sub", alias.join("via")).unwrap();
    let issued = [file(Path::new("/catalog"), "D5/issued.lean")];
    let input = |at: &Path| Listing {
        expected_root: Some(at.to_owned()),
        ..Listing::files(&[name, extra])
    };
    for root in [alias.join("via/.."), alias.join("absent/..")] {
        assert_eq!(find_root(&root).unwrap().as_os_str(), root.as_os_str());
        let expected = file(&root, name);
        assert_eq!(
            file_path(&root, &[], name).unwrap().as_os_str(),
            expected.full_path.as_os_str()
        );
        for rows in [
            current(&root, &alias, &issued, &input(&alias)),
            declared(&root, &alias, &issued, "D5", &input(&alias)),
            tracked(&root, &input(&root)),
        ] {
            let rows = rows.unwrap();
            assert_eq!(rows, std::slice::from_ref(&expected));
            assert_eq!(
                rows[0].full_path.as_os_str(),
                expected.full_path.as_os_str()
            );
        }
        assert_eq!(
            current(&root, &root, &issued, &input(&alias)).unwrap(),
            [expected, issued[0].clone()]
        );
    }
}

#[test]
fn lexical_parent_clamps_at_root_and_preserves_uncancelled_links() {
    assert_eq!(
        probe_root(Path::new("/../../one/./two/../../..")).unwrap(),
        Path::new("/")
    );
    let dir = tempdir().unwrap();
    let link = dir.path().join("via");
    let target = dir.path().join("target");
    fs::create_dir(&target).unwrap();
    symlink(&target, &link).unwrap();
    assert_eq!(probe_root(&link.join("absent/..")).unwrap(), link);
    assert_eq!(
        probe_root(Path::new("absent/..")).unwrap(),
        std::env::current_dir().unwrap()
    );
}
