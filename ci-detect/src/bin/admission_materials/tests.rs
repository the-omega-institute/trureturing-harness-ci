use super::*;
use crate::tests::{fixture, fixture_with_type};

#[test]
fn select_only_the_unique_executable_after_authentication() {
    let wanted = ("prefix/x", 0o100, b"tool".as_slice());
    let other = ("prefix/X", 0o755, b"other".as_slice());
    let valid = fixture(&[other, wanted]);
    let name = wanted.0.as_bytes();
    let select = |data: &[u8]| select_program(data, &sha256_hex(data), name);
    assert_eq!(select(&valid).unwrap(), b"tool");
    assert!(select_program(&valid, &sha256_hex(b"other"), name).is_err());
    for bytes in [
        fixture(&[other]),
        fixture(&[wanted, wanted]),
        fixture(&[(wanted.0, 0o644, wanted.2)]),
        fixture_with_type(&[wanted], tar::EntryType::Symlink),
        valid[..valid.len() / 2].to_vec(),
    ] {
        assert!(select(&bytes).is_err());
    }
}

#[test]
fn both_history_contracts_check_count_and_all_bytes() {
    for (text, split, lf) in [
        ("", 0, 0),
        ("\n", 1, 1),
        ("\r", 1, 0),
        ("a\r\n", 1, 1),
        ("\r\r\n", 2, 1),
        ("\r\n\nb\rc", 4, 2),
        ("foo", 1, 0),
        ("foo\nbar", 2, 1),
        ("\u{000b}", 1, 0),
    ] {
        assert_eq!(decision::row_count(text.as_bytes(), true), split);
        assert_eq!(decision::row_count(text.as_bytes(), false), lf);
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("output");
    let data = b"abc\ndef";
    fs::write(&path, data).unwrap();
    let digest = sha256_hex(data);
    history(2, digest.as_bytes(), &path, true).unwrap();
    history(1, digest.as_bytes(), &path, false).unwrap();
    assert!(history(2, digest.as_bytes(), &path, false).is_err());
    fs::write(&path, b"abc\nDEF").unwrap();
    assert!(history(2, digest.as_bytes(), &path, true).is_err());
    assert!(!decision::digest_matches(&[b'z'; 64], &[b'z'; 64]));
    assert!(!decision::digest_matches(b"abc", b"abc"));
}

fn put(path: &Path, contents: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

#[test]
fn runtime_filter_preserves_exact_names_and_error_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let driver = root.join("driver");
    let check = |runtime| inventory(&driver, root, runtime);
    assert!(check("osx-x64").is_err());
    for legacy in LEGACY {
        let path = root.join(
            std::str::from_utf8(legacy)
                .unwrap()
                .strip_prefix("managed/")
                .unwrap(),
        );
        put(&path, b"legacy");
        assert_eq!(
            check("linux-x64").err().unwrap().to_string(),
            "unexpected legacy admission CLI"
        );
        fs::remove_file(path).unwrap();
    }
    for name in required("linux-x64").unwrap() {
        assert_eq!(
            check("linux-x64").err().unwrap().to_string(),
            format!("missing published admission dependency: {name}")
        );
        put(&root.join(name), b"required");
    }
    assert!(check("osx-arm64").is_err());
    put(&root.join("libnethost.dylib"), b"mac");
    for rid in [
        "linux-x64",
        "linux-arm64",
        "osx-arm64",
        "LINUX-X64",
        "other",
    ] {
        put(&root.join(format!("runtimes/{rid}/payload")), b"runtime");
    }
    for rid in ["linux-x64", "linux-arm64", "osx-arm64"] {
        let suffix = if rid == "osx-arm64" { "dylib" } else { "so" };
        for lib in ["libQuestPdfSkia", "libqpdf"] {
            let name = format!("runtimes/{rid}/native/{lib}.{suffix}");
            assert_eq!(
                check(rid).err().unwrap().to_string(),
                format!("missing published admission dependency: {name}")
            );
            put(&root.join(name), b"library");
        }
        let files = check(rid).unwrap();
        let paths: Vec<_> = files
            .keys()
            .filter(|n| n.starts_with("managed/runtimes/"))
            .collect();
        assert_eq!(paths.len(), 3);
        assert!(
            paths
                .iter()
                .all(|name| name.starts_with(&format!("managed/runtimes/{rid}/")))
        );
    }
}

#[test]
fn registered_scripting_requires_both_sources_and_keeps_authenticated_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("source");
    let path = tmp.path().join("published");
    let member = "managed/Scripting/rules";
    let mut files = Files::new();
    let material = || Material {
        member: member.to_string(),
        sha256: sha256_hex(b"right"),
    };
    put(&input, b"right");
    assert!(add_material(&mut files, &input, material()).is_err());
    files.insert(member.into(), Input::File(path.clone()));
    put(&path, b"wrong");
    assert!(add_material(&mut files, &input, material()).is_err());
    put(&path, b"right");
    put(&input, b"wrong");
    assert!(add_material(&mut files, &input, material()).is_err());
    put(&input, b"right");
    add_material(&mut files, &input, material()).unwrap();
    put(&path, b"modified");
    assert!(matches!(&files[member],Input::Verified(data) if data==b"right"));
}

