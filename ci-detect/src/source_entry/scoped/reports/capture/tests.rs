use super::*;
use std::{collections::BTreeSet, os::unix::fs::symlink};

fn capture(path: &Path) -> Result<Captured> {
    Bundle {
        path,
        workspace: Path::new("/workspace"),
        requested: &BTreeSet::new(),
        supplemental: &super::super::Sources::new(),
    }
    .capture()
}

#[test]
fn report_and_all_four_companions_keep_the_original_name_and_bytes_until_disposal() {
    let source = tempfile::tempdir().unwrap();
    let name = "D5.雪 𐀀.report.json";
    let write = |suffix: &str, data: &[u8]| {
        fs::write(source.path().join(format!("{name}{suffix}")), data).unwrap()
    };
    let companions = [
        "",
        ".sha256",
        ".input.attestation",
        ".provenance.json",
        ".materials.zip",
    ];
    for (i, suffix) in companions.iter().enumerate() {
        write(suffix, &[i as u8, 0xff, 0]);
    }
    write(".other", b"ignored");
    let report = source.path().join(name);
    let captured = capture(&report).unwrap();
    let dir = captured.path().parent().unwrap().to_owned();
    let prefix = "stratalint-report-consumer-";
    let guid = dir
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix(prefix)
        .unwrap();
    assert_eq!(guid.len(), 32);
    assert!(
        guid.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_eq!(guid.as_bytes()[12], b'4');
    assert!(matches!(guid.as_bytes()[16], b'8' | b'9' | b'a' | b'b'));
    assert_eq!(captured.path(), dir.join(name));
    assert_eq!(dir.read_dir().unwrap().count(), 5);
    assert_eq!(captured.provenance().unwrap(), [3, 0xff, 0]);

    for suffix in companions {
        write(suffix, b"changed");
    }
    let next = capture(&report).unwrap();
    assert_ne!(captured.path(), next.path());
    assert_eq!(next.provenance().unwrap(), b"changed");
    let next_path = next.path().to_owned();
    drop(next);
    assert!(!next_path.parent().unwrap().exists());
    source.close().unwrap();
    for (i, suffix) in companions.iter().enumerate() {
        assert_eq!(
            fs::read(dir.join(format!("{name}{suffix}"))).unwrap(),
            [i as u8, 0xff, 0]
        );
    }
    assert_eq!(captured.provenance().unwrap(), [3, 0xff, 0]);
    assert_eq!(captured.finish(Ok(42)), Ok(42));
    assert!(!dir.exists());
}

#[test]
fn missing_provenance_is_reported_only_when_opening_the_copy() {
    let source = tempfile::tempdir().unwrap();
    let report = source.path().join("missing.json");
    let captured = capture(&report).unwrap();
    let dir = captured.path().parent().unwrap().to_owned();
    assert_eq!(dir.read_dir().unwrap().count(), 0);
    fs::write(&report, b"late report").unwrap();
    fs::write(source.path().join("missing.json.provenance.json"), b"late").unwrap();
    let result = captured.provenance();
    assert_eq!(
        captured.finish(result).unwrap_err(),
        format!(
            "Could not find file '{}'.",
            dir.join("missing.json.provenance.json").display()
        )
    );
    assert!(!dir.exists());
}

#[test]
fn directories_and_directory_links_are_skipped_but_file_links_are_copied() {
    let source = tempfile::tempdir().unwrap();
    let dir = source.path();
    let report = dir.join("A");
    fs::create_dir(&report).unwrap();
    fs::create_dir(dir.join("A.sha256")).unwrap();
    symlink("A", dir.join("A.input.attestation")).unwrap();
    fs::write(dir.join("real"), b"origin").unwrap();
    symlink("real", dir.join("A.provenance.json")).unwrap();
    fs::write(dir.join("A.materials.zip"), []).unwrap();
    let captured = capture(&report).unwrap();
    let work = captured.path().parent().unwrap();
    assert!(!captured.path().exists());
    assert_eq!(work.read_dir().unwrap().count(), 2);
    assert!(!work.join("A.provenance.json").is_symlink());
    assert!(work.join("A.materials.zip").is_file());
    source.close().unwrap();
    assert_eq!(captured.provenance().unwrap(), b"origin");
    captured.close().unwrap();
}

#[test]
fn first_failed_copy_uses_source_name_removes_partial_files_and_can_recover() {
    let source = tempfile::tempdir().unwrap();
    let work = source.path().join("temp");
    let names = [
        "A",
        "A.sha256",
        "A.input.attestation",
        "A.provenance.json",
        "A.materials.zip",
    ]
    .map(|name| source.path().join(name));
    for path in &names {
        symlink("absent", path).unwrap();
    }
    for path in &names {
        let error = Captured::capture_in(&names[0], &work).unwrap_err();
        assert_eq!(error, format!("Could not find file '{}'.", path.display()));
        assert_eq!(work.read_dir().unwrap().count(), 0);
        fs::remove_file(path).unwrap();
        fs::write(path, b"recovered").unwrap();
    }
    let captured = Captured::capture_in(&names[0], &work).unwrap();
    assert_eq!(captured.provenance().unwrap(), b"recovered");
    assert_eq!(
        captured.finish::<()>(Err("consumer failed".into())),
        Err("consumer failed".into())
    );
    assert_eq!(work.read_dir().unwrap().count(), 0);
}

#[test]
fn a_link_loop_fails_before_attempting_to_read_missing_provenance() {
    let source = tempfile::tempdir().unwrap();
    let path = source.path().join("A.materials.zip");
    symlink("A.materials.zip", &path).unwrap();
    assert_eq!(
        capture(&source.path().join("A")).unwrap_err(),
        format!("Too many levels of symbolic links : '{}'", path.display())
    );
}

#[test]
fn trailing_separator_means_an_empty_basename_and_literal_suffixes() {
    let source = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let report = source.path().join("");
    fs::write(report.join(".provenance.json"), b"raw").unwrap();
    let captured = Captured::capture_in(&report, work.path()).unwrap();
    assert!(captured.path().is_dir());
    assert_eq!(captured.path().parent().unwrap(), work.path());
    assert_eq!(captured.provenance().unwrap(), b"raw");
    assert_eq!(work.path().read_dir().unwrap().count(), 2);
    let directory = captured.path().to_owned();
    captured.close().unwrap();
    assert!(!directory.exists());
    let sibling = append_suffix(&directory, ".provenance.json");
    assert_eq!(fs::read(&sibling).unwrap(), b"raw");
    fs::remove_file(sibling).unwrap();

    symlink("missing", report.join(".materials.zip")).unwrap();
    assert!(Captured::capture_in(&report, work.path()).is_err());
    let remaining: Vec<_> = work
        .path()
        .read_dir()
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(remaining.len(), 1);
    assert_eq!(fs::read(&remaining[0]).unwrap(), b"raw");
    work.close().unwrap();
}

#[test]
fn temporary_path_spelling_reaches_the_verifier_but_open_errors_use_full_paths() {
    let fixture = tempfile::tempdir().unwrap();
    let temp = fixture.path().join("discarded/../temp");
    let report = fixture.path().join("report");
    fs::write(&report, b"body").unwrap();
    let captured = Captured::capture_in(&report, &temp).unwrap();
    assert!(
        captured
            .path()
            .as_os_str()
            .as_encoded_bytes()
            .starts_with(temp.as_os_str().as_encoded_bytes())
    );
    let file = captured.path().parent().unwrap().file_name().unwrap();
    let copy = fixture.path().join("temp").join(file).join("report");
    assert_eq!(fs::read(&copy).unwrap(), b"body");
    let expected = format!("Could not find file '{}.provenance.json'.", copy.display());
    let result = captured.provenance();
    assert_eq!(captured.finish(result).unwrap_err(), expected);
    assert!(!copy.exists());
}

#[test]
fn overlong_companion_is_skipped_until_open() {
    let source = tempfile::tempdir().unwrap();
    let report = source.path().join("a".repeat(251));
    fs::write(&report, b"body").unwrap();
    let captured = capture(&report).unwrap();
    let expected = format!(
        "The path '{}.provenance.json' is too long, or a component of the specified path is too long.",
        changed::full_path(captured.path()).unwrap().display()
    );
    let result = captured.provenance();
    assert_eq!(captured.finish(result).unwrap_err(), expected);
}

#[test]
fn a_missing_directory_at_disposal_does_not_replace_a_consumer_error() {
    let source = tempfile::tempdir().unwrap();
    let captured = capture(&source.path().join("report")).unwrap();
    fs::remove_dir(captured.path().parent().unwrap()).unwrap();
    assert_eq!(
        captured.finish::<()>(Err("consumer".into())),
        Err("consumer".into())
    );
}

#[test]
fn directory_creation_failure_precedes_the_first_file_copy() {
    let source = tempfile::tempdir().unwrap();
    let file = source.path().join("file");
    fs::write(&file, b"not a directory").unwrap();
    let broken = source.path().join("broken");
    symlink("missing", &broken).unwrap();
    let error = Captured::capture_in(&broken, &file).unwrap_err();
    assert!(
        error.starts_with(&format!(
            "Could not find a part of the path '{}/stratalint-report-consumer-",
            file.display()
        )),
        "{error}"
    );
}

#[test]
fn unreadable_file_and_disposal_failure_keep_the_failing_path() {
    let source = tempfile::tempdir().unwrap();
    let file = source.path().join("file");
    fs::write(&file, b"body").unwrap();
    fs::set_permissions(&file, Permissions::from_mode(0o0)).unwrap();
    // Privileged test runners can still open a mode-zero fixture.
    if File::open(&file).is_err() {
        assert_eq!(
            capture(&file).unwrap_err(),
            format!("Access to the path '{}' is denied.", file.display())
        );
        fs::set_permissions(&file, Permissions::from_mode(0o640)).unwrap();
        let captured = Captured::capture_in(&file, source.path()).unwrap();
        let directory = captured.path().parent().unwrap().to_owned();
        assert_eq!(
            captured.path().metadata().unwrap().permissions().mode() & 0o777,
            0o640
        );
        fs::set_permissions(&directory, Permissions::from_mode(0o0)).unwrap();
        let result = captured.finish::<()>(Err("consumer".into()));
        fs::set_permissions(&directory, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            result.unwrap_err(),
            format!("Access to the path '{}' is denied.", directory.display())
        );
    }
}

fn in_use(path: &Path) -> String {
    format!(
        "The process cannot access the file '{}' because it is being used by another process.",
        path.display()
    )
}

#[test]
fn exclusive_sources_stop_in_copy_order_and_release_every_handle() {
    let source = tempfile::tempdir().unwrap();
    let report = source.path().join("原始.report");
    let work = source.path().join("captures");
    let parts = SUFFIXES.map(|suffix| append_suffix(&report, suffix));
    for file in &parts {
        fs::write(file, b"data").unwrap();
    }
    let locks = parts.each_ref().map(|path| File::open(path).unwrap());
    for mask in 1_u32..32 {
        for (index, file) in locks.iter().enumerate().rev() {
            if mask & (1 << index) != 0 {
                file.try_lock().unwrap();
            } else {
                file.try_lock_shared().unwrap();
            }
        }
        let first = &parts[mask.trailing_zeros() as usize];
        assert_eq!(
            Captured::capture_in(&report, &work).unwrap_err(),
            in_use(first)
        );
        assert_eq!(work.read_dir().unwrap().count(), 0);
        for file in &locks {
            file.unlock().unwrap();
        }
        let copy = Captured::capture_in(&report, &work).unwrap();
        // File.Copy releases the source before the caller parses the copy.
        for file in &locks {
            file.try_lock().unwrap();
        }
        assert_eq!(copy.provenance().unwrap(), b"data");
        copy.close().unwrap();
        assert_eq!(work.read_dir().unwrap().count(), 0);
        for file in &locks {
            file.unlock().unwrap();
        }
    }
}

#[test]
fn shared_sources_are_allowed_and_the_provenance_copy_has_its_own_lock() {
    let source = tempfile::tempdir().unwrap();
    let report = source.path().join("report");
    let _shared = SUFFIXES.map(|suffix| {
        let path = append_suffix(&report, suffix);
        fs::write(&path, b"data").unwrap();
        let file = File::open(path).unwrap();
        file.try_lock_shared().unwrap();
        file
    });
    let copy = capture(&report).unwrap();
    let path = append_suffix(copy.path(), PROVENANCE);
    let lock = File::open(&path).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(copy.provenance().unwrap_err(), in_use(&path));
    lock.unlock().unwrap();
    assert_eq!(copy.provenance().unwrap(), b"data");
    lock.try_lock().unwrap();
    copy.close().unwrap();
    assert!(!path.exists());
}

#[test]
fn closing_a_read_releases_the_lock_even_if_a_descriptor_was_duplicated() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut reader = SharedFile::open(file.path()).unwrap();
    let duplicate = reader.file().try_clone().unwrap();
    assert!(matches!(
        file.as_file().try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    drop(reader);
    file.as_file().try_lock().unwrap();
    drop(duplicate);
}