#[test]
fn deterministic_ordered_archive_replaces_output_only_after_success() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("archive");
    let absent = tmp.path().join("absent");
    let long = format!("managed/{}", "x".repeat(108));
    let names = [
        COMMAND,
        "managed/tools-release-members",
        "managed/trureturing-lean-deposit",
        "managed/trureturing-ci-check",
        "managed/trureturing-engineering",
        "managed/é",
        long.as_str(),
    ];
    let package = || {
        publish(&path, 0o644, |out| {
            let mut files = Files::new();
            for name in names {
                files.insert(name.into(), Input::File(absent.clone()));
            }
            write_archive(out, files)
        })
    };
    put(&path, b"keep");
    assert!(package().is_err());
    assert_eq!(fs::read(&path).unwrap(), b"keep");
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    assert!(publish(tmp.path(), 0o644, |_| Ok(())).is_err());
    put(&absent, b"payload");
    package().unwrap();
    let data = fs::read(&path).unwrap();
    package().unwrap();
    assert_eq!(fs::read(&path).unwrap(), data);
    let mut archive = tar::Archive::new(GzDecoder::new(data.as_slice()));
    let mut entries = archive.entries().unwrap();
    for (i, name) in names.iter().enumerate() {
        let mut entry = entries.next().unwrap().unwrap();
        assert_eq!(entry.path_bytes().as_ref(), name.as_bytes());
        let header = entry.header();
        assert_eq!(header.mtime().unwrap(), 0);
        assert_eq!(header.mode().unwrap(), if i < 4 { 0o755 } else { 0o644 });
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        assert_eq!(body, b"payload");
    }
    assert!(entries.next().is_none());
}

#[test]
fn reject_runtime_files_and_links_without_touching_previous_archive() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("runtimes");
    let out = root.join("archive");
    let check = || build(root, root, root, root, "linux-x64", &out);
    put(&out, b"previous");
    put(&path, b"file");
    for link in [false, true] {
        if link {
            fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(&out, &path).unwrap();
        }
        assert_eq!(
            check().unwrap_err().to_string(),
            "expected a directory at managed/runtimes"
        );
        assert_eq!(fs::read(&out).unwrap(), b"previous");
    }
    fs::remove_file(&path).unwrap();
    for name in required("linux-x64").unwrap() {
        put(&root.join(name), b"input");
    }
    for lib in ["libQuestPdfSkia", "libqpdf"] {
        put(&path.join(format!("linux-x64/native/{lib}.so")), b"library");
    }
    let files = inventory(root, root, "linux-x64").unwrap();
    assert!(files.contains_key("managed/runtimes/linux-x64/native/libqpdf.so"));
}
